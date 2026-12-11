//! TrayIconHider-Rules 的 Rust 重写版入口。
//! 安全边界与 C# 版一致：不改注册表、不注入、不结束进程、不联网；
//! 读取托盘仍走“在 explorer 中申请临时缓冲区读回”的方式。

mod autostart;
mod native;
mod rules;
mod ui;
mod win32; // [RUST] 手写 Win32 FFI 声明

fn main() {
    if let Err(e) = ui::run() {
        eprintln!("TrayIconHider-Rules (Rust) 启动失败：{}", e);
    }
}
