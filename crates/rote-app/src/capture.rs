//! 采集层：三个极小的线程，把"形状"送给引擎，把"界面动作"送给 UI。
//!
//! 隐私边界写死在这里：
//! 1. 键盘只记录**和弦**（按住修饰键或 F 键），纯打字永远不进内存；
//! 2. 剪贴板只记类型/长度/哈希；内容只有在用户允许时才另存一份，供回放"模拟粘贴"；
//! 3. 黑名单应用（密码管理器等）的窗口和剪贴板一律不记。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use rote_core::dates::now_ms;
use rote_core::event::RawEvent;
use rote_core::text::normalize_title;

use crate::engine::{Cmd, Data};
use crate::plat;

/// 只给界面看的小消息；它们和"数据"分开走，引擎不必知道窗口长什么样。
pub enum UiMsg {
    Show,
    Toggle,
}

static DATA: OnceLock<Sender<Data>> = OnceLock::new();
static CMD: OnceLock<Sender<Cmd>> = OnceLock::new();
static UI: OnceLock<Sender<UiMsg>> = OnceLock::new();
static PAUSED: AtomicBool = AtomicBool::new(false);
static RECORD_TEXT: AtomicBool = AtomicBool::new(true);
static BLOCK: OnceLock<Mutex<Vec<String>>> = OnceLock::new();

pub fn is_paused() -> bool {
    PAUSED.load(Ordering::Relaxed)
}

pub fn set_paused(v: bool) {
    PAUSED.store(v, Ordering::Relaxed);
}

pub fn set_record_text(v: bool) {
    RECORD_TEXT.store(v, Ordering::Relaxed);
}

pub fn set_blocklist(list: Vec<String>) {
    let m = BLOCK.get_or_init(|| Mutex::new(Vec::new()));
    *m.lock().unwrap() = list.into_iter().map(|s| s.to_lowercase()).collect();
}

fn is_blocked(app: &str) -> bool {
    let Some(m) = BLOCK.get() else {
        return false;
    };
    let app = app.to_lowercase();
    m.lock()
        .map(|v| v.iter().any(|b| *b == app))
        .unwrap_or(false)
}

fn send_data(d: Data) {
    if let Some(tx) = DATA.get() {
        let _ = tx.send(d);
    }
}

fn send_ui(m: UiMsg) {
    if let Some(tx) = UI.get() {
        let _ = tx.send(m);
    }
}

fn send_cmd(c: Cmd) {
    if let Some(tx) = CMD.get() {
        let _ = tx.send(c);
    }
}

pub fn start(data: Sender<Data>, cmd: Sender<Cmd>, ui: Sender<UiMsg>) {
    let _ = DATA.set(data);
    let _ = CMD.set(cmd);
    let _ = UI.set(ui);
    BLOCK.get_or_init(|| Mutex::new(Vec::new()));
    spawn_foreground();
    spawn_keyboard();
    spawn_clipboard();
}

// ------------------------------------------------------------------ 前台

fn emit_focus(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    let app = plat::process_name(hwnd);
    if app.is_empty() || is_blocked(&app) {
        return;
    }
    let title = plat::window_title(hwnd);
    let class = normalize_title(&title);
    send_data(Data::Ev(RawEvent::focus(now_ms(), app, class)));
}

fn spawn_foreground() {
    thread::Builder::new()
        .name("rote-fg".into())
        .spawn(|| unsafe {
            let hook = plat::SetWinEventHook(
                plat::EVENT_SYSTEM_FOREGROUND,
                plat::EVENT_SYSTEM_FOREGROUND,
                0,
                Some(win_event_proc),
                0,
                0,
                plat::WINEVENT_OUTOFCONTEXT | plat::WINEVENT_SKIPOWNPROCESS,
            );
            if hook == 0 {
                return;
            }
            emit_focus(plat::foreground_window());

            let mut msg = [0u8; 96];
            while plat::GetMessageW(msg.as_mut_ptr() as *mut c_void, 0, 0, 0) > 0 {
                plat::TranslateMessage(msg.as_ptr() as *const c_void);
                plat::DispatchMessageW(msg.as_ptr() as *const c_void);
            }
            plat::UnhookWinEvent(hook);
        })
        .ok();
}

