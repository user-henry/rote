//! 原始事件 → 待挖掘的 token 流。

use crate::event::{ClipKind, EvKind, RawEvent};

/// 一个可挖掘的 token。`Clip` 保留哈希，只为了在同一次操作内判断"这是不是同一个值"。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Tok {
    Focus { app: String, class: String },
    Chord { seq: String },
    Clip { kind: ClipKind, hash: String },
}

/// token 的骨架：去掉会天天变化的载荷。挖掘在骨架序列上进行。
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Skel {
    Focus { app: String },
    Chord { seq: String },
    Clip { kind: ClipKind },
}

impl Tok {
    pub fn skeleton(&self) -> Skel {
        match self {
            Tok::Focus { app, .. } => Skel::Focus { app: app.clone() },
            Tok::Chord { seq } => Skel::Chord { seq: seq.clone() },
            Tok::Clip { kind, .. } => Skel::Clip { kind: *kind },
        }
    }

    pub fn is_action(&self) -> bool {
        !matches!(self, Tok::Focus { .. })
    }
}

/// token 流中的一步。`app` 是该时刻的前台应用上下文，用于给和弦加执行前置条件。
#[derive(Clone, Debug)]
pub struct Step {
    pub ts: u64,
    pub app: String,
    pub tok: Tok,
}

/// 本程序自己的窗口不该进入挖掘。
fn is_self_app(app: &str) -> bool {
    let a = app.trim().to_lowercase();
    let a = a.trim_end_matches(".exe");
    a == "rote" || a == "rote-app"
}

pub fn tokenize(events: &[RawEvent]) -> Vec<Step> {
    let mut out: Vec<Step> = Vec::with_capacity(events.len());
    let mut app = String::new();

    for ev in events {
        match &ev.kind {
            EvKind::Focus { app: a, class } => {
                if a.is_empty() || is_self_app(a) {
                    continue;
                }
                let repeated = out.last().map_or(false, |s: &Step| match &s.tok {
                    Tok::Focus { app: pa, class: pc } => pa == a && pc == class,
                    _ => false,
                });
                if repeated {
                    continue;
                }
                app = a.clone();
                out.push(Step {
                    ts: ev.ts,
                    app: app.clone(),
                    tok: Tok::Focus {
                        app: a.clone(),
                        class: class.clone(),
                    },
                });
            }
            EvKind::Chord { seq } => {
                let seq = seq.trim().to_lowercase();
                if seq.is_empty() || app.is_empty() {
                    continue;
                }
                out.push(Step {
                    ts: ev.ts,
                    app: app.clone(),
                    tok: Tok::Chord { seq },
                });
            }
            EvKind::Clip { kind, hash, .. } => {
                if app.is_empty() {
                    continue;
                }
                out.push(Step {
                    ts: ev.ts,
                    app: app.clone(),
                    tok: Tok::Clip {
                        kind: *kind,
                        hash: hash.clone(),
                    },
                });
            }
            EvKind::Idle { .. } => {}
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn focus(ts: u64, app: &str, class: &str) -> RawEvent {
        RawEvent::focus(ts, app, class)
    }

    #[test]
    fn skips_consecutive_duplicate_focus() {
        let evs = vec![
            focus(0, "excel.exe", "订单#n"),
            focus(10, "excel.exe", "订单#n"),
            focus(20, "excel.exe", "明细#n"),
        ];
        assert_eq!(tokenize(&evs).len(), 2);
    }

    #[test]
    fn drops_self_window() {
        let evs = vec![focus(0, "rote.exe", "手熟"), focus(5, "excel.exe", "a")];
        let steps = tokenize(&evs);
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].app, "excel.exe");
    }

    #[test]
    fn chord_requires_known_app_context() {
        let evs = vec![RawEvent::chord(0, "ctrl+c")];
        assert!(tokenize(&evs).is_empty());
    }

    #[test]
    fn skeleton_drops_payload() {
        let a = Tok::Focus {
            app: "excel.exe".into(),
            class: "订单#n".into(),
        };
        let b = Tok::Focus {
            app: "excel.exe".into(),
            class: "明细#n".into(),
        };
        assert_eq!(a.skeleton(), b.skeleton());
    }
}
