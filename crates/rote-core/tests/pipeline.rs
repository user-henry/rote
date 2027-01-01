//! 端到端：合成观测 → 挖掘 → 编译 → 执行 → 记账。
//!
//! 这条测试是整个产品的底线：如果这里过不了，说明"看着你干活然后替你按一遍"
//! 这件事在逻辑层就不成立。

use rote_core::host::{RecipeHost, WinRef};
use rote_core::recipe::{PasteMode, Recipe};
use rote_core::runner::saved_seconds;
use rote_core::synth;
use rote_core::{
    compile, mine, run, tokenize, ClipKind, CompileCtx, Evidence, Guard, Ledger, MineCfg, RAction,
    RStep, RawEvent, WindowTarget,
};

// ---------------------------------------------------------------- 测试替身

struct SimHost {
    now: u64,
    windows: Vec<(String, String)>,
    fg: Option<(String, String)>,
    clip: u64,
    sent: Vec<String>,
    vault: std::collections::HashMap<String, String>,
    dry: bool,
}

impl SimHost {
    fn new(dry: bool) -> Self {
        let windows = vec![
            ("excel.exe".to_string(), "订单#n".to_string()),
            ("sapgui.exe".to_string(), "订单查询".to_string()),
            ("explorer.exe".to_string(), "导出设置".to_string()),
            ("explorer.exe".to_string(), "导出预览".to_string()),
            ("code.exe".to_string(), "notes.md".to_string()),
            ("chrome.exe".to_string(), "内部文档".to_string()),
        ];
        Self {
            now: 1_000,
            windows,
            fg: None,
            clip: 1,
            sent: Vec::new(),
            vault: Default::default(),
            dry,
        }
    }
}

impl RecipeHost for SimHost {
    fn now_ms(&self) -> u64 {
        self.now
    }

    fn foreground(&self) -> Option<WinRef> {
        self.fg.as_ref().map(|(a, t)| WinRef {
            app: a.clone(),
            title: t.clone(),
        })
    }

    fn focus(&mut self, app: &str, target: &WindowTarget) -> Result<WinRef, String> {
        let hit = self
            .windows
            .iter()
            .find(|(a, t)| {
                a.eq_ignore_ascii_case(app)
                    && match target {
                        WindowTarget::Any => true,
                        WindowTarget::Fixed(c) => t == c,
                    }
            })
            .cloned();
        match hit {
            Some((a, t)) => {
                self.fg = Some((a.clone(), t.clone()));
                Ok(WinRef { app: a, title: t })
            }
            None => Err(format!("没有匹配 {app} / {target:?} 的窗口")),
        }
    }

    fn send_chord(&mut self, seq: &str) -> Result<(), String> {
        if self.dry {
            return Ok(());
        }
        self.sent.push(seq.to_string());
        if seq == "ctrl+c" {
            self.clip += 1;
        }
        self.now += 150;
        Ok(())
    }

    fn clipboard_seq(&self) -> u64 {
        self.clip
    }

    fn sleep_ms(&mut self, ms: u64) {
        if !self.dry {
            self.now += ms;
        }
    }

    fn is_dry_run(&self) -> bool {
        self.dry
    }

    fn type_text(&mut self, text: &str) -> Result<(), String> {
        if self.dry {
            return Ok(());
        }
        self.sent.push(format!("type:{text}"));
        self.now += 40;
        Ok(())
    }

    fn recorded_text(&self, hash: &str) -> Option<String> {
        self.vault.get(hash).cloned()
    }
}

// ---------------------------------------------------------------- 工具

fn dataset() -> Vec<RawEvent> {
    synth::generate(&synth::SynthOpts::default())
}

fn recipes_from(events: &[RawEvent]) -> Vec<Recipe> {
    let steps = tokenize(events);
    let pats = mine(&steps, &MineCfg::default());
    let ctx = CompileCtx {
        now_ms: 1_700_000_000_000,
        span_days: 5.0,
        min_weekly_gain_s: 10.0,
    };
    pats.iter().filter_map(|p| compile(p, &steps, &ctx)).collect()
}

// ---------------------------------------------------------------- 测试

