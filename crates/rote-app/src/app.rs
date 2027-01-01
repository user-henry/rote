//! 界面：只读一份快照（[`View`]），只下发命令（[`Cmd`]）。
//!
//! 这样做的直接好处：窗口收起进托盘、甚至一帧都不渲染的时候，
//! 采集、挖掘、热键跑配方仍然由后台引擎照常进行。

use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use egui::{
    Align, Color32, FontData, FontDefinitions, FontFamily, Frame, Layout, Margin, RichText,
    Rounding, ScrollArea, Vec2,
};

use rote_core::ledger::humanize_seconds;
use rote_core::miner::WindowTarget;
use rote_core::recipe::{RAction, RStep, Recipe};
use rote_core::settings::Settings;

use crate::capture::{self, UiMsg};
use crate::engine::{self, Cmd, View};
use crate::plat;
use crate::tray;

const BG: Color32 = Color32::from_rgb(0x12, 0x14, 0x19);
const CARD: Color32 = Color32::from_rgb(0x1b, 0x1e, 0x25);
const CARD_SEL: Color32 = Color32::from_rgb(0x25, 0x2a, 0x34);
const TEXT: Color32 = Color32::from_rgb(0xe8, 0xeb, 0xf1);
const DIM: Color32 = Color32::from_rgb(0x8a, 0x92, 0xa2);
const ACCENT: Color32 = Color32::from_rgb(0x6e, 0xe7, 0xa8);
const WARN: Color32 = Color32::from_rgb(0xff, 0xc4, 0x6b);
const BLUE: Color32 = Color32::from_rgb(0x7f, 0xb0, 0xff);

const WINDOW_TITLE: &str = "手熟 Rote";

#[derive(PartialEq, Eq, Clone, Copy)]
enum Tab {
    Discover,
    Ledger,
    Settings,
}

pub fn run() {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1080.0, 720.0])
            .with_min_inner_size([900.0, 560.0])
            .with_title(WINDOW_TITLE),
        ..Default::default()
    };
    let _ = eframe::run_native(
        WINDOW_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(RoteApp::new(cc)))),
    );
}

/// Windows 自带微软雅黑，直接借用系统字体，不把 10MB 字库塞进 exe。
fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let candidates = [
        "C:\\Windows\\Fonts\\msyh.ttc",
        "C:\\Windows\\Fonts\\msyhl.ttc",
        "C:\\Windows\\Fonts\\simhei.ttf",
        "C:\\Windows\\Fonts\\Deng.ttf",
        "C:\\Windows\\Fonts\\simsun.ttc",
    ];
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            let data = FontData::from_owned(bytes);
            fonts.font_data.insert("cjk".to_owned(), data);
            if let Some(list) = fonts.families.get_mut(&FontFamily::Proportional) {
                list.insert(0, "cjk".to_owned());
            }
            if let Some(list) = fonts.families.get_mut(&FontFamily::Monospace) {
                list.push("cjk".to_owned());
            }
            break;
        }
    }
    ctx.set_fonts(fonts);
}

fn apply_style(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = BG;
    visuals.window_fill = CARD;
    visuals.extreme_bg_color = Color32::from_rgb(0x0e, 0x10, 0x14);
    visuals.selection.bg_fill = ACCENT.gamma_multiply(0.35);
    visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0, CARD_SEL);
    visuals.widgets.inactive.bg_fill = CARD_SEL;
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(0x30, 0x36, 0x42);
    visuals.widgets.active.bg_fill = ACCENT.gamma_multiply(0.4);
    ctx.set_visuals(visuals);
    ctx.style_mut(|s| {
        s.spacing.item_spacing = Vec2::new(8.0, 8.0);
        s.spacing.button_padding = Vec2::new(10.0, 6.0);
    });
}

pub struct RoteApp {
    view: Arc<Mutex<View>>,
    cmd: Sender<Cmd>,
    ui_rx: Receiver<UiMsg>,
    tab: Tab,
    selected: Option<String>,
    // 设置页用一份草稿，避免拖滑块时被后台回声打断
    synced: bool,
    draft: Settings,
    whitelist_text: String,
    blacklist_text: String,
    dirty_at: Option<Instant>,
    autostart_note: Option<String>,
    minimized: bool,
    quitting: bool,
    /// 跑完之后在这里等结果，回来就把窗口显示出来（带 15 秒兜底）
    show_after: Option<(u64, Instant)>,
    start_hidden: bool,
}

