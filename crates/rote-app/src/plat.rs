//! Win32 原始绑定 + 最小工具函数。
//!
//! 这里刻意手写 FFI 而不是引入 `windows` crate：需要的外部函数很少，手写能保证
//! 结构体布局和签名完全可控，也避免版本升级带来的意外。

#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::c_void;

use rote_core::event::ClipKind;
use rote_core::stats::{fnv1a, hex16};

pub type HWND = isize;
pub type HOOKPROC = Option<unsafe extern "system" fn(i32, usize, isize) -> isize>;
pub type WINEVENTPROC = Option<unsafe extern "system" fn(isize, u32, isize, i32, i32, u32, u32)>;
pub type EnumWindowsProc = Option<unsafe extern "system" fn(HWND, isize) -> i32>;

pub const EVENT_SYSTEM_FOREGROUND: u32 = 0x0003;
pub const WINEVENT_OUTOFCONTEXT: u32 = 0x0000;
pub const WINEVENT_SKIPOWNPROCESS: u32 = 0x0002;

pub const WH_KEYBOARD_LL: i32 = 13;
pub const WM_KEYDOWN: usize = 0x0100;
pub const WM_SYSKEYDOWN: usize = 0x0104;
pub const WM_KEYUP: usize = 0x0101;
pub const WM_SYSKEYUP: usize = 0x0105;
pub const WM_GETTEXT: u32 = 0x000D;
pub const SMTO_ABORTIFHUNG: u32 = 0x0002;

pub const SW_RESTORE: i32 = 9;
pub const INPUT_KEYBOARD: u32 = 1;
pub const KEYEVENTF_KEYUP: u32 = 0x0002;
pub const LLKHF_INJECTED: u32 = 0x10;

pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

pub const CF_TEXT: u32 = 1;
pub const CF_BITMAP: u32 = 2;
pub const CF_DIB: u32 = 8;
pub const CF_UNICODETEXT: u32 = 13;
pub const CF_HDROP: u32 = 15;

pub const VK_SHIFT: i32 = 0x10;
pub const VK_CONTROL: i32 = 0x11;
pub const VK_MENU: i32 = 0x12;
pub const VK_LWIN: i32 = 0x5B;
pub const VK_RWIN: i32 = 0x5C;

pub const MOD_CTRL: u32 = 1;
pub const MOD_SHIFT: u32 = 2;
pub const MOD_ALT: u32 = 4;
pub const MOD_WIN: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SYSTEMTIME {
    pub wYear: u16,
    pub wMonth: u16,
    pub wDayOfWeek: u16,
    pub wDay: u16,
    pub wHour: u16,
    pub wMinute: u16,
    pub wSecond: u16,
    pub wMilliseconds: u16,
}