#[test]
fn discovers_and_compiles_repeating_loops() {
    let events = dataset();
    let recipes = recipes_from(&events);
    assert!(
        recipes.len() >= 2,
        "至少应挖出两条配方，实际 {} 条",
        recipes.len()
    );

    let a = recipes
        .iter()
        .find(|r| r.app_route() == "Excel → SAP")
        .unwrap_or_else(|| {
            panic!(
                "没找到 Excel → SAP 的配方，实际路线：{:?}",
                recipes.iter().map(|r| r.app_route()).collect::<Vec<_>>()
            )
        });

    let chords: Vec<&str> = a
        .steps
        .iter()
        .filter_map(|s| match &s.action {
            RAction::Chord { seq } => Some(seq.as_str()),
            _ => None,
        })
        .collect();
    assert!(chords.contains(&"ctrl+c"), "chords={chords:?}");
    assert!(chords.contains(&"ctrl+f"), "chords={chords:?}");
    assert!(chords.contains(&"enter"), "chords={chords:?}");
    // 复制 + 粘贴在这个流程里成对出现，所以粘贴必须贴"刚复制的新内容"（实时剪贴板）
    assert!(
        a.steps.iter().any(|s| matches!(
            &s.action,
            RAction::Paste {
                mode: PasteMode::Live
            }
        )),
        "应包含实时粘贴步：{:?}",
        a.steps.iter().map(|s| &s.action).collect::<Vec<_>>()
    );

    // 复制之后必须紧跟一步"确认剪贴板真的变了"
    assert!(
        a.steps
            .iter()
            .any(|s| matches!(s.action, RAction::ExpectClip { .. })),
        "配方里应该包含剪贴板校验步"
    );

    // 每步都得有证据，否则审阅时是空话
    assert!(a.steps.iter().all(|s| s.narration.len() > 1));
    assert!(a.weekly_gain_s > 0.0);
    assert!(a.median_span_ms >= 3_000, "span={}", a.median_span_ms);
}

#[test]
fn infers_slot_for_window_that_differs_each_time() {
    let events = dataset();
    let steps = tokenize(&events);
    let pats = mine(&steps, &MineCfg::default());
    let ctx = CompileCtx {
        now_ms: 0,
        span_days: 5.0,
        min_weekly_gain_s: 5.0,
    };
    let recipes: Vec<Recipe> = pats.iter().filter_map(|p| compile(p, &steps, &ctx)).collect();

    let slotted = recipes.iter().any(|r| {
        r.steps.iter().any(|s| {
            matches!(
                &s.action,
                RAction::Focus {
                    target: WindowTarget::Any,
                    ..
                }
            )
        })
    });
    assert!(slotted, "每次停在不同窗口的那条流程应该被识别成槽位");
}

#[test]
fn runs_end_to_end_and_books_real_savings() {
    let events = dataset();
    let recipes = recipes_from(&events);
    let recipe = recipes
        .iter()
        .find(|r| r.app_route() == "Excel → SAP")
        .expect("需要 Excel → SAP 配方");

    let mut host = SimHost::new(false);
    let outcome = run(&mut host, recipe, false);
    assert!(outcome.ok, "执行失败：{:?}", outcome.abort);
    assert_eq!(outcome.steps_done, recipe.steps.len());
    assert!(host.sent.contains(&"ctrl+c".to_string()));
    assert!(host.sent.contains(&"enter".to_string()));

    let saved = saved_seconds(recipe, &outcome);
    assert!(saved > 0.0, "应记到正收益，实际 {saved}");

    let mut ledger = Ledger::default();
    ledger.record("2027-01-01", saved);
    assert!(ledger.day("2027-01-01").saved_s > 0.0);
    assert_eq!(ledger.day("2027-01-01").runs, 1);
}

#[test]
fn refuses_to_fire_in_the_wrong_window() {
    let recipe = Recipe {
        id: "guard-test".into(),
        name: "test".into(),
        steps: vec![RStep {
            action: RAction::Chord {
                seq: "ctrl+a".into(),
            },
            narration: "按下 Ctrl + A".into(),
            evidence: Evidence::default(),
            guard: Guard {
                expect_app: Some("excel.exe".into()),
            },
        }],
        support: 3,
        span_days: 7.0,
        median_span_ms: 5_000,
        weekly_gain_s: 100.0,
        created_at: 0,
        approved: true,
        runs: 0,
        failures: 0,
        saved_s: 0.0,
        dismissed: false,
    };

    let mut host = SimHost::new(false);
    host.fg = Some(("chrome.exe".into(), "某个网页".into()));
    let outcome = run(&mut host, &recipe, false);

    assert!(!outcome.ok, "前置条件不符时必须中止");
    assert!(outcome.abort.unwrap().contains("已中止"));
    assert!(host.sent.is_empty(), "中止后一个键都不该发出去");
}

