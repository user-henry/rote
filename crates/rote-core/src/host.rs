//! 执行器唯一接触外部世界的地方。
//!
//! 把平台能力抽成 trait 有两个好处：执行逻辑可以在任意系统上被测试；
//! Windows 那一侧只需要实现这几个方法，不许偷偷做别的事。

use crate::miner::WindowTarget;
use crate::recipe::PasteMode;

#[derive(Clone, Debug, PartialEq)]
pub struct WinRef {
    pub app: String,
    pub title: String,
}

pub trait RecipeHost {
    fn now_ms(&self) -> u64;
    /// 当前前台窗口。
    fn foreground(&self) -> Option<WinRef>;
    /// 按应用 + 标题选择器聚焦窗口，返回实际聚焦到的窗口。
    fn focus(&mut self, app: &str, target: &WindowTarget) -> Result<WinRef, String>;
    /// 发送快捷键和弦（`ctrl+shift+s`）。
    fn send_chord(&mut self, seq: &str) -> Result<(), String>;
    /// 剪贴板序号：变了就说明剪贴板内容变了（不需要读内容）。
    fn clipboard_seq(&self) -> u64;
    fn sleep_ms(&mut self, ms: u64);
    /// 干跑模式下不允许产生副作用。
    fn is_dry_run(&self) -> bool;

    /// 把文本直接"打"进去（不经过剪贴板）。
    /// 默认不支持，此时 [`RecipeHost::paste`] 会退回到实时剪贴板。
    fn type_text(&mut self, _text: &str) -> Result<(), String> {
        Err("当前平台不支持文本注入".to_string())
    }

    /// 取回采集阶段记录下来的剪贴板内容。默认没有。
    fn recorded_text(&self, _hash: &str) -> Option<String> {
        None
    }

    /// 粘贴。这是"模拟粘贴环节"的落点。
    ///
    /// 记录缺失（用户关掉了内容记录 / 内容已过期被清理 / 当时复制的是图片）时，
    /// 静默退回实时剪贴板——退回去仍然能贴出东西，只是依赖当下剪贴板状态。
    fn paste(&mut self, mode: &PasteMode) -> Result<(), String> {
        match mode {
            PasteMode::Live => self.send_chord("ctrl+v"),
            PasteMode::Recorded { hash } => match self.recorded_text(hash) {
                Some(text) if !text.is_empty() => self.type_text(&text),
                _ => self.send_chord("ctrl+v"),
            },
        }
    }
}
