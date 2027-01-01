//! 数据面：常驻后台线程。
//!
//! 为什么必须拆出来：窗口收起进托盘后，界面可能不再产生新帧，
//! 但"采集落盘 / 周期挖掘 / 热键跑配方"一件都不能停。所以这些统统搬到这里，
//! UI 只读一份快照、下发命令，两边不互相拖累。

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use rote_core::compile::{compile, CompileCtx};
use rote_core::dates;
use rote_core::event::RawEvent;
use rote_core::host::RecipeHost;
use rote_core::ledger::Ledger;
use rote_core::miner::{mine, MineCfg};
use rote_core::recipe::Recipe;
use rote_core::runner::{self, saved_seconds, RunOutcome};
use rote_core::settings::Settings;
use rote_core::store::{ClipText, Store};
use rote_core::tokenize::tokenize;

use crate::capture;
use crate::desktop::WinDesktop;
use crate::plat;

/// 采集层送进来的东西。
pub enum Data {
    Ev(RawEvent),
    /// 剪贴板文本（只在用户允许时才会有）。
    ClipText { hash: String, text: String },
}

/// 界面（或托盘）下发的命令。
pub enum Cmd {
    Approve(String),
    Dismiss(String),
    Delete(String),
    Run { id: String, dry: bool },
    /// 热键 Ctrl+Alt+1..9
    RunSlot(u8),
    SetPaused(bool),
    Settings(Settings),
    LoadDemo,
    Wipe,
    Shutdown(Sender<()>),
}

/// 界面每个帧读一次的只读快照。
#[derive(Clone, Default)]
pub struct View {
    pub candidates: Vec<Recipe>,
    pub recipes: Vec<Recipe>,
    pub ledger: Ledger,
    pub today: String,
    pub events_seen: u64,
    pub clip_texts: usize,
    pub note: Option<String>,
    pub outcome: Option<(String, RunOutcome)>,
    pub outcome_seq: u64,
    pub demo: bool,
    pub settings: Settings,
    pub data_root: PathBuf,
}

/// 前台是不是我们自己的窗口。
fn is_self(app: &str) -> bool {
    app == "rote.exe" || app == "rote-app.exe"
}

pub fn data_root() -> PathBuf {    match std::env::var("APPDATA") {
        Ok(dir) => PathBuf::from(dir).join("Rote"),
        Err(_) => PathBuf::from("./rote-data"),
    }
}

struct Engine {
    store: Store,
    settings: Settings,
    ledger: Ledger,
    recipes: Vec<Recipe>,
    candidates: Vec<Recipe>,
    buffer: Vec<RawEvent>,
    pending_texts: Vec<ClipText>,
    vault: HashMap<String, String>,
    today: String,
    note: Option<(String, Instant)>,
    outcome: Option<(String, RunOutcome)>,
    outcome_seq: u64,
    events_seen: u64,
    demo: bool,
    last_flush: Instant,
    last_mine: Instant,
    last_purge: Instant,
    view: Arc<Mutex<View>>,
}

pub fn spawn(
    data_rx: std::sync::mpsc::Receiver<Data>,
    cmd_rx: std::sync::mpsc::Receiver<Cmd>,
) -> Arc<Mutex<View>> {
    let view = Arc::new(Mutex::new(View::default()));
    let engine = Engine::new(view.clone());
    let handle = view.clone();
    thread::Builder::new()
        .name("rote-engine".into())
        .spawn(move || engine.run(data_rx, cmd_rx))
        .ok();
    handle
}

impl Engine {
    fn new(view: Arc<Mutex<View>>) -> Self {
        let store = Store::new(data_root());
        let _ = store.ensure();
        let settings = store.load_settings();
        let ledger = store.load_ledger();
        let recipes = store.load_recipes();
        let vault = store.load_clip_texts();
        let demo = store.root.join("demo_data").exists();
        let today = plat::local_date();

        capture::set_paused(settings.paused);
        capture::set_record_text(settings.record_clipboard_text);
        capture::set_blocklist(settings.blacklist.clone());

        let mut engine = Self {
            store,
            settings,
            ledger,
            recipes,
            candidates: Vec::new(),
            buffer: Vec::new(),
            pending_texts: Vec::new(),
            vault,
            today,
            note: None,
            outcome: None,
            outcome_seq: 0,
            events_seen: 0,
            demo,
            last_flush: Instant::now(),
            last_mine: Instant::now() - Duration::from_secs(120),
            last_purge: Instant::now(),
            view,
        };
        engine.remine();
        engine
    }

