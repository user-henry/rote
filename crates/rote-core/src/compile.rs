//! 模式 → 配方。把"挖到了什么"翻译成"按哪些键、等多久、什么情况下不许动"。

use crate::miner::{PItem, Pattern, WindowTarget};
use crate::recipe::{Evidence, Guard, PasteMode, RAction, RStep, Recipe};
use crate::stats::{median_u64, p90_u64, sig};
use crate::text::{app_display, chord_display};
use crate::tokenize::{Step, Tok};

pub struct CompileCtx {
    pub now_ms: u64,
    /// 观测窗口覆盖了多少天，用来把支持度折算成"每周次数"。
    pub span_days: f64,
    /// 每周可省秒数低于此值的模式不值得打扰用户。
    pub min_weekly_gain_s: f64,
}

impl Default for CompileCtx {
    fn default() -> Self {
        Self {
            now_ms: 0,
            span_days: 7.0,
            min_weekly_gain_s: 20.0,
        }
    }
}

pub fn compile(p: &Pattern, steps: &[Step], ctx: &CompileCtx) -> Option<Recipe> {
    // 少于 3 步、或者没有任何按键的模式，执行价值不足以打扰用户
    if p.items.len() < 3 || p.chord_count() < 1 {
        return None;
    }

    let step_count = p.items.len();
    let overhead = 120.0 * step_count as f64 + 250.0;
    let per_run_saved = (p.median_span_ms as f64 - overhead) / 1000.0;
    if per_run_saved <= 0.0 {
        return None;
    }

    let weekly = (p.support as f64 / ctx.span_days.max(0.5)) * 7.0;
    let weekly_gain_s = weekly * per_run_saved;
    if weekly_gain_s < ctx.min_weekly_gain_s {
        return None;
    }

    let first = *p.occurrences.first()?;
    let mut out: Vec<RStep> = Vec::with_capacity(step_count * 2);

    for i in 0..step_count {
        // 这一步到下一步在每次出现里隔了多久
        let mut dwells: Vec<u64> = Vec::with_capacity(p.occurrences.len());
        for &o in &p.occurrences {
            if i + 1 < step_count && o + i + 1 < steps.len() {
                dwells.push(steps[o + i + 1].ts.saturating_sub(steps[o + i].ts));
            }
        }
        let med = if dwells.is_empty() {
            0
        } else {
            median_u64(dwells.clone())
        };
        let p90 = if dwells.is_empty() {
            0
        } else {
            p90_u64(dwells)
        };
        let evidence = Evidence {
            occurrences: p.support,
            median_dwell_ms: med,
            p90_dwell_ms: p90,
        };
        let ctx_app = steps
            .get(first + i)
            .map(|s| s.app.clone())
            .unwrap_or_default();

        let (action, narration, guard) = match &p.items[i] {
            PItem::Focus {
                app,
                target,
                sample_title,
            } => {
                let narration = match target {
                    WindowTarget::Fixed(c) if !c.is_empty() => {
                        format!("切到 {}「{}」", app_display(app), c)
                    }
                    WindowTarget::Fixed(_) => format!("切到 {}", app_display(app)),
                    WindowTarget::Any => format!(
                        "切到 {} 的窗口（例如「{}」）",
                        app_display(app),
                        sample_title
                    ),
                };
                (
                    RAction::Focus {
                        app: app.clone(),
                        target: target.clone(),
                    },
                    narration,
                    Guard::default(),
                )
            }
            PItem::Chord { seq } => {
                let expect_app = if ctx_app.is_empty() {
                    None
                } else {
                    Some(ctx_app)
                };
                let guard = Guard { expect_app };

                if is_paste_chord(seq) {
                    // 配方自己带复制步 → 必须贴"刚复制的新内容"，记下的旧内容会过期。
                    // 配方里没有复制动作 → 说明是先复制、再跑流程，这时贴记录下来的那份最稳。
                    if has_copy_before(p, i) {
                        (
                            RAction::Paste {
                                mode: PasteMode::Live,
                            },
                            "粘贴（刚复制的新内容）".to_string(),
                            guard,
                        )
                    } else if let Some(hash) = paste_source_hash(p, steps, i) {
                        (
                            RAction::Paste {
                                mode: PasteMode::Recorded { hash },
                            },
                            "粘贴已记录的内容（不依赖当下剪贴板）".to_string(),
                            guard,
                        )
                    } else {
                        (
                            RAction::Paste {
                                mode: PasteMode::Live,
                            },
                            "粘贴（当下剪贴板内容）".to_string(),
                            guard,
                        )
                    }
                } else {
                    (
                        RAction::Chord { seq: seq.clone() },
                        format!("按下 {}", chord_display(seq)),
                        guard,
                    )
                }
            }
            PItem::Clip { kind } => {
                let timeout_ms = ((med as f64) * 3.0).clamp(400.0, 3000.0) as u64;
                // 只有"配方自己复制"才值得校验；否则这次剪贴板变化发生在流程外，
                // 回放时不会有对应动作，硬校验必然误报中止。
                let strict = has_copy_before(p, i);
                let narration = if strict {
                    format!("确认剪贴板已更新（{}）", kind.label())
                } else {
                    format!("剪贴板已由流程外的复制更新（{}，不校验）", kind.label())
                };
                (
                    RAction::ExpectClip {
                        kind: *kind,
                        timeout_ms,
                        strict,
                    },
                    narration,
                    Guard::default(),
                )
            }
        };

        out.push(RStep {
            action,
            narration,
            evidence: evidence.clone(),
            guard,
        });

        // 真实操作里的停顿大部分是"人在看、人在想"，不是应用在响应。
        // 回放只保留足以让应用跟上的那一小部分，否则一键执行和手动一样慢，毫无意义。
        if i + 1 < step_count && med > 320 {
            let wait = ((med as f64 * 0.4) as u64).clamp(80, 600);
            out.push(RStep {
                action: RAction::Wait { ms: wait },
                narration: format!("等待约 {wait}ms（应用响应）"),
                evidence: evidence.clone(),
                guard: Guard::default(),
            });
        }
    }

    Some(Recipe {
        id: sig(&[&format!("{:?}", p.items)]),
        name: recipe_name(p),
        steps: out,
        support: p.support,
        span_days: ctx.span_days,
        median_span_ms: p.median_span_ms,
        weekly_gain_s,
        created_at: ctx.now_ms,
        approved: false,
        runs: 0,
        failures: 0,
        saved_s: 0.0,
        dismissed: false,
    })
}

