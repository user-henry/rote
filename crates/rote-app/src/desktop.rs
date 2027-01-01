//! Windows 侧的执行器实现：把内核的抽象落到真实窗口与真实按键上。

use std::collections::HashMap;
use std::time::Duration;

use rote_core::host::{RecipeHost, WinRef};
use rote_core::miner::WindowTarget;
use rote_core::text::{app_display, normalize_title};

use crate::plat;

pub struct WinDesktop {
    pub dry: bool,
    /// 采集阶段记下来的剪贴板内容（hash → 文本），用于"模拟粘贴"。
    pub vault: HashMap<String, String>,
}

impl RecipeHost for WinDesktop {
    fn now_ms(&self) -> u64 {
        rote_core::dates::now_ms()
    }

    fn foreground(&self) -> Option<WinRef> {
        let h = plat::foreground_window();
        if h == 0 {
            return None;
        }
        let app = plat::process_name(h);
        if app.is_empty() {
            return None;
        }
        Some(WinRef {
            app,
            title: plat::window_title(h),
        })
    }

    fn focus(&mut self, app: &str, target: &WindowTarget) -> Result<WinRef, String> {
        let wins = plat::list_windows();
        let hit = wins.iter().find(|w| {
            if !w.app.eq_ignore_ascii_case(app) {
                return false;
            }
            match target {
                WindowTarget::Any => true,
                WindowTarget::Fixed(class) => {
                    class.is_empty() || normalize_title(&w.title) == *class
                }
            }
        });
        let Some(w) = hit else {
            return Err(format!(
                "{} 没有匹配「{}」的窗口",
                app_display(app),
                match target {
                    WindowTarget::Any => "任意".to_string(),
                    WindowTarget::Fixed(c) => c.clone(),
                }
            ));
        };
        let found = WinRef {
            app: w.app.clone(),
            title: w.title.clone(),
        };
        if self.dry {
            return Ok(found);
        }
        if !plat::activate(w.hwnd) {
            return Err("系统拒绝把该窗口切到前台（可能被其他程序的前台锁占着）".to_string());
        }
        std::thread::sleep(Duration::from_millis(70));
        Ok(found)
    }

    fn send_chord(&mut self, seq: &str) -> Result<(), String> {
        if self.dry {
            return Ok(());
        }
        plat::send_chord(seq)
    }

    fn clipboard_seq(&self) -> u64 {
        plat::clipboard_seq()
    }

    fn sleep_ms(&mut self, ms: u64) {
        if !self.dry {
            std::thread::sleep(Duration::from_millis(ms));
        }
    }

    fn is_dry_run(&self) -> bool {
        self.dry
    }

    fn type_text(&mut self, text: &str) -> Result<(), String> {
        if self.dry {
            return Ok(());
        }
        plat::type_text(text)
    }

    fn recorded_text(&self, hash: &str) -> Option<String> {
        self.vault.get(hash).cloned()
    }
}