impl Default for SYSTEMTIME {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

#[repr(C)]
pub struct KBDLLHOOKSTRUCT {
    pub vkCode: u32,
    pub scanCode: u32,
    pub flags: u32,
    pub time: u32,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct KEYBDINPUT {
    pub wVk: u16,
    pub wScan: u16,
    pub dwFlags: u32,
    pub time: u32,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MOUSEINPUT {
    pub dx: i32,
    pub dy: i32,
    pub mouseData: u32,
    pub dwFlags: u32,
    pub time: u32,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct HARDWAREINPUT {
    pub uMsg: u32,
    pub wParamL: u16,
    pub wParamH: u16,
}

#[repr(C)]
pub union INPUT_UNION {
    pub mi: MOUSEINPUT,
    pub ki: KEYBDINPUT,
    pub hi: HARDWAREINPUT,
}

/// x64 上 size_of::<INPUT>() == 40，布局与 Win32 一致。
#[repr(C)]
pub struct INPUT {
    pub r#type: u32,
    pub u: INPUT_UNION,
}

// 这些结构体要按字节喂给系统，布局错了就是"按了错误的键"。用编译期断言钉死。
const _: () = assert!(std::mem::size_of::<INPUT>() == 40);
const _: () = assert!(std::mem::size_of::<KEYBDINPUT>() == 24);
const _: () = assert!(std::mem::size_of::<KBDLLHOOKSTRUCT>() == 24);
const _: () = assert!(std::mem::size_of::<SYSTEMTIME>() == 16);

#[link(name = "user32")]
extern "system" {
    pub fn GetForegroundWindow() -> HWND;
    pub fn GetWindowTextW(h: HWND, buf: *mut u16, max: i32) -> i32;
    pub fn SetForegroundWindow(h: HWND) -> i32;
    pub fn IsWindowVisible(h: HWND) -> i32;
    pub fn IsIconic(h: HWND) -> i32;
    pub fn ShowWindow(h: HWND, cmd: i32) -> i32;
    pub fn GetWindowThreadProcessId(h: HWND, pid: *mut u32) -> u32;
    pub fn SetWinEventHook(
        min: u32,
        max: u32,
        hmod: isize,
        cb: WINEVENTPROC,
        pid: u32,
        tid: u32,
        flags: u32,
    ) -> isize;
    pub fn UnhookWinEvent(h: isize) -> i32;
    pub fn GetMessageW(msg: *mut c_void, hwnd: HWND, min: u32, max: u32) -> i32;
    pub fn TranslateMessage(msg: *const c_void) -> i32;
    pub fn DispatchMessageW(msg: *const c_void) -> isize;
    pub fn SetWindowsHookExW(id: i32, cb: HOOKPROC, hmod: isize, tid: u32) -> isize;
    pub fn CallNextHookEx(h: isize, code: i32, w: usize, l: isize) -> isize;
    pub fn UnhookWindowsHookEx(h: isize) -> i32;
    pub fn AttachThreadInput(a: u32, b: u32, attach: i32) -> i32;
    pub fn BringWindowToTop(h: HWND) -> i32;
    pub fn EnumWindows(cb: EnumWindowsProc, l: isize) -> i32;
    pub fn GetAsyncKeyState(vk: i32) -> i16;
    pub fn GetClipboardSequenceNumber() -> u32;
    pub fn OpenClipboard(h: HWND) -> i32;
    pub fn CloseClipboard() -> i32;
    pub fn IsClipboardFormatAvailable(f: u32) -> i32;
    pub fn GetClipboardData(f: u32) -> isize;
    pub fn SendInput(n: u32, inputs: *const INPUT, size: i32) -> u32;
    pub fn SendMessageTimeoutW(
        h: HWND,
        msg: u32,
        w: usize,
        l: isize,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> isize;
}

pub type WNDPROC = Option<unsafe extern "system" fn(HWND, u32, usize, isize) -> isize>;

/// x64 上 976 字节，布局与 Windows 头文件一致（结构体对齐错位会导致托盘图标不出现）。
#[repr(C)]
pub struct NOTIFYICONDATAW {
    pub cbSize: u32,
    pub hWnd: HWND,
    pub uID: u32,
    pub uFlags: u32,
    pub uCallbackMessage: u32,
    pub hIcon: isize,
    pub szTip: [u16; 128],
    pub dwState: u32,
    pub dwStateMask: u32,
    pub szInfo: [u16; 256],
    pub uTimeoutOrVersion: u32,
    pub szInfoTitle: [u16; 64],
    pub dwInfoFlags: u32,
    pub guidItem: [u8; 16],
    pub hBalloonIcon: isize,
}

#[repr(C)]
pub struct WNDCLASSEXW {
    pub cbSize: u32,
    pub style: u32,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: isize,
    pub hIcon: isize,
    pub hCursor: isize,
    pub hbrBackground: isize,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
    pub hIconSm: isize,
}

const _: () = assert!(std::mem::size_of::<NOTIFYICONDATAW>() == 976);
const _: () = assert!(std::mem::size_of::<WNDCLASSEXW>() == 80);

#[link(name = "user32")]
extern "system" {
    pub fn FindWindowW(class: *const u16, title: *const u16) -> HWND;
    pub fn RegisterClassExW(wc: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
        ex_style: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: isize,
        instance: isize,
        param: *mut c_void,
    ) -> HWND;
    pub fn DefWindowProcW(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize;
    pub fn DestroyWindow(hwnd: HWND) -> i32;
    pub fn PostQuitMessage(code: i32);
    pub fn LoadIconW(instance: isize, name: *const u16) -> isize;
    pub fn CreatePopupMenu() -> isize;
    pub fn AppendMenuW(menu: isize, flags: u32, id: usize, item: *const u16) -> i32;
    pub fn TrackPopupMenu(
        menu: isize,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: HWND,
        rect: *const c_void,
    ) -> i32;
    pub fn DestroyMenu(menu: isize) -> i32;
    pub fn GetCursorPos(p: *mut POINT) -> i32;
    pub fn PostMessageW(hwnd: HWND, msg: u32, w: usize, l: isize) -> i32;
}

#[link(name = "shell32")]
extern "system" {
    pub fn Shell_NotifyIconW(msg: u32, data: *const NOTIFYICONDATAW) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    pub fn RegOpenKeyExW(
        key: isize,
        sub: *const u16,
        options: u32,
        sam: u32,
        out: *mut isize,
    ) -> i32;
    pub fn RegSetValueExW(
        key: isize,
        name: *const u16,
        reserved: u32,
        ty: u32,
        data: *const u8,
        len: u32,
    ) -> i32;
    pub fn RegQueryValueExW(
        key: isize,
        name: *const u16,
        reserved: *mut u32,
        ty: *mut u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
    pub fn RegDeleteValueW(key: isize, name: *const u16) -> i32;
    pub fn RegCloseKey(key: isize) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleFileNameW(module: isize, buf: *mut u16, len: u32) -> u32;
    pub fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
    pub fn QueryFullProcessImageNameW(h: isize, flags: u32, buf: *mut u16, size: *mut u32) -> i32;
    pub fn CloseHandle(h: isize) -> i32;
    pub fn GetCurrentThreadId() -> u32;
    pub fn GetLocalTime(st: *mut SYSTEMTIME);
    pub fn GlobalLock(h: isize) -> *mut c_void;
    pub fn GlobalUnlock(h: isize) -> i32;
    pub fn GetModuleHandleW(name: *const u16) -> isize;
}

// ------------------------------------------------------------------ 工具

#[derive(Clone, Debug)]
pub struct WinInfo {
    pub hwnd: HWND,
    pub app: String,
    pub title: String,
}

/// 读窗口标题。用 SendMessageTimeout 而不是 GetWindowTextW：
/// 后者会同步等目标窗口处理消息，遇到卡死的程序会把我们的钩子线程一起拖住。
pub fn window_title(h: HWND) -> String {
    let mut buf = [0u16; 512];
    let mut out = 0usize;
    let ok = unsafe {
        SendMessageTimeoutW(
            h,
            WM_GETTEXT,
            buf.len(),
            buf.as_mut_ptr() as isize,
            SMTO_ABORTIFHUNG,
            60,
            &mut out,
        )
    };
    if ok == 0 {
        return String::new();
    }
    let n = out.min(buf.len());
    String::from_utf16_lossy(&buf[..n]).trim().to_string()
}

/// 进程名（小写，含 .exe）。
pub fn process_name(h: HWND) -> String {
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if pid == 0 {
            return String::new();
        }
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle == 0 {
            return String::new();
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut size);
        CloseHandle(handle);
        if ok == 0 || size == 0 {
            return String::new();
        }
        let path = String::from_utf16_lossy(&buf[..size as usize]);
        path.rsplit('\\').next().unwrap_or("").to_lowercase()
    }
}

pub fn foreground_window() -> HWND {
    unsafe { GetForegroundWindow() }
}

/// 枚举可见的顶层窗口。
pub fn list_windows() -> Vec<WinInfo> {
    let mut out: Vec<WinInfo> = Vec::new();
    unsafe {
        EnumWindows(Some(enum_cb), &mut out as *mut Vec<WinInfo> as isize);
    }
    out
}

unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: isize) -> i32 {
    let out = &mut *(lparam as *mut Vec<WinInfo>);
    if IsWindowVisible(hwnd) == 0 {
        return 1;
    }
    let title = window_title(hwnd);
    if title.is_empty() {
        return 1;
    }
    let app = process_name(hwnd);
    if app.is_empty() {
        return 1;
    }
    out.push(WinInfo { hwnd, app, title });
    1
}

/// 把窗口拉到前台。SetForegroundWindow 在 Windows 上有"前台锁"，
/// 直接调用经常被系统忽略，所以还要走 AttachThreadInput 的兜底路径。
pub fn activate(hwnd: HWND) -> bool {
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        if SetForegroundWindow(hwnd) != 0 {
            return true;
        }
        let fg = GetForegroundWindow();
        let fg_tid = GetWindowThreadProcessId(fg, std::ptr::null_mut());
        let target_tid = GetWindowThreadProcessId(hwnd, std::ptr::null_mut());
        let me = GetCurrentThreadId();
        if fg_tid != 0 {
            AttachThreadInput(me, fg_tid, 1);
        }
        if target_tid != 0 {
            AttachThreadInput(me, target_tid, 1);
        }
        BringWindowToTop(hwnd);
        let ok = SetForegroundWindow(hwnd) != 0;
        if target_tid != 0 {
            AttachThreadInput(me, target_tid, 0);
        }
        if fg_tid != 0 {
            AttachThreadInput(me, fg_tid, 0);
        }
        ok
    }
}

pub fn clipboard_seq() -> u64 {
    unsafe { GetClipboardSequenceNumber() as u64 }
}

/// 取出"类型 + 长度 + 哈希"，另外把文本本身也带出来（是否保存由上层决定）。
pub fn clipboard_probe() -> Option<(ClipKind, String, u32, Option<String>)> {
    /// 超过这个长度的内容不值得为"模拟粘贴"存一份——那种场景直接走实时剪贴板更合适。
    const MAX_TEXT_CHARS: usize = 4096;

    unsafe {
        for _ in 0..3 {
            if OpenClipboard(0) == 0 {
                std::thread::sleep(std::time::Duration::from_millis(12));
                continue;
            }
            let mut out = None;
            if IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 {
                let h = GetClipboardData(CF_UNICODETEXT);
                if h != 0 {
                    let p = GlobalLock(h);
                    if !p.is_null() {
                        let ptr = p as *const u16;
                        let mut len = 0usize;
                        while len < 65_536 && *ptr.add(len) != 0 {
                            len += 1;
                        }
                        let slice = std::slice::from_raw_parts(ptr, len);
                        let text = String::from_utf16_lossy(slice);
                        GlobalUnlock(h);
                        let trimmed = text.trim();
                        let chars = trimmed.chars().count();
                        let body = if chars > 0 && chars <= MAX_TEXT_CHARS {
                            Some(trimmed.to_string())
                        } else {
                            None
                        };
                        out = Some((
                            classify(trimmed),
                            hex16(fnv1a(trimmed.as_bytes())),
                            chars as u32,
                            body,
                        ));
                    }
                }
            } else if IsClipboardFormatAvailable(CF_HDROP) != 0 {
                out = Some((ClipKind::Files, "files".to_string(), 0, None));
            } else if IsClipboardFormatAvailable(CF_DIB) != 0
                || IsClipboardFormatAvailable(CF_BITMAP) != 0
            {
                out = Some((ClipKind::Image, "image".to_string(), 0, None));
            }
            CloseClipboard();
            return out;
        }
        None
    }
}

fn classify(text: &str) -> ClipKind {
    if text.is_empty() {
        return ClipKind::Other;
    }
    let lower = text.to_lowercase();
    if lower.starts_with("http://")
        || lower.starts_with("https://")
        || lower.starts_with("www.")
        || lower.starts_with("file://")
    {
        return ClipKind::Url;
    }
    if text.chars().count() <= 24
        && text
            .chars()
            .all(|c| c.is_ascii_digit() || ".,-+%$¥/#".contains(c))
        && text.chars().any(|c| c.is_ascii_digit())
    {
        return ClipKind::Number;
    }
    ClipKind::Text
}

// ------------------------------------------------------------------ 和弦

/// 当前按住的修饰键（用 GetAsyncKeyState 而不是自己维护状态，更不容易错位）。
pub fn current_mods() -> u32 {
    unsafe {
        let mut m = 0;
        if GetAsyncKeyState(VK_CONTROL) < 0 {
            m |= MOD_CTRL;
        }
        if GetAsyncKeyState(VK_SHIFT) < 0 {
            m |= MOD_SHIFT;
        }
        if GetAsyncKeyState(VK_MENU) < 0 {
            m |= MOD_ALT;
        }
        if GetAsyncKeyState(VK_LWIN) < 0 || GetAsyncKeyState(VK_RWIN) < 0 {
            m |= MOD_WIN;
        }
        m
    }
}

pub fn is_modifier(vk: u32) -> bool {
    matches!(
        vk,
        0x10 | 0x11 | 0x12 | 0x5B | 0x5C | 0xA0 | 0xA1 | 0xA2 | 0xA3 | 0xA4 | 0xA5
    )
}

pub fn is_function_key(vk: u32) -> bool {
    (0x70..=0x87).contains(&vk)
}

fn mods_prefix(mods: u32) -> String {
    let mut parts: Vec<&str> = Vec::new();
    if mods & MOD_CTRL != 0 {
        parts.push("ctrl");
    }
    if mods & MOD_ALT != 0 {
        parts.push("alt");
    }
    if mods & MOD_SHIFT != 0 {
        parts.push("shift");
    }
    if mods & MOD_WIN != 0 {
        parts.push("win");
    }
    parts.join("+")
}

/// VK → 名字。名字只在 Rote 内部使用，重点是"采集"和"回放"用同一套映射。
pub fn vk_name(vk: u32) -> Option<&'static str> {
    let name = match vk {
        0x08 => "backspace",
        0x09 => "tab",
        0x0D => "enter",
        0x1B => "esc",
        0x20 => "space",
        0x21 => "pgup",
        0x22 => "pgdn",
        0x23 => "end",
        0x24 => "home",
        0x25 => "left",
        0x26 => "up",
        0x27 => "right",
        0x28 => "down",
        0x2D => "insert",
        0x2E => "delete",
        0x6A => "num*",
        0x6B => "num+",
        0x6D => "num-",
        0x6E => "num.",
        0x6F => "num/",
        // OEM 标点
        0xBA => ";",
        0xBB => "=",
        0xBC => ",",
        0xBD => "-",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        0x30..=0x39 => match vk {
            0x30 => "0",
            0x31 => "1",
            0x32 => "2",
            0x33 => "3",
            0x34 => "4",
            0x35 => "5",
            0x36 => "6",
            0x37 => "7",
            0x38 => "8",
            _ => "9",
        },
        0x41..=0x5A => match vk {
            0x41 => "a",
            0x42 => "b",
            0x43 => "c",
            0x44 => "d",
            0x45 => "e",
            0x46 => "f",
            0x47 => "g",
            0x48 => "h",
            0x49 => "i",
            0x4A => "j",
            0x4B => "k",
            0x4C => "l",
            0x4D => "m",
            0x4E => "n",
            0x4F => "o",
            0x50 => "p",
            0x51 => "q",
            0x52 => "r",
            0x53 => "s",
            0x54 => "t",
            0x55 => "u",
            0x56 => "v",
            0x57 => "w",
            0x58 => "x",
            0x59 => "y",
            0x5A => "z",
            _ => return None,
        },
        0x60 => "num0",
        0x61 => "num1",
        0x62 => "num2",
        0x63 => "num3",
        0x64 => "num4",
        0x65 => "num5",
        0x66 => "num6",
        0x67 => "num7",
        0x68 => "num8",
        0x69 => "num9",
        0x70 => "f1",
        0x71 => "f2",
        0x72 => "f3",
        0x73 => "f4",
        0x74 => "f5",
        0x75 => "f6",
        0x76 => "f7",
        0x77 => "f8",
        0x78 => "f9",
        0x79 => "f10",
        0x7A => "f11",
        0x7B => "f12",
        _ => return None,
    };
    Some(name)
}

pub fn vk_from_name(name: &str) -> Option<u32> {
    let n = name.trim().to_lowercase();
    let single = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if n.chars().count() == 1 {
        let c = n.chars().next()?;
        if single(c) {
            return Some(c.to_ascii_uppercase() as u32);
        }
    }
    let vk = match n.as_str() {
        "backspace" => 0x08,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "esc" | "escape" => 0x1B,
        "space" => 0x20,
        "pgup" => 0x21,
        "pgdn" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "insert" => 0x2D,
        "delete" | "del" => 0x2E,
        ";" => 0xBA,
        "=" => 0xBB,
        "," => 0xBC,
        "-" => 0xBD,
        "." => 0xBE,
        "/" => 0xBF,
        "`" => 0xC0,
        "[" => 0xDB,
        "\\" => 0xDC,
        "]" => 0xDD,
        "'" => 0xDE,
        "num0" => 0x60,
        "num1" => 0x61,
        "num2" => 0x62,
        "num3" => 0x63,
        "num4" => 0x64,
        "num5" => 0x65,
        "num6" => 0x66,
        "num7" => 0x67,
        "num8" => 0x68,
        "num9" => 0x69,
        "num*" => 0x6A,
        "num+" => 0x6B,
        "num-" => 0x6D,
        "num." => 0x6E,
        "num/" => 0x6F,
        "f1" => 0x70,
        "f2" => 0x71,
        "f3" => 0x72,
        "f4" => 0x73,
        "f5" => 0x74,
        "f6" => 0x75,
        "f7" => 0x76,
        "f8" => 0x77,
        "f9" => 0x78,
        "f10" => 0x79,
        "f11" => 0x7A,
        "f12" => 0x7B,
        _ => return None,
    };
    Some(vk)
}

/// 组装和弦字符串，例如 `ctrl+shift+s`。
pub fn chord_of(vk: u32, mods: u32) -> Option<String> {
    let key = vk_name(vk)?;
    let prefix = mods_prefix(mods);
    if prefix.is_empty() {
        Some(key.to_string())
    } else {
        Some(format!("{prefix}+{key}"))
    }
}

fn key_input(vk: u32, up: bool) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        u: INPUT_UNION {
            ki: KEYBDINPUT {
                wVk: vk as u16,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// 发送一个和弦。
pub fn send_chord(seq: &str) -> Result<(), String> {
    let mut mods: Vec<u32> = Vec::new();
    let mut key: Option<u32> = None;
    for part in seq.split('+').map(|s| s.trim()).filter(|s| !s.is_empty()) {
        match part {
            "ctrl" => mods.push(VK_CONTROL as u32),
            "shift" => mods.push(VK_SHIFT as u32),
            "alt" => mods.push(VK_MENU as u32),
            "win" => mods.push(VK_LWIN as u32),
            other => {
                key = vk_from_name(other);
                if key.is_none() {
                    return Err(format!("无法识别的按键：{other}"));
                }
            }
        }
    }
    let vk = key.ok_or_else(|| format!("和弦里没有主键：{seq}"))?;

    let mut inputs: Vec<INPUT> = Vec::with_capacity(mods.len() * 2 + 2);
    for m in &mods {
        inputs.push(key_input(*m, false));
    }
    inputs.push(key_input(vk, false));
    inputs.push(key_input(vk, true));
    for m in mods.iter().rev() {
        inputs.push(key_input(*m, true));
    }

    let sent = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent == 0 {
        return Err("SendInput 被系统拒绝".to_string());
    }
    Ok(())
}

// ------------------------------------------------------------------ 文本注入

pub const KEYEVENTF_UNICODE: u32 = 0x0004;
pub const SW_SHOW: i32 = 5;

/// 直接"打字"而不是走剪贴板。
///
/// 用 KEYEVENTF_UNICODE 逐字符注入 UTF-16，能绕过"禁止粘贴"的表单，
/// 也不会动用户当前的剪贴板。长文本分批发，避免一次塞爆输入队列。
pub fn type_text(text: &str) -> Result<(), String> {
    if text.is_empty() {
        return Err("没有可注入的内容".to_string());
    }
    let units: Vec<u16> = text.encode_utf16().collect();
    for chunk in units.chunks(32) {
        let mut inputs: Vec<INPUT> = Vec::with_capacity(chunk.len() * 2);
        for u in chunk {
            for flags in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    u: INPUT_UNION {
                        ki: KEYBDINPUT {
                            wVk: 0,
                            wScan: *u,
                            dwFlags: flags,
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
        }
        let sent = unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                std::mem::size_of::<INPUT>() as i32,
            )
        };
        if sent == 0 {
            return Err("文本注入被系统拒绝".to_string());
        }
        std::thread::sleep(std::time::Duration::from_millis(6));
    }
    Ok(())
}

// ------------------------------------------------------------------ 窗口定位

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn exe_path() -> String {
    let mut buf = [0u16; 1024];
    let n = unsafe { GetModuleFileNameW(0, buf.as_mut_ptr(), buf.len() as u32) };
    String::from_utf16_lossy(&buf[..n as usize])
}

/// 托盘菜单点"打开"时用：即使 UI 线程正在休息，也能把窗口捞回来。
pub fn find_window(title: &str) -> HWND {
    let t = wide(title);
    unsafe { FindWindowW(std::ptr::null(), t.as_ptr()) }
}

pub fn show_external_window(hwnd: HWND) {
    unsafe {
        ShowWindow(hwnd, SW_SHOW);
        SetForegroundWindow(hwnd);
    }
}

// ------------------------------------------------------------------ 开机自启

const HKEY_CURRENT_USER: isize = -2_147_483_647; // 0x80000001 符号扩展到 ULONG_PTR
const KEY_QUERY_VALUE: u32 = 0x0001;
const KEY_SET_VALUE: u32 = 0x0002;
const REG_SZ: u32 = 1;
const ERROR_FILE_NOT_FOUND: i32 = 2;

fn run_key() -> Vec<u16> {
    wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run")
}

/// 写/删 HKCU\...\Run。开机自启是用户的选择，随时可以关掉。
pub fn set_autostart(enable: bool) -> Result<(), String> {
    let sub = run_key();
    let name = wide("Rote");
    unsafe {
        let mut key: isize = 0;
        let rc = RegOpenKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            KEY_SET_VALUE | KEY_QUERY_VALUE,
            &mut key,
        );
        if rc != 0 {
            return Err(format!("打不开注册表 Run 键（{rc}）"));
        }
        let result = if enable {
            let cmd = wide(&format!("\"{}\" --minimized", exe_path()));
            let bytes = (cmd.len() * std::mem::size_of::<u16>()) as u32;
            let rc = RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                cmd.as_ptr() as *const u8,
                bytes,
            );
            if rc == 0 {
                Ok(())
            } else {
                Err(format!("写入开机自启失败（{rc}）"))
            }
        } else {
            let rc = RegDeleteValueW(key, name.as_ptr());
            if rc == 0 || rc == ERROR_FILE_NOT_FOUND {
                Ok(())
            } else {
                Err(format!("取消开机自启失败（{rc}）"))
            }
        };
        RegCloseKey(key);
        result
    }
}

pub fn autostart_enabled() -> bool {
    let sub = run_key();
    let name = wide("Rote");
    unsafe {
        let mut key: isize = 0;
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_QUERY_VALUE, &mut key) != 0 {
            return false;
        }
        let mut ty = 0u32;
        let mut len: u32 = 0;
        let rc = RegQueryValueExW(
            key,
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut ty,
            std::ptr::null_mut(),
            &mut len,
        );
        RegCloseKey(key);
        rc == 0 && len > 2
    }
}

pub fn local_date() -> String {
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    format!("{:04}-{:02}-{:02}", st.wYear, st.wMonth, st.wDay)
}