impl RoteApp {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_fonts(&cc.egui_ctx);
        apply_style(&cc.egui_ctx);

        let (data_tx, data_rx) = channel();
        let (cmd_tx, cmd_rx) = channel();
        let (ui_tx, ui_rx) = channel();

        let view = engine::spawn(data_rx, cmd_rx);
        capture::start(data_tx, cmd_tx.clone(), ui_tx.clone());
        tray::start("手熟 Rote · 后台学习你的重复动作", cmd_tx.clone(), ui_tx);

        let mut draft = Settings::default();
        draft.autostart = plat::autostart_enabled();

        Self {
            view,
            cmd: cmd_tx,
            ui_rx,
            tab: Tab::Discover,
            selected: None,
            synced: false,
            draft,
            whitelist_text: String::new(),
            blacklist_text: String::new(),
            dirty_at: None,
            autostart_note: None,
            minimized: false,
            quitting: false,
            show_after: None,
            start_hidden: std::env::args().any(|a| a == "--minimized"),
        }
    }

    fn sync_draft(&mut self, s: &Settings) {
        if !self.synced {
            self.draft = s.clone();
            self.draft.autostart = plat::autostart_enabled();
            self.whitelist_text = s.whitelist.join(", ");
            self.blacklist_text = s.blacklist.join(", ");
            self.synced = true;
        }
    }

    fn push_settings(&mut self) {
        self.draft.whitelist = split_list(&self.whitelist_text);
        self.draft.blacklist = split_list(&self.blacklist_text);
        let _ = self.cmd.send(Cmd::Settings(self.draft.clone()));
        self.dirty_at = Some(Instant::now());
    }

    fn request_run(&mut self, ctx: &egui::Context, id: &str, outcome_seq: u64) {
        // 先把自己藏起来：不然"前台窗口守卫"看到的就是 Rote 自己。
        // 命令立刻发出去，引擎那边会等我们真的让出前台再动手。
        self.minimized = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        self.show_after = Some((outcome_seq, Instant::now()));
        let _ = self.cmd.send(Cmd::Run {
            id: id.to_string(),
            dry: false,
        });
        ctx.request_repaint_after(Duration::from_millis(120));
    }

    fn show_window(&mut self, ctx: &egui::Context) {
        self.minimized = false;
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    }

    fn quit(&mut self, ctx: &egui::Context) {
        self.quitting = true;
        let (ack_tx, ack_rx) = channel();
        let _ = self.cmd.send(Cmd::Shutdown(ack_tx));
        let _ = ack_rx.recv_timeout(Duration::from_secs(3));
        tray::teardown();
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    // ------------------------------------------------------------ 顶部 / 底部

    fn top_bar(&mut self, ui: &mut egui::Ui, v: &View) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("手熟").size(20.0).strong().color(TEXT));
            ui.label(RichText::new("Rote").size(20.0).color(ACCENT));
            ui.label(
                RichText::new("把重复动作编译成一个键")
                    .size(12.0)
                    .color(DIM),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if v.settings.paused {
                    if ui
                        .add(egui::Button::new(RichText::new("恢复采集").size(12.0)).fill(CARD_SEL))
                        .clicked()
                    {
                        let _ = self.cmd.send(Cmd::SetPaused(false));
                        self.synced = false;
                    }
                } else if ui
                    .add(egui::Button::new(RichText::new("暂停采集").size(12.0)).fill(CARD_SEL))
                    .clicked()
                {
                    let _ = self.cmd.send(Cmd::SetPaused(true));
                    self.synced = false;
                }
                let pill = if v.settings.paused {
                    ("已暂停", WARN)
                } else {
                    ("采集中", ACCENT)
                };
                ui.label(RichText::new(format!("● {}", pill.0)).size(12.0).color(pill.1));
                ui.separator();
                for (tab, name) in [
                    (Tab::Discover, "发现"),
                    (Tab::Ledger, "台账"),
                    (Tab::Settings, "设置"),
                ] {
                    if ui
                        .selectable_label(self.tab == tab, RichText::new(name).size(13.0))
                        .clicked()
                    {
                        self.tab = tab;
                    }
                }
            });
        });
    }

    fn bottom_bar(&mut self, ui: &mut egui::Ui, v: &View) {
        let today = v.ledger.day(&v.today);
        ui.horizontal(|ui| {
            ui.label(RichText::new("今日省下").size(12.0).color(DIM));
            ui.label(
                RichText::new(humanize_seconds(today.saved_s))
                    .size(14.0)
                    .strong()
                    .color(ACCENT),
            );
            ui.label(
                RichText::new(format!("（{} 次）", today.runs))
                    .size(11.0)
                    .color(DIM),
            );
            ui.separator();
            ui.label(RichText::new("近 7 天").size(12.0).color(DIM));
            ui.label(
                RichText::new(humanize_seconds(v.ledger.last_week()))
                    .size(14.0)
                    .strong()
                    .color(ACCENT),
            );
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                match &v.note {
                    Some(msg) => {
                        ui.label(RichText::new(msg).size(11.0).color(TEXT));
                    }
                    None => {
                        ui.label(
                            RichText::new("Ctrl+Alt+R 显隐 · Ctrl+Alt+1~9 跑配方 · 关窗口收进托盘")
                                .size(11.0)
                                .color(DIM),
                        );
                    }
                }
            });
        });
    }

    // ------------------------------------------------------------ 列表 / 详情

    fn list_panel(&mut self, ui: &mut egui::Ui, v: &View) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if v.demo {
                    Frame::none()
                        .fill(WARN.gamma_multiply(0.12))
                        .rounding(Rounding::same(8.0))
                        .inner_margin(Margin::symmetric(10.0, 8.0))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(
                                    "当前是演示观测，不是你的真实操作。实跑会找不到那些窗口。",
                                )
                                .size(11.0)
                                .color(WARN),
                            );
                        });
                    ui.add_space(6.0);
                }

                ui.label(
                    RichText::new(format!("待审阅 {}", v.candidates.len()))
                        .size(12.0)
                        .color(DIM),
                );
                if v.candidates.is_empty() {
                    ui.label(
                        RichText::new("还没有发现。继续干活就行，重复到第 3 次它会开口。")
                            .size(12.0)
                            .color(DIM),
                    );
                }
                ui.add_space(4.0);
                for r in &v.candidates {
                    self.card(ui, r, false);
                }

                ui.add_space(10.0);
                let approved: Vec<&Recipe> =
                    v.recipes.iter().filter(|r| r.approved && !r.dismissed).collect();
                ui.label(
                    RichText::new(format!("我的配方 {}", approved.len()))
                        .size(12.0)
                        .color(DIM),
                );
                ui.add_space(4.0);
                for r in approved {
                    self.card(ui, r, true);
                }
            });
    }

    fn card(&mut self, ui: &mut egui::Ui, r: &Recipe, approved: bool) {
        let selected = self.selected.as_deref() == Some(r.id.as_str());
        let fill = if selected { CARD_SEL } else { CARD };
        let resp = Frame::none()
            .fill(fill)
            .rounding(Rounding::same(9.0))
            .inner_margin(Margin::symmetric(12.0, 10.0))
            .show(ui, |ui| {
                ui.set_width(ui.available_width() - 4.0);
                ui.label(RichText::new(&r.name).size(13.0).strong().color(TEXT));
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if approved { "已批准" } else { "新发现" })
                            .size(10.0)
                            .color(if approved { BLUE } else { ACCENT }),
                    );
                    ui.label(
                        RichText::new(format!(
                            "每周省 {} · 见过 {} 次",
                            humanize_seconds(r.weekly_gain_s),
                            r.support
                        ))
                        .size(10.5)
                        .color(DIM),
                    );
                });
            })
            .response;

        if resp.interact(egui::Sense::click()).clicked() {
            self.selected = Some(r.id.clone());
            self.tab = Tab::Discover;
        }
        ui.add_space(6.0);
    }

    fn detail_panel(&mut self, ui: &mut egui::Ui, v: &View, ctx: &egui::Context) {
        let Some(id) = self.selected.clone() else {
            ui.add_space(40.0);
            ui.vertical_centered(|ui| {
                ui.label(RichText::new("左侧选一条配方").size(13.0).color(DIM));
            });
            return;
        };
        let in_candidates = v.candidates.iter().any(|r| r.id == id);
        let recipe = v
            .candidates
            .iter()
            .chain(v.recipes.iter())
            .find(|r| r.id == id)
            .cloned();
        let Some(recipe) = recipe else {
            self.selected = None;
            return;
        };

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(if in_candidates { "新发现" } else { "配方" })
                            .size(11.0)
                            .color(if in_candidates { ACCENT } else { BLUE }),
                    );
                    ui.label(RichText::new(&recipe.name).size(17.0).strong().color(TEXT));
                });
                ui.label(
                    RichText::new(format!(
                        "{} 天内重复 {} 次 · 每次原本 {:.1}s · 预计每周省 {}",
                        recipe.span_days.round() as i64,
                        recipe.support,
                        recipe.median_span_ms as f64 / 1000.0,
                        humanize_seconds(recipe.weekly_gain_s)
                    ))
                    .size(12.0)
                    .color(DIM),
                );
                if recipe.runs > 0 {
                    ui.label(
                        RichText::new(format!(
                            "已运行 {} 次 · 成功率 {:.0}% · 累计省下 {}",
                            recipe.runs,
                            recipe.success_rate() * 100.0,
                            humanize_seconds(recipe.saved_s)
                        ))
                        .size(12.0)
                        .color(ACCENT),
                    );
                }
                ui.add_space(10.0);

                Frame::none()
                    .fill(CARD)
                    .rounding(Rounding::same(10.0))
                    .inner_margin(Margin::symmetric(14.0, 12.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width() - 2.0);
                        ui.label(
                            RichText::new("分镜（它会替你做的事）")
                                .size(11.0)
                                .color(DIM),
                        );
                        ui.add_space(6.0);
                        for (i, step) in recipe.steps.iter().enumerate() {
                            step_row(ui, i + 1, step);
                        }
                    });

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if in_candidates {
                        if ui.add(primary("批准并可用")).clicked() {
                            let _ = self.cmd.send(Cmd::Approve(id.clone()));
                            self.selected = Some(id.clone());
                        }
                        if ui.add(ghost("试跑（不动手）")).clicked() {
                            let _ = self.cmd.send(Cmd::Run {
                                id: id.clone(),
                                dry: true,
                            });
                        }
                        if ui.add(ghost("忽略")).clicked() {
                            let _ = self.cmd.send(Cmd::Dismiss(id.clone()));
                            self.selected = None;
                        }
                    } else {
                        if ui.add(primary("运行一次")).clicked() {
                            self.request_run(ctx, &id, v.outcome_seq);
                        }
                        if ui.add(ghost("试跑（不动手）")).clicked() {
                            let _ = self.cmd.send(Cmd::Run {
                                id: id.clone(),
                                dry: true,
                            });
                        }
                        if ui.add(ghost("删除")).clicked() {
                            let _ = self.cmd.send(Cmd::Delete(id.clone()));
                            self.selected = None;
                        }
                    }
                });

                if let Some((name, outcome)) = &v.outcome {
                    ui.add_space(10.0);
                    let color = if outcome.ok { ACCENT } else { WARN };
                    Frame::none()
                        .fill(CARD)
                        .rounding(Rounding::same(10.0))
                        .inner_margin(Margin::symmetric(14.0, 12.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width() - 2.0);
                            ui.label(
                                RichText::new(format!(
                                    "{}：{}",
                                    if outcome.dry_run { "试跑结果" } else { "运行结果" },
                                    name
                                ))
                                .size(11.0)
                                .color(DIM),
                            );
                            ui.label(RichText::new(outcome.summary()).size(13.0).color(color));
                            ui.add_space(4.0);
                            for line in &outcome.journal {
                                ui.label(RichText::new(line).size(11.5).color(DIM));
                            }
                        });
                }
            });
    }

    // ------------------------------------------------------------ 台账 / 设置

    fn ledger_panel(&mut self, ui: &mut egui::Ui, v: &View) {
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(RichText::new("省下来的时间").size(17.0).strong().color(TEXT));
                ui.label(
                    RichText::new("只统计「真的省下来」的：一次原本耗时减去这次实际耗时。")
                        .size(11.5)
                        .color(DIM),
                );
                ui.add_space(12.0);

                ui.horizontal(|ui| {
                    stat_box(ui, "今日", humanize_seconds(v.ledger.day(&v.today).saved_s));
                    stat_box(ui, "近 7 天", humanize_seconds(v.ledger.last_week()));
                    stat_box(ui, "累计", humanize_seconds(v.ledger.total()));
                });

                ui.add_space(16.0);
                let recent = v.ledger.recent(14);
                if recent.is_empty() {
                    ui.label(
                        RichText::new("还没有记录。跑一次配方就会出现在这里。")
                            .size(12.0)
                            .color(DIM),
                    );
                } else {
                    let max = recent.iter().map(|(_, x)| *x).fold(0.0f64, f64::max).max(1.0);
                    let (rect, _) = ui.allocate_exact_size(
                        Vec2::new(ui.available_width(), 120.0),
                        egui::Sense::hover(),
                    );
                    let n = recent.len().max(1);
                    let bw = rect.width() / n as f32;
                    for (i, (_, value)) in recent.iter().enumerate() {
                        let h = ((value / max) as f32 * (rect.height() - 18.0)).max(2.0);
                        let x = rect.left() + i as f32 * bw;
                        let bar = egui::Rect::from_min_max(
                            egui::pos2(x + bw * 0.2, rect.bottom() - h - 14.0),
                            egui::pos2(x + bw * 0.8, rect.bottom() - 14.0),
                        );
                        ui.painter().rect_filled(bar, Rounding::same(3.0), ACCENT);
                        if i == recent.len() - 1 || *value == max {
                            ui.painter().text(
                                egui::pos2(bar.center().x, bar.top() - 8.0),
                                egui::Align2::CENTER_CENTER,
                                humanize_seconds(*value),
                                egui::FontId::proportional(10.0),
                                DIM,
                            );
                        }
                    }
                }

                ui.add_space(18.0);
                ui.label(RichText::new("按配方").size(12.0).color(DIM));
                ui.add_space(4.0);
                let rows: Vec<(String, u32, f64)> = v
                    .recipes
                    .iter()
                    .filter(|r| r.approved && !r.dismissed)
                    .map(|r| (r.name.clone(), r.runs, r.saved_s))
                    .collect();
                if rows.is_empty() {
                    ui.label(RichText::new("（还没有已批准的配方）").size(12.0).color(DIM));
                }
                for (name, runs, saved) in rows {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).size(12.5).color(TEXT));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(
                                RichText::new(humanize_seconds(saved))
                                    .size(12.5)
                                    .strong()
                                    .color(ACCENT),
                            );
                            ui.label(RichText::new(format!("{runs} 次")).size(11.0).color(DIM));
                        });
                    });
                }
            });
    }

    fn settings_panel(&mut self, ui: &mut egui::Ui, v: &View, ctx: &egui::Context) {
        self.sync_draft(&v.settings);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.label(RichText::new("设置").size(17.0).strong().color(TEXT));
                ui.add_space(10.0);

                let mut changed = false;
                if ui
                    .checkbox(&mut self.draft.paused, "暂停采集")
                    .changed()
                {
                    let _ = self.cmd.send(Cmd::SetPaused(self.draft.paused));
                    changed = true;
                }
                if ui
                    .checkbox(&mut self.draft.capture_clipboard, "采集剪贴板变化（类型/长度/哈希）")
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(
                        &mut self.draft.record_clipboard_text,
                        "同时记录剪贴板文本（用于回放时模拟粘贴，本机明文保存）",
                    )
                    .changed()
                {
                    changed = true;
                }
                if ui
                    .checkbox(&mut self.draft.autostart, "开机自启（最小化到托盘）")
                    .changed()
                {
                    match plat::set_autostart(self.draft.autostart) {
                        Ok(()) => self.autostart_note = None,
                        Err(e) => {
                            // 写注册表失败就把开关拨回去，别给假状态
                            self.draft.autostart = plat::autostart_enabled();
                            self.autostart_note = Some(e);
                        }
                    }
                }
                if let Some(note) = &self.autostart_note {
                    ui.label(RichText::new(note).size(11.0).color(WARN));
                }

                ui.add_space(12.0);
                ui.label(
                    RichText::new("只采集这些应用（留空 = 除黑名单外全采）")
                        .size(11.5)
                        .color(DIM),
                );
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.whitelist_text)
                            .hint_text("excel.exe, sapgui.exe")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }

                ui.add_space(6.0);
                ui.label(RichText::new("永不采集（密码管理器等）").size(11.5).color(DIM));
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.blacklist_text)
                            .hint_text("keepass.exe")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                }

                ui.add_space(14.0);
                ui.label(
                    RichText::new(format!("至少重复 {} 次才推荐", self.draft.min_support))
                        .size(11.5)
                        .color(DIM),
                );
                let mut support = self.draft.min_support as u32;
                if ui.add(egui::Slider::new(&mut support, 2..=10)).changed() {
                    self.draft.min_support = support as usize;
                    changed = true;
                }

                ui.label(
                    RichText::new(format!(
                        "每周至少可省 {} 秒才推荐",
                        self.draft.min_weekly_gain_s.round() as i64
                    ))
                    .size(11.5)
                    .color(DIM),
                );
                if ui
                    .add(egui::Slider::new(
                        &mut self.draft.min_weekly_gain_s,
                        5.0..=300.0,
                    ))
                    .changed()
                {
                    changed = true;
                }

                ui.label(
                    RichText::new(format!("保留 {} 天的观测", self.draft.retention_days))
                        .size(11.5)
                        .color(DIM),
                );
                let mut days = self.draft.retention_days;
                if ui.add(egui::Slider::new(&mut days, 1..=30)).changed() {
                    self.draft.retention_days = days;
                    changed = true;
                }

                if changed {
                    self.push_settings();
                }

                ui.add_space(18.0);
                ui.separator();
                ui.add_space(8.0);
                ui.label(RichText::new("隐私").size(12.0).color(DIM));
                ui.label(
                    RichText::new(format!(
                        "本次已采集 {} 条形状事件；已记录 {} 条剪贴板内容。不存按键内容、不联网。",
                        v.events_seen, v.clip_texts
                    ))
                    .size(11.5)
                    .color(DIM),
                );
                ui.label(
                    RichText::new(format!("数据目录：{}", v.data_root.display()))
                        .size(11.0)
                        .color(DIM),
                );

                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    if ui.add(ghost("载入演示观测")).clicked() {
                        let _ = self.cmd.send(Cmd::LoadDemo);
                    }
                    if ui.add(ghost("清空所有数据")).clicked() {
                        let _ = self.cmd.send(Cmd::Wipe);
                    }
                    if ui.add(ghost("退出")).clicked() {
                        self.quit(ctx);
                    }
                });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("提示：Rote 只识别快捷键流程。纯打字输入不会被记录，也不会被自动化。")
                        .size(11.0)
                        .color(DIM),
                );
            });
    }
}

