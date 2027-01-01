//! `rote-sim`：在合成观测上跑完整条流水线，把"挖到了什么、值多少钱"打印出来。
//!
//! 这是产品的评估工具，也是唯一能在 Windows 之外验证算法质量的地方：
//! `cargo run -p rote-sim -- demo`

use std::path::PathBuf;

use rote_core::miner::pattern_signature;
use rote_core::{
    compile, dates, mine, tokenize, CompileCtx, MineCfg, RAction, Recipe, Store, WindowTarget,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let cmd = args.next().unwrap_or_else(|| "demo".to_string());
    match cmd.as_str() {
        "demo" => demo(),
        "write" => {
            let dir = args
                .next()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("./rote-data"));
            write_dataset(&dir);
        }
        "dump" => dump(),
        other => {
            eprintln!("未知命令：{other}\n用法：rote-sim [demo|dump|write <目录>]");
            std::process::exit(2);
        }
    }
}

/// 调参用：把所有候选模式原样打出来，看挖掘器到底卡在哪一步。
fn dump() {
    let events = rote_core::synth::generate(&rote_core::synth::SynthOpts::default());
    let steps = tokenize(&events);
    let cfg = MineCfg::default();
    let pats = mine(&steps, &cfg);
    println!("steps={} patterns={}", steps.len(), pats.len());
    for p in &pats {
        println!(
            "support={:<3} len={:<2} span={:<6} chords={:?} apps={:?}",
            p.support,
            p.items.len(),
            p.median_span_ms,
            p.chord_seqs(),
            p.apps()
        );
        println!("    {:?}", p.items);
    }
}

fn demo() {
    let events = rote_core::synth::generate(&rote_core::synth::SynthOpts::default());
    let steps = tokenize(&events);
    let pats = mine(&steps, &MineCfg::default());
    let ctx = CompileCtx {
        now_ms: dates::now_ms(),
        span_days: 5.0,
        min_weekly_gain_s: 10.0,
    };
    let recipes: Vec<Recipe> = pats.iter().filter_map(|p| compile(p, &steps, &ctx)).collect();

    println!("观测事件 {} 条 → 有效步骤 {} 条", events.len(), steps.len());
    println!("挖出模式 {} 个 → 编译配方 {} 份\n", pats.len(), recipes.len());

    let mut total_weekly = 0.0;
    for (i, r) in recipes.iter().enumerate() {
        total_weekly += r.weekly_gain_s;
        println!(
            "[{}] {}  (重复 {} 次 / {:.1}s，每周可省 {:.0}s)",
            i + 1,
            r.name,
            r.support,
            r.median_span_ms as f64 / 1000.0,
            r.weekly_gain_s
        );
        for s in &r.steps {
            let tag = match &s.action {
                RAction::Focus { target, .. } => match target {
                    WindowTarget::Any => "焦点",
                    WindowTarget::Fixed(_) => "焦点",
                },
                RAction::Chord { .. } => "按键",
                RAction::Paste { mode } => match mode {
                    rote_core::PasteMode::Live => "粘贴",
                    rote_core::PasteMode::Recorded { .. } => "粘贴*",
                },
                RAction::ExpectClip { .. } => "校验",
                RAction::Wait { .. } => "等待",
            };
            println!(
                "    {tag}  {:<44} 见过 {} 次 / 停留中位 {}ms",
                s.narration, s.evidence.occurrences, s.evidence.median_dwell_ms
            );
        }
        println!();
    }

    println!("合计每周可省 {:.0} 秒 ≈ {:.1} 分钟", total_weekly, total_weekly / 60.0);

    if recipes.is_empty() {
        println!("（没有可推荐的配方：先攒够重复再来看）");
    } else {
        let sigs: Vec<String> = pats.iter().map(pattern_signature).collect();
        println!("\n模式指纹（用于去重 / 忽略）：{}", sigs.len());
        for s in sigs.iter().take(3) {
            println!("  {s}");
        }
    }
}

fn write_dataset(dir: &PathBuf) {
    let store = Store::new(dir);
    let events = rote_core::synth::generate_ending_now(5, 9, 0x5eed_1234);

    // 按天分文件，顺便演示存储格式
    let mut by_date: std::collections::BTreeMap<String, Vec<rote_core::RawEvent>> =
        Default::default();
    for e in events {
        by_date
            .entry(dates::utc_date_from_ms(e.ts))
            .or_default()
            .push(e);
    }
    for (date, evs) in &by_date {
        store
            .append_events(date, evs)
            .unwrap_or_else(|e| panic!("写 {date} 失败：{e}"));
    }
    println!(
        "已写入 {} 天的观测到 {}",
        by_date.len(),
        store.events_dir().display()
    );
}
