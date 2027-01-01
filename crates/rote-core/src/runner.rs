//! 执行器：一个保守的状态机。
//!
//! 设计立场：**宁可中止，绝不盲点**。自动化工具最伤人的地方就是"在错误的窗口里
//! 按了正确的键"，所以每一步都带前置条件，剪贴板步骤要等序号真的变化。

use crate::host::RecipeHost;
use crate::recipe::{RAction, Recipe};
use crate::text::app_display;

#[derive(Clone, Debug)]
pub struct RunOutcome {
    pub ok: bool,
    pub steps_done: usize,
    pub total_steps: usize,
    pub elapsed_ms: u64,
    pub journal: Vec<String>,
    pub abort: Option<String>,
    pub dry_run: bool,
}

impl RunOutcome {
    pub fn summary(&self) -> String {
        if self.ok {
            format!(
                "{} 步全部完成，用时 {:.1}s",
                self.steps_done,
                self.elapsed_ms as f64 / 1000.0
            )
        } else {
            format!(
                "第 {} 步中止：{}",
                self.steps_done + 1,
                self.abort.clone().unwrap_or_default()
            )
        }
    }
}

pub fn run(host: &mut dyn RecipeHost, recipe: &Recipe, dry_run: bool) -> RunOutcome {
    let start = host.now_ms();
    let total = recipe.steps.len();
    let mut journal: Vec<String> = Vec::with_capacity(total);
    let mut done = 0usize;
    // "剪贴板变了没有"必须相对上一步动作之前的状态来判断
    let mut clip_before = host.clipboard_seq();

    macro_rules! bail {
        ($reason:expr) => {{
            let reason: String = $reason;
            journal.push(format!("✗ {reason}"));
            return RunOutcome {
                ok: false,
                steps_done: done,
                total_steps: total,
                elapsed_ms: host.now_ms().saturating_sub(start),
                journal,
                abort: Some(reason),
                dry_run,
            };
        }};
    }

    for step in recipe.steps.iter() {
        // 会改动系统的步骤统一先验前置条件：不在错误的窗口里按键，也不在错误的窗口里粘贴
        if matches!(
            step.action,
            RAction::Chord { .. } | RAction::Paste { .. }
        ) && !dry_run
        {
            if let Some(expected) = &step.guard.expect_app {
                match host.foreground() {
                    Some(fg) if fg.app.eq_ignore_ascii_case(expected) => {}
                    Some(fg) => bail!(format!(
                        "前台是 {}，不是 {}；已中止（不在错误窗口里动手）",
                        app_display(&fg.app),
                        app_display(expected)
                    )),
                    None => bail!("读不到前台窗口；已中止".to_string()),
                }
            }
        }

        match &step.action {
            RAction::Wait { ms } => {
                if !dry_run {
                    host.sleep_ms(*ms);
                }
                journal.push(step.narration.clone());
            }

            RAction::Focus { app, target } => {
                if dry_run {
                    journal.push(format!("◦ [预演] {}", step.narration));
                } else {
                    match host.focus(app, target) {
                        Ok(w) => journal.push(format!(
                            "✓ {}{}",
                            step.narration,
                            if w.title.is_empty() {
                                String::new()
                            } else {
                                format!(" → 已聚焦「{}」", w.title)
                            }
                        )),
                        Err(e) => bail!(format!("{} 没找到：{e}", app_display(app))),
                    }
                }
            }

            RAction::Chord { seq } => {
                clip_before = host.clipboard_seq();
                if dry_run {
                    journal.push(format!("◦ [预演] {}", step.narration));
                } else {
                    match host.send_chord(seq) {
                        Ok(()) => journal.push(format!("✓ {}", step.narration)),
                        Err(e) => bail!(format!("发送 {seq} 失败：{e}")),
                    }
                }
            }

            RAction::Paste { mode } => {
                clip_before = host.clipboard_seq();
                if dry_run {
                    journal.push(format!("◦ [预演] {}", step.narration));
                } else {
                    match host.paste(mode) {
                        Ok(()) => journal.push(format!("✓ {}", step.narration)),
                        Err(e) => bail!(format!("粘贴失败：{e}")),
                    }
                }
            }

            RAction::ExpectClip {
                kind,
                timeout_ms,
                strict,
            } => {
                if dry_run || !strict {
                    journal.push(format!("· {}", step.narration));
                } else {
                    let base = clip_before;
                    let t0 = host.now_ms();
                    loop {
                        host.sleep_ms(25);
                        if host.clipboard_seq() != base {
                            break;
                        }
                        if host.now_ms().saturating_sub(t0) > *timeout_ms {
                            bail!(format!(
                                "剪贴板没有变化：{}可能没复制成功，已中止",
                                kind.label()
                            ));
                        }
                    }
                    journal.push(format!("✓ {}", step.narration));
                }
            }
        }
        done += 1;
    }

    RunOutcome {
        ok: true,
        steps_done: done,
        total_steps: total,
        elapsed_ms: host.now_ms().saturating_sub(start),
        journal,
        abort: None,
        dry_run,
    }
}

/// 一次成功执行实际省下了多少秒（用观测到的中位耗时对比真实耗时）。
pub fn saved_seconds(recipe: &Recipe, outcome: &RunOutcome) -> f64 {
    if !outcome.ok || outcome.dry_run {
        return 0.0;
    }
    ((recipe.median_span_ms as f64 - outcome.elapsed_ms as f64) / 1000.0).max(0.0)
}