#[test]
fn dry_run_has_no_side_effects() {
    let events = dataset();
    let recipes = recipes_from(&events);
    let recipe = recipes
        .iter()
        .find(|r| r.app_route() == "Excel → SAP")
        .expect("需要 Excel → SAP 配方");

    let mut host = SimHost::new(true);
    let outcome = run(&mut host, recipe, true);
    assert!(outcome.ok);
    assert!(outcome.dry_run);
    assert!(host.sent.is_empty(), "预演不许产生任何按键");
    assert_eq!(saved_seconds(recipe, &outcome), 0.0, "预演不算收益");
}

#[test]
fn pastes_recorded_content_when_the_copy_happened_before_the_flow() {
    // 现实场景：先复制，再跑一段"粘贴 → 回车"。这种配方里没有复制动作，
    // 实时剪贴板随时可能被别的东西覆盖，所以必须贴采集时记下来的那份。
    let mut events: Vec<RawEvent> = Vec::new();
    let mut t = 1_000u64;
    for _ in 0..4 {
        // 在 Excel 里复制某个订单号（流程开始之前）
        events.push(RawEvent::focus(t, "excel.exe", "订单#n"));
        events.push(RawEvent::clip(t + 200, ClipKind::Number, "hash-42", 6));
        events.push(RawEvent::focus(t + 900, "sapgui.exe", "订单查询"));
        events.push(RawEvent::chord(t + 1_500, "ctrl+v"));
        events.push(RawEvent::chord(t + 1_900, "enter"));
        t += 20_000;
    }
    let steps = tokenize(&events);
    let pats = mine(&steps, &MineCfg::default());
    let ctx = CompileCtx {
        now_ms: 0,
        span_days: 5.0,
        min_weekly_gain_s: 5.0,
    };
    let recipes: Vec<Recipe> = pats.iter().filter_map(|p| compile(p, &steps, &ctx)).collect();
    let r = recipes.first().expect("应挖到粘贴流程");

    let recorded = r.steps.iter().find_map(|s| match &s.action {
        RAction::Paste {
            mode: PasteMode::Recorded { hash },
        } => Some(hash.clone()),
        _ => None,
    });
    assert_eq!(
        recorded.as_deref(),
        Some("hash-42"),
        "应绑到那次复制的内容：{:?}",
        r.steps.iter().map(|s| &s.action).collect::<Vec<_>>()
    );

    // 这次剪贴板变化发生在流程外，回放时不该硬校验（硬校验必然误报中止）
    assert!(r
        .steps
        .iter()
        .all(|s| !matches!(s.action, RAction::ExpectClip { strict: true, .. })));

    let mut host = SimHost::new(false);
    host.vault.insert("hash-42".into(), "123456".into());
    let out = run(&mut host, r, false);
    assert!(out.ok, "{:?}", out.abort);
    assert!(
        host.sent.iter().any(|s| s == "type:123456"),
        "应直接注入记录的内容：{:?}",
        host.sent
    );
}

#[test]
fn falls_back_to_live_clipboard_when_recording_is_missing() {
    let mut events: Vec<RawEvent> = Vec::new();
    let mut t = 1_000u64;
    for _ in 0..4 {
        events.push(RawEvent::focus(t, "excel.exe", "订单#n"));
        events.push(RawEvent::clip(t + 200, ClipKind::Number, "gone", 6));
        events.push(RawEvent::focus(t + 900, "sapgui.exe", "订单查询"));
        events.push(RawEvent::chord(t + 1_500, "ctrl+v"));
        t += 20_000;
    }
    let steps = tokenize(&events);
    let pats = mine(&steps, &MineCfg::default());
    let ctx = CompileCtx {
        now_ms: 0,
        span_days: 5.0,
        min_weekly_gain_s: 3.0,
    };
    let recipes: Vec<Recipe> = pats.iter().filter_map(|p| compile(p, &steps, &ctx)).collect();
    let r = recipes.first().expect("应挖到配方");

    // 内容记录被关掉 / 已过期 → 退回实时剪贴板，而不是报错
    let mut host = SimHost::new(false);
    let out = run(&mut host, r, false);
    assert!(out.ok, "{:?}", out.abort);
    assert!(
        host.sent.iter().any(|s| s == "ctrl+v"),
        "应退回 Ctrl+V：{:?}",
        host.sent
    );
}

#[test]
fn pattern_signature_is_stable_for_dedup() {
    let events = dataset();
    let steps = tokenize(&events);
    let a = mine(&steps, &MineCfg::default());
    let b = mine(&steps, &MineCfg::default());
    let sa: Vec<String> = a.iter().map(rote_core::miner::pattern_signature).collect();
    let sb: Vec<String> = b.iter().map(rote_core::miner::pattern_signature).collect();
    assert_eq!(sa, sb, "同样输入必须挖出同样的模式（否则 UI 会反复推送同一条）");
}
