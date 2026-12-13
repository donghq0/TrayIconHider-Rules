//! TrayIconHider-Rules 的 Rust 重写版入口。
//! 安全边界与 C# 版一致：不改注册表、不注入、不结束进程、不联网；
//! 读取托盘仍走“在 explorer 中申请临时缓冲区读回”的方式。

// [RUST-FIX] 关键：声明为 Windows GUI 子系统，双击运行时不再弹出黑色控制台窗口。
// 原来的 exe 是控制台子系统（Windows CUI），启动时黑框一闪，容易被误认为“闪退”。
// 副作用：GUI 子系统下 stdout/stderr 不可见，因此启动错误改用 MessageBoxW 弹窗提示。
#![windows_subsystem = "windows"]

mod autostart;
mod native;
mod rules;
mod ui;
mod win32; // [RUST] 手写 Win32 FFI 声明

fn main() {
    // [DPI] WinForms 版按物理像素布局；这里显式声明 DPI 感知，避免系统把 820×600
    // 的窗口放大成 1230×900，导致按钮行和图标网格错位。
    unsafe {
        if win32::SetProcessDpiAwarenessContext(
            win32::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        ) == 0
        {
            let _ = win32::SetProcessDPIAware();
        }
    }

    if let Err(e) = ui::run() {
        // [RUST-FIX] GUI 子系统无控制台，用消息框把启动失败原因显示出来，避免静默退出。
        let text = win32::wide(&format!("TrayIconHider-Rules (Rust) 启动失败：\n\n{}", e));
        let caption = win32::wide("启动失败");
        unsafe {
            win32::MessageBoxW(
                0,
                text.as_ptr(),
                caption.as_ptr(),
                win32::MB_ICONERROR | win32::MB_OK,
            );
        }
    }
}
