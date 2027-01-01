//! 托盘图标：`Shell_NotifyIconW` 的最小实现，不引第三方库。
//!
//! 关窗口 = 收进托盘；托盘菜单里能打开、暂停采集、退出。
//! 菜单点"打开"时除了通知 UI，还会直接 FindWindow + ShowWindow 兜底：
//! 万一 UI 线程那一帧没跑起来，窗口也能被捞回来。

use std::ffi::c_void;
use std::sync::mpsc::Sender;
use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use crate::capture::{self, UiMsg};
use crate::engine::Cmd;
use crate::plat::{self, HWND};

const WM_TRAY: u32 = 0x8001; // WM_APP + 1

const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;

const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;

const WM_LBUTTONUP: u32 = 0x0202;
const WM_LBUTTONDBLCLK: u32 = 0x0203;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_DESTROY: u32 = 0x0002;
const IDI_APPLICATION: usize = 32512;

const MENU_OPEN: i32 = 1;
const MENU_PAUSE: i32 = 2;
const MENU_QUIT: i32 = 3;

static CMD: OnceLock<Sender<Cmd>> = OnceLock::new();
static UI: OnceLock<Sender<UiMsg>> = OnceLock::new();

pub fn start(title: &str, cmd: Sender<Cmd>, ui: Sender<UiMsg>) {
    let _ = CMD.set(cmd);
    let _ = UI.set(ui);
    let title = title.to_string();
    thread::Builder::new()
        .name("rote-tray".into())
        .spawn(move || unsafe { run(&title) })
        .ok();
}

unsafe fn run(title: &str) {
    let instance = plat::GetModuleHandleW(std::ptr::null());
    let class = plat::wide("RoteTrayWnd");

    let mut wc: plat::WNDCLASSEXW = std::mem::zeroed();
    wc.cbSize = std::mem::size_of::<plat::WNDCLASSEXW>() as u32;
    wc.lpfnWndProc = Some(wndproc);
    wc.hInstance = instance;
    wc.lpszClassName = class.as_ptr();
    // 已经注册过也无所谓，继续用同名类
    plat::RegisterClassExW(&wc);

    let window_name = plat::wide("Rote");
    let hwnd = plat::CreateWindowExW(
        0,
        class.as_ptr(),
        window_name.as_ptr(),
        0,
        0,
        0,
        0,
        0,
        0,
        0,
        instance,
        std::ptr::null_mut(),
    );
    if hwnd == 0 {
        return;
    }

    let mut nid: plat::NOTIFYICONDATAW = std::mem::zeroed();
    nid.cbSize = std::mem::size_of::<plat::NOTIFYICONDATAW>() as u32;
    nid.hWnd = hwnd;
    nid.uID = 1;
    nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    nid.uCallbackMessage = WM_TRAY;
    nid.hIcon = plat::LoadIconW(0, IDI_APPLICATION as *const u16);
    for (i, u) in title.encode_utf16().take(127).enumerate() {
        nid.szTip[i] = u;
    }
    plat::Shell_NotifyIconW(NIM_ADD, &nid);

    let mut msg = [0u8; 96];
    while plat::GetMessageW(msg.as_mut_ptr() as *mut c_void, 0, 0, 0) > 0 {
        plat::TranslateMessage(msg.as_ptr() as *const c_void);
        plat::DispatchMessageW(msg.as_ptr() as *const c_void);
    }
    plat::Shell_NotifyIconW(NIM_DELETE, &nid);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_TRAY => {
            match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => open(),
                WM_RBUTTONUP => popup(hwnd),
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            plat::PostQuitMessage(0);
            0
        }
        _ => plat::DefWindowProcW(hwnd, msg, w, l),
    }
}

fn open() {
    if let Some(ui) = UI.get() {
        let _ = ui.send(UiMsg::Show);
    }
    // 兜底：即使 UI 帧没在跑，也把窗口捞回来
    let target = plat::find_window("手熟 Rote");
    if target != 0 {
        plat::show_external_window(target);
    }
}

unsafe fn popup(hwnd: HWND) {
    let menu = plat::CreatePopupMenu();
    if menu == 0 {
        return;
    }
    let paused = capture::is_paused();
    let open_label = plat::wide("打开手熟");
    let pause_label = plat::wide(if paused { "恢复采集" } else { "暂停采集" });
    let quit_label = plat::wide("退出");
    plat::AppendMenuW(menu, MF_STRING, MENU_OPEN as usize, open_label.as_ptr());
    plat::AppendMenuW(menu, MF_STRING, MENU_PAUSE as usize, pause_label.as_ptr());
    plat::AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
    plat::AppendMenuW(menu, MF_STRING, MENU_QUIT as usize, quit_label.as_ptr());

    let mut pt: plat::POINT = std::mem::zeroed();
    plat::GetCursorPos(&mut pt);
    // 这两步是 Win32 的老规矩：不先抢前台，菜单点外面不会消失
    plat::SetForegroundWindow(hwnd);
    let picked = plat::TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pt.x,
        pt.y,
        0,
        hwnd,
        std::ptr::null(),
    );
    plat::PostMessageW(hwnd, 0, 0, 0);
    plat::DestroyMenu(menu);

    match picked {
        MENU_OPEN => open(),
        MENU_PAUSE => {
            if let Some(cmd) = CMD.get() {
                let _ = cmd.send(Cmd::SetPaused(!paused));
            }
        }
        MENU_QUIT => quit(),
        _ => {}
    }
}

/// 退出前把图标删掉，别在托盘里留个幽灵。
/// 发 WM_CLOSE 让消息循环走完 NIM_DELETE，而不是直接杀进程。
pub fn teardown() {
    unsafe {
        let class = plat::wide("RoteTrayWnd");
        let hwnd = plat::FindWindowW(class.as_ptr(), std::ptr::null());
        if hwnd != 0 {
            plat::PostMessageW(hwnd, 0x0010, 0, 0);
        }
    }
    std::thread::sleep(Duration::from_millis(150));
}

fn quit() {
    let (ack_tx, ack_rx) = std::sync::mpsc::channel();
    if let Some(cmd) = CMD.get() {
        let _ = cmd.send(Cmd::Shutdown(ack_tx));
    }
    // 等引擎把缓冲写完再走，最多等 3 秒
    let _ = ack_rx.recv_timeout(Duration::from_secs(3));
    teardown();
    std::process::exit(0);
}
