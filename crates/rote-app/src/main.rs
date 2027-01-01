// 只在 release 下隐藏控制台窗口；debug 构建保留输出方便排查。
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod app;
#[cfg(windows)]
mod capture;
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
mod engine;
#[cfg(windows)]
mod plat;
#[cfg(windows)]
mod tray;

fn main() {
    #[cfg(windows)]
    app::run();

    #[cfg(not(windows))]
    {
        println!("手熟 Rote 是 Windows 程序。");
        println!("在 Windows 上：cargo run -p rote-app --release");
        println!("在 Linux/macOS 上交叉编译：bash scripts/build-windows.sh");
    }
}
