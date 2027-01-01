//! 核心算法：骨架化闭包序列挖掘 + 槽位推断。
//!
//! 为什么不能直接用 PrefixSpan 之类的精确序列挖掘：
//! 真实操作里的载荷每天都不一样（订单号、文件名、金额），精确匹配会把同一套动作
//! 看成几十条互不相关的序列，支持度永远到不了阈值。所以这里分两刀：
//!
//! 1. **骨架化**：把 token 的可变载荷剥掉，只留形状（哪个应用、哪个和弦、剪贴板什么类型）。
//!    同一套动作因此塌陷成同一条骨架序列。
//! 2. **逐位置变异分析**：在骨架命中的所有出现上，回看该位置的真实载荷。
//!    出现间恒定 → 编译成常量；出现间变化 → 编译成槽位（运行时的窗口选择器）。

use std::collections::{HashMap, HashSet};

use crate::event::ClipKind;
use crate::stats::{jaccard, median_u64, p90_u64};
use crate::tokenize::{Skel, Step, Tok};

#[derive(Clone, Debug)]
pub struct MineCfg {
    /// 至少重复多少次才算"重复"。
    pub min_support: usize,
    /// 单条模式最长步数（越长越难解释，也越难执行）。
    pub max_len: usize,
    /// 模式从首步到末步至少跨多少毫秒（过滤偶然相邻）。
    pub min_span_ms: u64,
    /// 相邻两步之间最长允许多少毫秒。超过就不算"一个连续动作"——
    /// 否则跨轮次的长停顿会被误当成流程的一部分，得分虚高。
    pub max_gap_ms: u64,
    /// 最多返回多少条候选。
    pub max_patterns: usize,
}

impl Default for MineCfg {
    fn default() -> Self {
        Self {
            min_support: 3,
            max_len: 8,
            min_span_ms: 700,
            max_gap_ms: 4_000,
            max_patterns: 30,
        }
    }
}

/// 运行时如何选中目标窗口。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WindowTarget {
    /// 每次操作都是同一个标题类。
    Fixed(String),
    /// 同一应用下标题类会变（多个订单页、多个文件），运行时按应用挑。
    Any,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PItem {
    Focus {
        app: String,
        target: WindowTarget,
        /// 用于叙述的一个样例标题类。
        sample_title: String,
    },
    Chord {
        seq: String,
    },
    Clip {
        kind: ClipKind,
    },
}

impl PItem {
    pub fn is_action(&self) -> bool {
        !matches!(self, PItem::Focus { .. })
    }
}

/// 一条被挖出来的重复模式。
#[derive(Clone, Debug)]
pub struct Pattern {
    pub items: Vec<PItem>,
    /// 每次出现落在 token 流里的起始下标。
    pub occurrences: Vec<usize>,
    pub support: usize,
    pub median_span_ms: u64,
    pub p90_span_ms: u64,
    pub skel_ids: Vec<u32>,
}

