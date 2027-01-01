//! Rote 的算法内核。
//!
//! 设计约束（决定了这里的每个模块形状）：
//!
//! * **无平台依赖**：整条流水线（采集后的形状事件 → 挖掘 → 编译 → 执行）
//!   都不碰 Win32，因此可以在任意系统上被单元测试覆盖。平台能力通过
//!   [`host::RecipeHost`] 注入。
//! * **内容无关**：内核只认识"形状"（应用、标题类、和弦、剪贴板类型/长度/哈希），
//!   永远不持有用户输入或剪贴板内容。

pub mod compile;
pub mod dates;
pub mod event;
pub mod host;
pub mod ledger;
pub mod miner;
pub mod recipe;
pub mod runner;
pub mod settings;
pub mod stats;
pub mod store;
pub mod synth;
pub mod text;
pub mod tokenize;

pub use compile::{compile, CompileCtx};
pub use event::{ClipKind, EvKind, RawEvent};
pub use host::{RecipeHost, WinRef};
pub use ledger::Ledger;
pub use miner::{mine, MineCfg, PItem, Pattern, WindowTarget};
pub use recipe::{Evidence, Guard, PasteMode, RAction, RStep, Recipe};
pub use runner::{run, saved_seconds, RunOutcome};
pub use settings::Settings;
pub use store::{ClipText, Store};
pub use tokenize::{tokenize, Skel, Step, Tok};