    fn run(mut self, data_rx: std::sync::mpsc::Receiver<Data>, cmd_rx: std::sync::mpsc::Receiver<Cmd>) {
        self.publish();
        loop {
            let mut stop = false;
            while let Ok(cmd) = cmd_rx.try_recv() {
                if self.handle(cmd) {
                    stop = true;
                    break;
                }
            }
            if stop {
                return;
            }

            match data_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(first) => {
                    self.absorb(first);
                    while let Ok(d) = data_rx.try_recv() {
                        self.absorb(d);
                    }
                }
                Err(_) => {}
            }

            if self.last_flush.elapsed() > Duration::from_secs(5) {
                self.flush();
            }
            if self.last_mine.elapsed() > Duration::from_secs(45) {
                self.remine();
            }
            self.publish();
        }
    }

    fn absorb(&mut self, d: Data) {
        match d {
            Data::Ev(e) => {
                let allowed = match e.app() {
                    Some(app) => self.settings.allows(app),
                    None => true,
                };
                if !allowed {
                    return;
                }
                self.events_seen += 1;
                self.buffer.push(e);
            }
            Data::ClipText { hash, text } => {
                let chars = text.chars().count();
                if chars == 0 || chars > 4096 {
                    return;
                }
                self.vault.insert(hash.clone(), text.clone());
                self.pending_texts.push(ClipText {
                    ts: dates::now_ms(),
                    hash,
                    text,
                });
            }
        }
    }

    fn flush(&mut self) {
        let date = plat::local_date();
        if date != self.today && !self.buffer.is_empty() {
            let _ = self.store.append_events(&self.today, &self.buffer);
            self.buffer.clear();
        }
        if !self.buffer.is_empty() {
            let _ = self.store.append_events(&self.today, &self.buffer);
            self.buffer.clear();
        }
        if !self.pending_texts.is_empty() {
            let _ = self.store.append_clip_texts(&self.pending_texts);
            self.pending_texts.clear();
        }
        if date != self.today {
            self.today = date;
        }
        self.last_flush = Instant::now();

        if self.last_purge.elapsed() > Duration::from_secs(1800) {
            let keep_days = self.settings.retention_days.max(1) as usize;
            let _ = self.store.purge(keep_days);
            // 内容比事件敏感，留得更短：按天留 80 条够用了
            let _ = self.store.purge_clip_texts(keep_days * 80);
            self.last_purge = Instant::now();
        }
    }

    fn remine(&mut self) {
        let days = (self.settings.retention_days.max(1).min(30)) as usize;
        let events = self.store.load_recent(days);
        if events.len() < 40 {
            self.candidates.clear();
            return;
        }
        let steps = tokenize(&events);
        let cfg = MineCfg {
            min_support: self.settings.min_support,
            ..Default::default()
        };
        let pats = mine(&steps, &cfg);
        let ctx = CompileCtx {
            now_ms: dates::now_ms(),
            span_days: days as f64,
            min_weekly_gain_s: self.settings.min_weekly_gain_s,
        };
        let mut found: Vec<Recipe> = pats.iter().filter_map(|p| compile(p, &steps, &ctx)).collect();
        found.retain(|r| !self.recipes.iter().any(|x| x.id == r.id));
        self.candidates = found;
    }

    fn execute(&mut self, id: &str, dry: bool) {
        let Some(idx) = self.recipes.iter().position(|r| r.id == id) else {
            return;
        };
        let recipe = self.recipes[idx].clone();
        let mut host = WinDesktop {
            dry,
            vault: self.vault.clone(),
        };

        // 界面点"运行"时窗口刚被藏起来，等它真的让出前台再动手，
        // 否则第一步就会被"前台窗口守卫"拦下。
        if !dry {
            for _ in 0..15 {
                match host.foreground() {
                    Some(fg) if is_self(&fg.app) => host.sleep_ms(80),
                    _ => break,
                }
            }
        }

        let outcome = runner::run(&mut host, &recipe, dry);

        if !dry {
            let saved = saved_seconds(&recipe, &outcome);
            self.recipes[idx].note_run(outcome.ok, saved);
            if outcome.ok {
                self.ledger.record(&self.today, saved);
                let _ = self.store.save_ledger(&self.ledger);
            }
            let _ = self.store.save_recipes(&self.recipes);
        }
        self.note = Some((outcome.summary(), Instant::now() + Duration::from_secs(6)));
        self.outcome = Some((recipe.name, outcome));
        self.outcome_seq += 1;
    }

    fn handle(&mut self, cmd: Cmd) -> bool {
        match cmd {
            Cmd::Approve(id) => {
                if let Some(pos) = self.candidates.iter().position(|r| r.id == id) {
                    let mut r = self.candidates.remove(pos);
                    r.approved = true;
                    self.recipes.push(r);
                    let _ = self.store.save_recipes(&self.recipes);
                    self.note = Some((
                        "已加入配方列表，Ctrl+Alt+1 起手".to_string(),
                        Instant::now() + Duration::from_secs(5),
                    ));
                }
            }
            Cmd::Dismiss(id) => {
                if let Some(pos) = self.candidates.iter().position(|r| r.id == id) {
                    let mut r = self.candidates.remove(pos);
                    r.dismissed = true;
                    self.recipes.push(r);
                    let _ = self.store.save_recipes(&self.recipes);
                    self.note = Some((
                        "已忽略，同一条不会再打扰你".to_string(),
                        Instant::now() + Duration::from_secs(5),
                    ));
                }
            }
            Cmd::Delete(id) => {
                self.recipes.retain(|r| r.id != id);
                let _ = self.store.save_recipes(&self.recipes);
            }
            Cmd::Run { id, dry } => self.execute(&id, dry),
            Cmd::RunSlot(n) => {
                let ids: Vec<String> = self
                    .recipes
                    .iter()
                    .filter(|r| r.approved && !r.dismissed)
                    .map(|r| r.id.clone())
                    .collect();
                match ids.get(n as usize - 1) {
                    Some(id) => self.execute(&id.clone(), false),
                    None => {
                        self.note = Some((
                            format!("还没有第 {n} 条配方"),
                            Instant::now() + Duration::from_secs(4),
                        ))
                    }
                }
            }
            Cmd::SetPaused(v) => {
                self.settings.paused = v;
                capture::set_paused(v);
                let _ = self.store.save_settings(&self.settings);
            }
            Cmd::Settings(s) => {
                self.settings = s;
                capture::set_paused(self.settings.paused);
                capture::set_record_text(self.settings.record_clipboard_text);
                capture::set_blocklist(self.settings.blacklist.clone());
                let _ = self.store.save_settings(&self.settings);
                self.remine();
            }
            Cmd::LoadDemo => self.load_demo(),
            Cmd::Wipe => self.wipe(),
            Cmd::Shutdown(ack) => {
                self.flush();
                let _ = self.store.save_recipes(&self.recipes);
                let _ = self.store.save_ledger(&self.ledger);
                let _ = ack.send(());
                return true;
            }
        }
        self.publish();
        false
    }

    fn load_demo(&mut self) {
        let events = rote_core::synth::generate_ending_now(5, 9, 0x5eed_1234);
        let mut by_date: std::collections::BTreeMap<String, Vec<RawEvent>> = Default::default();
        for e in events {
            by_date
                .entry(dates::utc_date_from_ms(e.ts))
                .or_default()
                .push(e);
        }
        for (d, evs) in &by_date {
            let _ = self.store.append_events(d, evs);
        }
        let _ = std::fs::write(self.store.root.join("demo_data"), b"1");
        self.demo = true;
        self.remine();
        self.note = Some((
            format!("已载入 {} 天演示观测", by_date.len()),
            Instant::now() + Duration::from_secs(5),
        ));
    }

    fn wipe(&mut self) {
        let _ = self.store.wipe();
        let _ = std::fs::remove_file(self.store.root.join("demo_data"));
        self.recipes.clear();
        self.candidates.clear();
        self.ledger = Ledger::default();
        self.buffer.clear();
        self.pending_texts.clear();
        self.vault.clear();
        self.demo = false;
        self.outcome = None;
        self.outcome_seq += 1;
        self.note = Some(("数据已清空".to_string(), Instant::now() + Duration::from_secs(5)));
    }

    fn publish(&self) {
        let note = self
            .note
            .as_ref()
            .filter(|(_, until)| *until > Instant::now())
            .map(|(m, _)| m.clone());
        let view = View {
            candidates: self.candidates.clone(),
            recipes: self.recipes.clone(),
            ledger: self.ledger.clone(),
            today: self.today.clone(),
            events_seen: self.events_seen,
            clip_texts: self.vault.len(),
            note,
            outcome: self.outcome.clone(),
            outcome_seq: self.outcome_seq,
            demo: self.demo,
            settings: self.settings.clone(),
            data_root: self.store.root.clone(),
        };
        if let Ok(mut guard) = self.view.lock() {
            *guard = view;
        }
    }
}
