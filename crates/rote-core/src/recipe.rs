//! 配方的数据结构：一份可审阅、可执行、可记账的产物。

use serde::{Deserialize, Serialize};

use crate::event::ClipKind;
use crate::miner::WindowTarget;
use crate::text::app_display;

/// 粘贴怎么取值。
///
/// * `Live`：直接发 Ctrl+V，贴的是**当下**剪贴板里的内容。配方自己带复制步时必须用这个，
///   否则会把上一次的旧数据贴进去。
/// * `Recorded`：不使用剪贴板，直接把"观察到这段流程时剪贴板里已有的那份内容"注入进去。
///   适用于"先复制、再跑流程"的场景——这时配方里没有复制步，实时剪贴板可能已经被别的东西覆盖。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "m")]
pub enum PasteMode {
    Live,
    Recorded { hash: String },
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "a")]
pub enum RAction {
    /// 聚焦某个窗口。
    Focus { app: String, target: WindowTarget },
    /// 发送一个快捷键和弦。
    Chord { seq: String },
    /// 粘贴（可能是实时剪贴板，也可能是记录下来的内容）。
    Paste { mode: PasteMode },
    /// 等待剪贴板真的变化。
    ///
    /// `strict` 为真时"剪贴板没变"就中止（说明复制可能失败了）；
    /// 为假时只是记一笔——这种剪贴板变化是流程外的复制造成的，回放时没有对应动作。
    ExpectClip {
        kind: ClipKind,
        timeout_ms: u64,
        strict: bool,
    },
    /// 等待应用响应。
    Wait { ms: u64 },
}

/// 每一步背后观测到的证据。UI 会把它们显示出来，让"要不要批准"有依据。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Evidence {
    pub occurrences: usize,
    pub median_dwell_ms: u64,
    pub p90_dwell_ms: u64,
}

/// 执行前置条件。不满足就中止并解释，而不是硬着头皮发按键。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Guard {
    pub expect_app: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RStep {
    pub action: RAction,
    /// 给人读的一步。storyboard 直接显示这个。
    pub narration: String,
    pub evidence: Evidence,
    pub guard: Guard,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Recipe {
    pub id: String,
    pub name: String,
    pub steps: Vec<RStep>,
    pub support: usize,
    pub span_days: f64,
    pub median_span_ms: u64,
    /// 估算的每周可省秒数。
    pub weekly_gain_s: f64,
    pub created_at: u64,
    pub approved: bool,
    pub runs: u32,
    pub failures: u32,
    pub saved_s: f64,
    pub dismissed: bool,
}

impl Recipe {
    pub fn note_run(&mut self, ok: bool, saved_s: f64) {
        self.runs += 1;
        if ok {
            self.saved_s += saved_s.max(0.0);
        } else {
            self.failures += 1;
        }
    }

    /// 真正会改动系统的步骤数（不含等待与剪贴板校验）。
    pub fn action_count(&self) -> usize {
        self.steps
            .iter()
            .filter(|s| {
                matches!(
                    s.action,
                    RAction::Focus { .. } | RAction::Chord { .. } | RAction::Paste { .. }
                )
            })
            .count()
    }

    pub fn app_route(&self) -> String {
        let mut apps: Vec<String> = Vec::new();
        for s in &self.steps {
            if let RAction::Focus { app, .. } = &s.action {
                let d = app_display(app);
                if !apps.contains(&d) {
                    apps.push(d);
                }
            }
        }
        match apps.len() {
            0 => "流程".to_string(),
            1 => apps[0].clone(),
            _ => format!("{} → {}", apps[0], apps[1]),
        }
    }

    pub fn success_rate(&self) -> f64 {
        if self.runs == 0 {
            return 1.0;
        }
        (self.runs.saturating_sub(self.failures)) as f64 / self.runs as f64
    }
}
