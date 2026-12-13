//! TrayIconHider-Rules 智能启动器
//!
//! 单文件、原生 Win32（不依赖 .NET）。双击后：
//! 1. 检测本机是否已安装 .NET 8 桌面运行时（Microsoft.WindowsDesktop.App 8.x）。
//! 2. 已安装 -> 把内嵌的框架依赖版（约 212 KB）释放到 %APPDATA%\TrayIconHider\fw\
//!             然后启动它，享受完整 C# 功能且无需下载 154 MB 完整包。
//! 3. 未安装 -> 弹出原生对话框，引导用户三选一：
//!             安装 .NET 8 运行时 / 下载 Rust 版（1 MB）/ 下载完整版（154 MB）。

#![windows_subsystem = "windows"]

use std::env;
use std::ffi::{c_void, OsStr};
use std::fs;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::ptr;

// ============ 内嵌的框架依赖版（编译期从 C# 产物读取） ============
// 这四个文件由 C# 项目 dotnet build -c Release 生成。
const FW_EXE: &[u8] = include_bytes!("../../bin/Release/net8.0-windows/TrayIconHider-Rules.exe");
const FW_DLL: &[u8] = include_bytes!("../../bin/Release/net8.0-windows/TrayIconHider-Rules.dll");
const FW_DEPS: &[u8] = include_bytes!("../../bin/Release/net8.0-windows/TrayIconHider-Rules.deps.json");
const FW_RTC: &[u8] = include_bytes!("../../bin/Release/net8.0-windows/TrayIconHider-Rules.runtimeconfig.json");

// ============ 引导链接 ============
// .NET 8 桌面运行时：引导到微软官方下载页（不用 aka.ms 短链，国内会被劫持到 Bing）。
const URL_DOTNET: &str = "https://dotnet.microsoft.com/download/dotnet/8.0/runtime";
// Rust 版：约 1 MB，无需任何运行时。
const URL_RUST: &str = "https://github.com/donghq0/TrayIconHider-Rules/releases/latest/download/TrayIconHider-Rules-Rust.exe";
// C# 完整版：约 154 MB，自包含单文件，无需运行时。
const URL_FULL: &str = "https://github.com/donghq0/TrayIconHider-Rules/releases/latest/download/TrayIconHider-Rules-CSharp.exe";
// Releases 页面：链接打不开时的备选入口。
const URL_RELEASES: &str = "https://github.com/donghq0/TrayIconHider-Rules/releases/latest";

// ============ Win32 基础类型 ============
type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HICON = *mut c_void;
type HCURSOR = *mut c_void;
type HBRUSH = *mut c_void;
type HMENU = *mut c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type BOOL = i32;
type UINT = u32;

const WM_COMMAND: u32 = 0x0111;
const WM_DESTROY: u32 = 0x0002;
const WM_CLOSE: u32 = 0x0010;
const WM_SETFONT: u32 = 0x0030;

const WS_CHILD: u32 = 0x4000_0000;
const WS_VISIBLE: u32 = 0x1000_0000;
const WS_CAPTION: u32 = 0x00C0_0000;
const WS_SYSMENU: u32 = 0x0008_0000;
const WS_BORDER: u32 = 0x0080_0000;
const WS_TABSTOP: u32 = 0x0001_0000;

const BS_PUSHBUTTON: u32 = 0x0000_0000;
const SS_LEFT: u32 = 0x0000_0000;

const COLOR_WINDOW: i32 = 5;
const DEFAULT_GUI_FONT: i32 = 17;
const IDI_APPLICATION: *const u16 = 32512usize as *const u16;
const IDC_ARROW: *const u16 = 32512usize as *const u16;

const SW_SHOWNORMAL: i32 = 1;

// 控件 ID
const ID_INSTALL: u16 = 1001;
const ID_RUST: u16 = 1002;
const ID_FULL: u16 = 1003;
const ID_RELEASES: u16 = 1004;
const ID_CANCEL: u16 = 1005;

#[repr(C)]
struct WndClassW {
    style: UINT,
    lpfn_wnd_proc: Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>,
    cb_cls_extra: i32,
    cb_wnd_extra: i32,
    h_instance: HINSTANCE,
    h_icon: HICON,
    h_cursor: HCURSOR,
    hbr_background: HBRUSH,
    lpsz_menu_name: *const u16,
    lpsz_class_name: *const u16,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(lp_wnd_class: *const WndClassW) -> u16;
    fn CreateWindowExW(
        dw_ex_style: u32,
        lp_class_name: *const u16,
        lp_window_name: *const u16,
        dw_style: u32,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        hwnd_parent: HWND,
        h_menu: HMENU,
        h_instance: HINSTANCE,
        lp_param: *mut c_void,
    ) -> HWND;
    fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> BOOL;
    fn UpdateWindow(hwnd: HWND) -> BOOL;
    fn GetMessageW(lp_msg: *mut Msg, hwnd: HWND, min: UINT, max: UINT) -> BOOL;
    fn TranslateMessage(lp_msg: *const Msg) -> BOOL;
    fn DispatchMessageW(lp_msg: *const Msg) -> LRESULT;
    fn PostQuitMessage(n_exit_code: i32);
    fn DefWindowProcW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn DestroyWindow(hwnd: HWND) -> BOOL;
    fn SendMessageW(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT;
    fn GetSystemMetrics(n_index: i32) -> i32;
    fn MessageBoxW(hwnd: HWND, text: *const u16, caption: *const u16, style: UINT) -> i32;
    fn LoadIconW(h_instance: HINSTANCE, lp_icon_name: *const u16) -> HICON;
    fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> HCURSOR;
}

#[link(name = "gdi32")]
extern "system" {
    fn GetStockObject(fn_object: i32) -> HBRUSH;
}

#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteW(
        hwnd: HWND,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> HINSTANCE;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
}