unsafe extern "system" fn win_event_proc(
    _hook: isize,
    event: u32,
    hwnd: isize,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    if event != plat::EVENT_SYSTEM_FOREGROUND || PAUSED.load(Ordering::Relaxed) {
        return;
    }
    emit_focus(hwnd);
}

// ------------------------------------------------------------------ 键盘

fn spawn_keyboard() {
    thread::Builder::new()
        .name("rote-kb".into())
        .spawn(|| unsafe {
            let hook = plat::SetWindowsHookExW(
                plat::WH_KEYBOARD_LL,
                Some(kb_proc),
                plat::GetModuleHandleW(std::ptr::null()),
                0,
            );
            if hook == 0 {
                return;
            }
            let mut msg = [0u8; 96];
            while plat::GetMessageW(msg.as_mut_ptr() as *mut c_void, 0, 0, 0) > 0 {
                plat::TranslateMessage(msg.as_ptr() as *const c_void);
                plat::DispatchMessageW(msg.as_ptr() as *const c_void);
            }
            plat::UnhookWindowsHookEx(hook);
        })
        .ok();
}

/// 自用热键：ctrl+alt+r 显隐，ctrl+alt+1..9 直接跑第 n 条配方。
fn run_hotkey(seq: &str) -> Option<u8> {
    let rest = seq.strip_prefix("ctrl+alt+")?;
    let mut chars = rest.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if ('1'..='9').contains(&c) {
        Some(c as u8 - b'0')
    } else {
        None
    }
}

/// 我们自己窗口里按的键不该进数据（比如在设置里编辑白名单）。
fn foreground_is_self() -> bool {
    let app = plat::process_name(plat::foreground_window());
    app == "rote.exe" || app == "rote-app.exe"
}

unsafe extern "system" fn kb_proc(code: i32, w: usize, l: isize) -> isize {
    if code >= 0 && (w == plat::WM_KEYDOWN || w == plat::WM_SYSKEYDOWN) {
        let kb = &*(l as *const plat::KBDLLHOOKSTRUCT);
        // 自己的 SendInput 回放不能被再次采集，否则会自己喂自己
        let injected = kb.flags & plat::LLKHF_INJECTED != 0;
        if !injected && !plat::is_modifier(kb.vkCode) {
            let mods = plat::current_mods();
            if mods != 0 || plat::is_function_key(kb.vkCode) {
                if let Some(seq) = plat::chord_of(kb.vkCode, mods) {
                    if seq == "ctrl+alt+r" {
                        send_ui(UiMsg::Toggle);
                    } else if let Some(n) = run_hotkey(&seq) {
                        send_cmd(Cmd::RunSlot(n));
                    } else if !PAUSED.load(Ordering::Relaxed) && !foreground_is_self() {
                        send_data(Data::Ev(RawEvent::chord(now_ms(), seq)));
                    }
                }
            }
        }
    }
    plat::CallNextHookEx(0, code, w, l)
}

// ------------------------------------------------------------------ 剪贴板

/// 用 GetClipboardSequenceNumber 轮询：不装窗口、不挂钩子，代价极低。
fn spawn_clipboard() {
    thread::Builder::new()
        .name("rote-clip".into())
        .spawn(|| {
            let mut last = plat::clipboard_seq();
            loop {
                thread::sleep(Duration::from_millis(280));
                let seq = plat::clipboard_seq();
                if seq == last {
                    continue;
                }
                last = seq;
                if PAUSED.load(Ordering::Relaxed) {
                    continue;
                }
                let app = plat::process_name(plat::foreground_window());
                if app.is_empty() || is_blocked(&app) {
                    continue;
                }
                if let Some((kind, hash, len, text)) = plat::clipboard_probe() {
                    // 内容只在用户允许时另存，供回放"模拟粘贴"
                    if RECORD_TEXT.load(Ordering::Relaxed) {
                        if let Some(t) = text {
                            send_data(Data::ClipText {
                                hash: hash.clone(),
                                text: t,
                            });
                        }
                    }
                    send_data(Data::Ev(RawEvent::clip(now_ms(), kind, hash, len)));
                }
            }
        })
        .ok();
}