impl eframe::App for RoteApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let v = match self.view.lock() {
            Ok(guard) => guard.clone(),
            Err(_) => View::default(),
        };

        // 托盘 / 热键送来的界面消息
        while let Ok(msg) = self.ui_rx.try_recv() {
            match msg {
                UiMsg::Show => self.show_window(ctx),
                UiMsg::Toggle => {
                    if self.minimized {
                        self.show_window(ctx);
                    } else {
                        self.minimized = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                    }
                }
            }
        }

        if self.start_hidden {
            self.start_hidden = false;
            self.minimized = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        // 关窗口 = 收进托盘，而不是退出
        if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.minimized = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
        }

        // 实跑：结果回来就把窗口显示出来；万一引擎没动静，15 秒后也强制露头
        if let Some((seq, at)) = self.show_after {
            if v.outcome_seq > seq || at.elapsed() > Duration::from_secs(15) {
                self.show_after = None;
                self.show_window(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(150));
            }
        }

        // 拖完滑块 1.5 秒后重新信任后台的设置，避免两边打架
        if let Some(t) = self.dirty_at {
            if t.elapsed() > Duration::from_millis(1500) {
                self.dirty_at = None;
                self.synced = false;
            }
        }

        egui::TopBottomPanel::top("top")
            .frame(Frame::none().fill(BG).inner_margin(Margin::symmetric(16.0, 10.0)))
            .show(ctx, |ui| self.top_bar(ui, &v));

        egui::TopBottomPanel::bottom("bottom")
            .frame(Frame::none().fill(BG).inner_margin(Margin::symmetric(16.0, 8.0)))
            .show(ctx, |ui| self.bottom_bar(ui, &v));

        match self.tab {
            Tab::Discover => {
                egui::SidePanel::left("list")
                    .resizable(false)
                    .exact_width(320.0)
                    .frame(Frame::none().fill(BG).inner_margin(Margin::symmetric(14.0, 8.0)))
                    .show(ctx, |ui| self.list_panel(ui, &v));
                egui::CentralPanel::default()
                    .frame(Frame::none().fill(BG).inner_margin(Margin::symmetric(6.0, 8.0)))
                    .show(ctx, |ui| self.detail_panel(ui, &v, ctx));
            }
            Tab::Ledger => {
                egui::CentralPanel::default()
                    .frame(
                        Frame::none()
                            .fill(BG)
                            .inner_margin(Margin::symmetric(22.0, 16.0)),
                    )
                    .show(ctx, |ui| self.ledger_panel(ui, &v));
            }
            Tab::Settings => {
                egui::CentralPanel::default()
                    .frame(
                        Frame::none()
                            .fill(BG)
                            .inner_margin(Margin::symmetric(22.0, 16.0)),
                    )
                    .show(ctx, |ui| self.settings_panel(ui, &v, ctx));
            }
        }

        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