#[repr(C)]
struct Msg {
    hwnd: HWND,
    message: UINT,
    wparam: WPARAM,
    lparam: LPARAM,
    time: u32,
    pt_x: i32,
    pt_y: i32,
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
}

// ============ .NET 8 桌面运行时检测 ============
/// 检查常见安装位置是否存在 Microsoft.WindowsDesktop.App\8.x。
fn has_dotnet8_desktop() -> bool {
    // 仅供验证引导弹窗用：正常用户不会设置这个变量。
    if env::var_os("TRAYICONHIDER_FORCE_NO_DOTNET").is_some() {
        return false;
    }
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(p) = env::var_os("ProgramFiles") {
        roots.push(PathBuf::from(p).join("dotnet"));
    }
    if let Some(p) = env::var_os("ProgramFiles(x86)") {
        roots.push(PathBuf::from(p).join("dotnet"));
    }
    if let Some(p) = env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(p).join("Programs").join("dotnet"));
    }
    if let Some(p) = env::var_os("DOTNET_ROOT") {
        roots.push(PathBuf::from(p));
    }
    for root in roots {
        let dir = root.join("shared").join("Microsoft.WindowsDesktop.App");
        if let Ok(entries) = fs::read_dir(&dir) {
            for e in entries.flatten() {
                let name = e.file_name().to_string_lossy().into_owned();
                if name.starts_with("8.") && e.path().join("PresentationCore.dll").exists() {
                    return true;
                }
            }
        }
    }
    false
}

// ============ 释放内嵌的框架依赖版 ============
fn fw_dir() -> PathBuf {
    let base = env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\"));
    base.join("TrayIconHider").join("fw")
}

fn write_if_changed(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Ok(old) = fs::read(path) {
        if old.as_slice() == data {
            return Ok(());
        }
    }
    fs::write(path, data)
}

fn release_framework(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    write_if_changed(&dir.join("TrayIconHider-Rules.exe"), FW_EXE)?;
    write_if_changed(&dir.join("TrayIconHider-Rules.dll"), FW_DLL)?;
    write_if_changed(&dir.join("TrayIconHider-Rules.deps.json"), FW_DEPS)?;
    write_if_changed(&dir.join("TrayIconHider-Rules.runtimeconfig.json"), FW_RTC)?;
    Ok(())
}

/// 启动框架依赖版。用 explorer.exe 间接启动，避免启动器退出后子进程被连带关闭。
fn launch_framework(dir: &Path) -> bool {
    let exe = dir.join("TrayIconHider-Rules.exe");
    if !exe.exists() {
        return false;
    }
    let wide_exe = wide(exe.to_string_lossy().as_ref());
    let wide_dir = wide(dir.to_string_lossy().as_ref());
    // ShellExecuteW 直接启动 exe，启动器随后正常退出；子进程独立运行。
    let rc = unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            wide("open").as_ptr(),
            wide_exe.as_ptr(),
            ptr::null(),
            wide_dir.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    (rc as isize) > 32
}

fn message_box(text: &str, caption: &str) {
    unsafe {
        MessageBoxW(
            ptr::null_mut(),
            wide(text).as_ptr(),
            wide(caption).as_ptr(),
            0x0000_0040, // MB_ICONINFORMATION
        );
    }
}