impl Pattern {
    pub fn chord_seqs(&self) -> Vec<&str> {
        self.items
            .iter()
            .filter_map(|i| match i {
                PItem::Chord { seq } => Some(seq.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn chord_count(&self) -> usize {
        self.items.iter().filter(|i| matches!(i, PItem::Chord { .. })).count()
    }

    pub fn apps(&self) -> Vec<&str> {
        let mut v: Vec<&str> = Vec::new();
        for i in &self.items {
            if let PItem::Focus { app, .. } = i {
                if !v.contains(&app.as_str()) {
                    v.push(app.as_str());
                }
            }
        }
        v
    }

    /// 粗略价值：重复次数 × 每次能省下的时长。
    pub fn score(&self) -> f64 {
        let overhead = 100.0 * self.items.len() as f64;
        let per = (self.median_span_ms as f64 - overhead).max(0.0);
        self.support as f64 * per
    }
}

pub fn pattern_signature(p: &Pattern) -> String {
    format!("{:?}", p.items)
}

struct Cand {
    key: Vec<u32>,
    occ: Vec<usize>,
    support: usize,
    med: u64,
    p90: u64,
}

pub fn mine(steps: &[Step], cfg: &MineCfg) -> Vec<Pattern> {
    let n = steps.len();
    if n < cfg.min_support || n < 2 {
        return Vec::new();
    }

    // ---- 1. 骨架化并把骨架驻留成 u32，避免后面反复克隆字符串 ----
    let mut intern: HashMap<Skel, u32> = HashMap::new();
    let mut skels: Vec<Skel> = Vec::new();
    let mut seq: Vec<u32> = Vec::with_capacity(n);
    for s in steps {
        let sk = s.tok.skeleton();
        let id = match intern.get(&sk) {
            Some(v) => *v,
            None => {
                let v = skels.len() as u32;
                skels.push(sk.clone());
                intern.insert(sk, v);
                v
            }
        };
        seq.push(id);
    }
    let is_action: Vec<bool> = skels
        .iter()
        .map(|s| matches!(s, Skel::Chord { .. } | Skel::Clip { .. }))
        .collect();

    // ---- 2. 连续子序列计数 ----
    let max_len = cfg.max_len.min(n);
    let mut buckets: HashMap<Vec<u32>, Vec<usize>> = HashMap::new();
    for len in 2..=max_len {
        for i in 0..=(n - len) {
            let slice = &seq[i..i + len];
            if !slice.iter().any(|id| is_action[*id as usize]) {
                continue;
            }
            buckets.entry(slice.to_vec()).or_default().push(i);
        }
    }

    // ---- 3. 支持度 / 时长过滤 ----
    let mut cands: Vec<Cand> = Vec::with_capacity(buckets.len());
    for (key, occ) in buckets {
        if occ.len() < cfg.min_support {
            continue;
        }
        // 一次出现内部如果长期停顿，那这一段就不是"一个连续动作"。
        // 用中位数判断而不是要求全部满足：真实操作偶尔会卡一下，不该因此丢掉整个模式；
        // 但跨轮次的长停顿在多数出现里一定存在，会被这一条筛掉。
        let max_gaps: Vec<u64> = occ
            .iter()
            .map(|&s| {
                (0..key.len() - 1)
                    .map(|k| steps[s + k + 1].ts.saturating_sub(steps[s + k].ts))
                    .max()
                    .unwrap_or(0)
            })
            .collect();
        if median_u64(max_gaps) > cfg.max_gap_ms {
            continue;
        }
        let spans: Vec<u64> = occ
            .iter()
            .map(|&s| steps[s + key.len() - 1].ts.saturating_sub(steps[s].ts))
            .collect();
        let med = median_u64(spans.clone());
        if med < cfg.min_span_ms {
            continue;
        }
        cands.push(Cand {
            support: occ.len(),
            key,
            occ,
            med,
            p90: p90_u64(spans),
        });
    }

    // ---- 4. 闭包剪枝：只留"极大"模式，避免 ABC 与 ABCDE 一起推荐 ----
    // 排序必须完全确定：同长度同支持度时按骨架序列排，否则 HashMap 的随机遍历顺序
    // 会让同一份数据每次挖出不同结果，用户会觉得这软件在抽风。
    cands.sort_by(|a, b| {
        b.key
            .len()
            .cmp(&a.key.len())
            .then(b.support.cmp(&a.support))
            .then_with(|| a.key.cmp(&b.key))
    });
    let mut kept: Vec<Cand> = Vec::new();
    'outer: for c in cands {
        for k in &kept {
            if k.support == c.support && contains_slice(&k.key, &c.key) {
                continue 'outer;
            }
        }
        if kept
            .iter()
            .any(|k| k.support >= c.support && jaccard(&k.occ, &c.occ) > 0.8)
        {
            continue;
        }
        kept.push(c);
    }

    // ---- 5. 泛化（槽位推断）、去重、排序 ----
    let mut pats: Vec<Pattern> = kept.into_iter().map(|c| generalize(c, steps)).collect();
    pats.sort_by(|a, b| {
        b.score()
            .partial_cmp(&a.score())
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| pattern_signature(a).cmp(&pattern_signature(b)))
    });
    // 同一段流程会因为"从第二个动作开始"再被报一次。用户只想看一条，
    // 所以按"用到了哪些动作/应用"的集合去重——顺序不同但构成相同，就是同一条流程。
    let mut seen: HashSet<String> = HashSet::new();
    pats.retain(|p| seen.insert(action_set_signature(p)));
    pats.truncate(cfg.max_patterns);
    pats
}

/// 忽略顺序与重复的"动作构成"指纹。
fn action_set_signature(p: &Pattern) -> String {
    let mut v: Vec<String> = p
        .items
        .iter()
        .map(|i| match i {
            PItem::Focus { app, .. } => format!("f:{app}"),
            PItem::Chord { seq } => format!("c:{seq}"),
            PItem::Clip { kind } => format!("p:{kind:?}"),
        })
        .collect();
    v.sort();
    v.dedup();
    v.join("|")
}

fn contains_slice(hay: &[u32], needle: &[u32]) -> bool {
    needle.len() <= hay.len() && hay.windows(needle.len()).any(|w| w == needle)
}

fn generalize(c: Cand, steps: &[Step]) -> Pattern {
    let mut items = Vec::with_capacity(c.key.len());
    for i in 0..c.key.len() {
        // 收集该位置在每次出现里的真实载荷
        let mut classes: Vec<String> = Vec::with_capacity(c.occ.len());
        let mut app = String::new();
        let mut chord = String::new();
        let mut clip_kind: Option<ClipKind> = None;

        for &o in &c.occ {
            match &steps[o + i].tok {
                Tok::Focus { app: a, class } => {
                    app = a.clone();
                    classes.push(class.clone());
                }
                Tok::Chord { seq } => chord = seq.clone(),
                Tok::Clip { kind, .. } => clip_kind = Some(*kind),
            }
        }

        if let Some(kind) = clip_kind {
            items.push(PItem::Clip { kind });
        } else if !app.is_empty() {
            let first = classes.first().cloned().unwrap_or_default();
            let stable = classes.iter().all(|c| *c == first);
            items.push(PItem::Focus {
                app,
                target: if stable {
                    WindowTarget::Fixed(first.clone())
                } else {
                    WindowTarget::Any
                },
                sample_title: first,
            });
        } else {
            items.push(PItem::Chord { seq: chord });
        }
    }

    Pattern {
        items,
        occurrences: c.occ,
        support: c.support,
        median_span_ms: c.med,
        p90_span_ms: c.p90,
        skel_ids: c.key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::ClipKind;
    use crate::tokenize::Tok;

    fn step(ts: u64, app: &str, tok: Tok) -> Step {
        Step {
            ts,
            app: app.to_string(),
            tok,
        }
    }

    fn focus_tok(app: &str, class: &str) -> Tok {
        Tok::Focus {
            app: app.into(),
            class: class.into(),
        }
    }

    /// 造一条"复制 → 切应用 → 查找 → 粘贴 → 回车"的重复流，标题类每次都不同。
    fn stream(rounds: usize) -> Vec<Step> {
        let mut out = Vec::new();
        let mut t = 0u64;
        for r in 0..rounds {
            out.push(step(t, "excel.exe", focus_tok("excel.exe", "订单#n")));
            out.push(step(t + 1200, "excel.exe", Tok::Chord { seq: "ctrl+c".into() }));
            out.push(step(
                t + 1300,
                "excel.exe",
                Tok::Clip {
                    kind: ClipKind::Text,
                    hash: format!("h{r}"),
                },
            ));
            out.push(step(t + 2600, "erp.exe", focus_tok("erp.exe", "订单查询")));
            out.push(step(t + 3900, "erp.exe", Tok::Chord { seq: "ctrl+f".into() }));
            out.push(step(t + 4500, "erp.exe", Tok::Chord { seq: "ctrl+v".into() }));
            out.push(step(t + 5100, "erp.exe", Tok::Chord { seq: "enter".into() }));
            out.push(step(t + 7200, "excel.exe", focus_tok("excel.exe", "订单#n")));
            t += 28_000;
        }
        out
    }

    #[test]
    fn finds_repeated_cross_app_loop() {
        let steps = stream(5);
        let pats = mine(&steps, &MineCfg::default());
        assert!(!pats.is_empty());
        let best = &pats[0];
        assert!(best.support >= 3);
        let chords = best.chord_seqs();
        assert!(chords.contains(&"ctrl+c"), "chords: {chords:?}");
        assert!(chords.contains(&"ctrl+v"), "chords: {chords:?}");
        assert!(best.median_span_ms >= 4000, "span={}", best.median_span_ms);
    }

    #[test]
    fn constant_title_becomes_fixed_target() {
        let steps = stream(4);
        let pats = mine(&steps, &MineCfg::default());
        let p = pats
            .iter()
            .find(|p| p.chord_seqs().contains(&"ctrl+f"))
            .expect("应挖到含 ctrl+f 的模式");
        let erp = p
            .items
            .iter()
            .find_map(|i| match i {
                PItem::Focus { app, target, .. } if app == "erp.exe" => Some(target),
                _ => None,
            })
            .expect("应包含 erp 的聚焦步");
        assert_eq!(erp, &WindowTarget::Fixed("订单查询".into()));
    }

    #[test]
    fn varying_title_becomes_slot() {
        // 同样的动作，但第二个应用每次停在不同的窗口/页面
        let mut steps = Vec::new();
        let mut t = 0u64;
        let pages = ["订单列表", "订单明细", "客户档案"];
        for (r, page) in pages.iter().enumerate() {
            steps.push(step(t, "erp.exe", focus_tok("erp.exe", page)));
            steps.push(step(t + 900, "erp.exe", Tok::Chord { seq: "ctrl+f".into() }));
            steps.push(step(t + 1500, "erp.exe", Tok::Chord { seq: "ctrl+v".into() }));
            steps.push(step(
                t + 1600,
                "erp.exe",
                Tok::Clip {
                    kind: ClipKind::Number,
                    hash: format!("n{r}"),
                },
            ));
            t += 20_000;
        }
        let pats = mine(&steps, &MineCfg::default());
        assert!(pats.iter().any(|p| p.items.iter().any(|i| matches!(
            i,
            PItem::Focus {
                target: WindowTarget::Any,
                ..
            }
        ))));
    }

    #[test]
    fn does_not_report_pattern_without_action() {
        let mut steps = Vec::new();
        for r in 0..6 {
            steps.push(step(r * 2000, "a.exe", focus_tok("a.exe", "窗口")));
            steps.push(step(r * 2000 + 1000, "b.exe", focus_tok("b.exe", "窗口")));
        }
        let pats = mine(&steps, &MineCfg::default());
        assert!(pats.iter().all(|p| p.chord_count() > 0 || p.items.iter().any(|i| matches!(i, PItem::Clip { .. }))));
    }

    #[test]
    fn support_threshold_is_respected() {
        let steps = stream(2);
        let pats = mine(&steps, &MineCfg::default());
        assert!(pats.iter().all(|p| p.support >= 3));
    }
}