// ---------------------------------------------------------------- 小组件

fn primary(text: &str) -> egui::Button<'static> {
    egui::Button::new(
        RichText::new(text.to_string())
            .size(13.0)
            .strong()
            .color(Color32::BLACK),
    )
    .fill(ACCENT)
    .rounding(Rounding::same(8.0))
    .min_size(Vec2::new(0.0, 30.0))
}

fn ghost(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).size(13.0).color(TEXT))
        .fill(CARD_SEL)
        .rounding(Rounding::same(8.0))
        .min_size(Vec2::new(0.0, 30.0))
}

fn stat_box(ui: &mut egui::Ui, label: &str, value: String) {
    Frame::none()
        .fill(CARD)
        .rounding(Rounding::same(10.0))
        .inner_margin(Margin::symmetric(16.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(150.0);
            ui.label(RichText::new(label).size(11.0).color(DIM));
            ui.label(RichText::new(value).size(20.0).strong().color(ACCENT));
        });
}

fn step_row(ui: &mut egui::Ui, idx: usize, step: &RStep) {
    let (tag, color) = match &step.action {
        RAction::Focus { target, .. } => (
            if matches!(target, WindowTarget::Any) {
                "焦点*"
            } else {
                "焦点"
            },
            BLUE,
        ),
        RAction::Chord { .. } => ("按键", ACCENT),
        RAction::Paste { .. } => ("粘贴", ACCENT),
        RAction::ExpectClip { .. } => ("校验", WARN),
        RAction::Wait { .. } => ("等待", DIM),
    };
    ui.horizontal(|ui| {
        ui.add_sized(
            [22.0, 18.0],
            egui::Label::new(RichText::new(format!("{idx:02}")).size(11.0).color(DIM)),
        );
        ui.add_sized(
            [40.0, 18.0],
            egui::Label::new(RichText::new(tag).size(10.5).color(color)),
        );
        ui.label(RichText::new(&step.narration).size(12.5).color(TEXT));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if step.evidence.occurrences > 0 {
                ui.label(
                    RichText::new(format!(
                        "{} 次 · 停留 {}ms",
                        step.evidence.occurrences, step.evidence.median_dwell_ms
                    ))
                    .size(10.5)
                    .color(DIM),
                );
            }
        });
    });
    ui.add_space(2.0);
}

fn split_list(text: &str) -> Vec<String> {
    text.split([',', '，', ';', ' ', '\n'])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}