/// 哪些和弦属于"粘贴"。只认最常见的三个，宁可漏判（退回普通和弦）也不误判。
fn is_paste_chord(seq: &str) -> bool {
    matches!(seq, "ctrl+v" | "shift+insert" | "ctrl+shift+v")
}

/// 哪些和弦属于"复制"。
fn is_copy_chord(seq: &str) -> bool {
    matches!(seq, "ctrl+c" | "ctrl+x" | "ctrl+insert")
}

/// 这个位置之前，配方内部有没有复制动作。
fn has_copy_before(p: &Pattern, i: usize) -> bool {
    (0..i).any(|j| matches!(&p.items[j], PItem::Chord { seq } if is_copy_chord(seq)))
}

/// 这次粘贴该贴哪份内容。
///
/// 先看同一段流程里、这次粘贴之前最近的一次剪贴板变化（那是流程内的复制结果）；
/// 找不到就往前看流程开始之前——用户常常是"先复制、再跑流程"。
fn paste_source_hash(p: &Pattern, steps: &[Step], i: usize) -> Option<String> {
    let start = *p.occurrences.last()?;
    for j in (0..i).rev() {
        if matches!(p.items[j], PItem::Clip { .. }) {
            if let Some(Tok::Clip { hash, .. }) = steps.get(start + j).map(|s| &s.tok) {
                return Some(hash.clone());
            }
        }
    }
    let lo = start.saturating_sub(3);
    for j in (lo..start).rev() {
        if let Tok::Clip { hash, .. } = &steps[j].tok {
            return Some(hash.clone());
        }
    }
    None
}

fn recipe_name(p: &Pattern) -> String {    let apps: Vec<String> = p.apps().iter().map(|a| app_display(a)).collect();
    let route = match apps.len() {
        0 => "流程".to_string(),
        1 => apps[0].clone(),
        _ => format!("{} → {}", apps[0], apps[1]),
    };
    let chords = p.chord_count();
    if chords > 0 {
        format!("{route} · {chords} 个快捷键 / {} 步", p.items.len())
    } else {
        format!("{route} · {} 步", p.items.len())
    }
}