// ============ 引导对话框 ============
fn add_control(
    parent: HWND,
    class: &str,
    text: &str,
    id: u16,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    style: u32,
    instance: HINSTANCE,
) -> HWND {
    let cls = wide(class);
    let lbl = wide(text);
    let hwnd = unsafe {
        CreateWindowExW(
            0,
            cls.as_ptr(),
            lbl.as_ptr(),
            style,
            x,
            y,
            w,
            h,
            parent,
            id as usize as HMENU,
            instance,
            ptr::null_mut(),
        )
    };
    // 用系统 GUI 字体，中文显示正常。
    unsafe {
        let font = GetStockObject(DEFAULT_GUI_FONT);
        if font != ptr::null_mut() {
            SendMessageW(hwnd, WM_SETFONT, font as usize, 1);
        }
    }
    hwnd
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, _lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam & 0xffff) as u16;
            let open = wide("open");
            match id {
                ID_INSTALL => {
                    ShellExecuteW(
                        ptr::null_mut(),
                        open.as_ptr(),
                        wide(URL_DOTNET).as_ptr(),
                        ptr::null(),
                        ptr::null(),
                        SW_SHOWNORMAL,
                    );
                    DestroyWindow(hwnd);
                }
                ID_RUST => {
                    ShellExecuteW(
                        ptr::null_mut(),
                        open.as_ptr(),
                        wide(URL_RUST).as_ptr(),
                        ptr::null(),
                        ptr::null(),
                        SW_SHOWNORMAL,
                    );
                    DestroyWindow(hwnd);
                }
                ID_FULL => {
                    ShellExecuteW(
                        ptr::null_mut(),
                        open.as_ptr(),
                        wide(URL_FULL).as_ptr(),
                        ptr::null(),
                        ptr::null(),
                        SW_SHOWNORMAL,
                    );
                    DestroyWindow(hwnd);
                }
                ID_RELEASES => {
                    ShellExecuteW(
                        ptr::null_mut(),
                        open.as_ptr(),
                        wide(URL_RELEASES).as_ptr(),
                        ptr::null(),
                        ptr::null(),
                        SW_SHOWNORMAL,
                    );
                    DestroyWindow(hwnd);
                }
                ID_CANCEL => {
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, _lparam),
    }
}

fn show_guide_dialog() {
    unsafe {
        let instance = GetModuleHandleW(ptr::null());
        let cls_name = wide("TrayIconHiderLauncherGuide");
        let mut wc: WndClassW = std::mem::zeroed();
        wc.style = 0;
        wc.lpfn_wnd_proc = Some(wnd_proc);
        wc.h_instance = instance;
        wc.h_icon = LoadIconW(instance, IDI_APPLICATION);
        wc.h_cursor = LoadCursorW(ptr::null_mut(), IDC_ARROW);
        wc.hbr_background = (COLOR_WINDOW + 1) as HBRUSH;
        wc.lpsz_class_name = cls_name.as_ptr();
        RegisterClassW(&wc);

        let width = 470;
        let height = 358;
        let screen_w = GetSystemMetrics(0);
        let screen_h = GetSystemMetrics(1);
        let x = (screen_w - width) / 2;
        let y = (screen_h - height) / 2;

        let title = wide("TrayIconHider-Rules 启动器");
        let hwnd = CreateWindowExW(
            0,
            cls_name.as_ptr(),
            title.as_ptr(),
            WS_CAPTION | WS_SYSMENU | WS_BORDER,
            x,
            y,
            width,
            height,
            ptr::null_mut(),
            ptr::null_mut(),
            instance,
            ptr::null_mut(),
        );
        if hwnd == ptr::null_mut() {
            message_box("无法创建引导窗口。请手动访问 GitHub Releases 页面下载。", "启动器错误");
            return;
        }

        let static_style = WS_CHILD | WS_VISIBLE | SS_LEFT;
        let button_style = WS_CHILD | WS_VISIBLE | BS_PUSHBUTTON | WS_TABSTOP;

        add_control(
            hwnd,
            "Static",
            "本程序需要 .NET 8 桌面运行时才能运行完整版。\r\n当前未检测到该运行时，请选择一种方式：",
            0,
            24,
            22,
            width - 48,
            46,
            static_style,
            instance,
        );
        add_control(
            hwnd,
            "Static",
            "• 安装运行时后，本启动器会自动启动轻量完整版（约 212 KB）。\r\n• 不想安装运行时，可改用无需运行时的版本。",
            0,
            24,
            74,
            width - 48,
            40,
            static_style,
            instance,
        );

        let bx = 34;
        let bw = width - 68;
        let bh = 34;
        add_control(hwnd, "Button", "1. 安装 .NET 8 桌面运行时（推荐）", ID_INSTALL, bx, 132, bw, bh, button_style, instance);
        add_control(hwnd, "Button", "2. 下载 Rust 版（约 1 MB，无需运行时）", ID_RUST, bx, 176, bw, bh, button_style, instance);
        add_control(hwnd, "Button", "3. 下载 C# 完整版（约 154 MB，无需运行时）", ID_FULL, bx, 220, bw, bh, button_style, instance);
        add_control(hwnd, "Button", "打不开链接？打开 Releases 页面", ID_RELEASES, bx, 264, 250, 26, button_style, instance);
        add_control(hwnd, "Button", "取消", ID_CANCEL, width - 110, 264, 76, 26, button_style, instance);

        ShowWindow(hwnd, 5); // SW_SHOW
        UpdateWindow(hwnd);

        let mut msg: Msg = std::mem::zeroed();
        while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn main() {
    if has_dotnet8_desktop() {
        let dir = fw_dir();
        match release_framework(&dir) {
            Ok(()) => {
                if launch_framework(&dir) {
                    return;
                }
                message_box(
                    "已检测到 .NET 8 运行时，但轻量版启动失败。请访问 GitHub Releases 页面下载完整版。",
                    "启动失败",
                );
            }
            Err(_) => {
                message_box(
                    "无法写入轻量版文件（可能被占用）。请关闭旧实例后重试，或下载完整版。",
                    "启动失败",
                );
            }
        }
        return;
    }

    show_guide_dialog();
}
