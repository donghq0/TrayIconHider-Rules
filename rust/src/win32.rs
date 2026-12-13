//! 手写 Win32 FFI 声明 —— 与 C# 版 DllImport 一一对应。
//! 只声明本程序实际用到的函数，参数用裸整数/指针，避免强类型包装带来的兼容问题。

#![allow(non_camel_case_types, dead_code)]

use std::ffi::c_void;

pub type HWND = isize;
pub type HANDLE = isize;
pub type HINSTANCE = isize;
pub type HMENU = isize;
pub type HICON = isize;
pub type HBRUSH = isize;
pub type HCURSOR = isize;
// [RUST-FULL] 自绘网格与图标提取所需句柄类型
pub type HDC = isize;
pub type HIMAGELIST = isize;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type BOOL = i32;
pub type DPI_AWARENESS_CONTEXT = isize;
pub type WNDENUMPROC = unsafe extern "system" fn(HWND, LPARAM) -> BOOL;
pub type WNDPROC = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

pub const FALSE: BOOL = 0;
pub const TRUE: BOOL = 1;
pub const NULL: HWND = 0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: i32,
    pub y: i32,
}

// [RUST-FULL] WM_DRAWITEM 的 DRAWITEMSTRUCT（x64 布局），自绘网格按钮用。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct DRAWITEMSTRUCT {
    pub ctl_type: u32,
    pub ctl_id: u32,
    pub item_id: u32,
    pub item_state: u32,
    pub hwnd_item: HWND,
    pub hdc: HDC,
    pub rc_item: RECT,
    pub item_data: usize,
}
impl Default for DRAWITEMSTRUCT {
    fn default() -> Self { unsafe { std::mem::zeroed() } }
}

// [FIX-ICON] PAINTSTRUCT：主窗口自绘网格时 BeginPaint/EndPaint 用。
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PAINTSTRUCT {
    pub hdc: HDC,
    pub f_erase: BOOL,
    pub rc_paint: RECT,
    pub f_restore: BOOL,
    pub f_update: BOOL,
    pub f_inc_update: BOOL,
    pub hdc_save: HDC,
}

// [RUST-FULL] TOOLINFOW（x64 布局），tooltip 控件注册工具用。
#[repr(C)]
pub struct TOOLINFOW {
    pub cb_size: u32,
    pub u_flags: u32,
    pub hwnd: HWND,
    pub u_id: usize,
    pub rect: RECT,
    pub h_instance: HINSTANCE,
    pub lp_str_text: *const u16,
    pub l_param: LPARAM,
}
impl Default for TOOLINFOW {
    fn default() -> Self { unsafe { std::mem::zeroed() } }
}

// [RUST-FULL] INITCOMMONCONTROLSEX，注册 tooltip 等 comctl32 控件类。
#[repr(C)]
pub struct INITCOMMONCONTROLSEX {
    pub dw_size: u32,
    pub dw_icc: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct WNDCLASSEXW {
    pub cb_size: u32,
    pub style: u32,
    pub lpfn_wnd_proc: Option<WNDPROC>,
    pub cb_cls_extra: i32,
    pub cb_wnd_extra: i32,
    pub h_instance: HINSTANCE,
    pub h_icon: HICON,
    pub h_cursor: HCURSOR,
    pub hbr_background: HBRUSH,
    pub lpsz_menu_name: *const u16,
    pub lpsz_class_name: *const u16,
    pub h_icon_sm: HICON,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: u32,
    pub w_param: WPARAM,
    pub l_param: LPARAM,
    pub time: u32,
    pub pt: POINT,
}

// 完整定义的 NOTIFYICONDATAW（x64 布局），用 size_of 计算 cbSize 避免版本差异。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct NOTIFYICONDATAW {
    pub cb_size: u32,
    pub hwnd: HWND,
    pub u_id: u32,
    pub u_flags: u32,
    pub u_callback_message: u32,
    pub h_icon: HICON,
    pub sz_tip: [u16; 128],
    pub dw_state: u32,
    pub dw_state_mask: u32,
    pub sz_info: [u16; 256],
    pub u_version: u32,
    pub sz_info_title: [u16; 64],
    pub dw_info_flags: u32,
    pub guid_item: [u8; 16],
    pub h_balloon_icon: HICON,
}

impl Default for NOTIFYICONDATAW {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

// 窗口样式与消息常量
pub const WS_CHILD: u32 = 0x40000000;
pub const WS_VISIBLE: u32 = 0x10000000;
pub const WS_OVERLAPPEDWINDOW: u32 = 0x00CF0000;
pub const WS_EX_OVERLAPPEDWINDOW: u32 = 0x00000300;
pub const WS_EX_CLIENTEDGE: u32 = 0x00000200;
pub const CS_HREDRAW: u32 = 0x0002;
pub const CS_VREDRAW: u32 = 0x0001;
pub const WM_DESTROY: u32 = 0x0002;
pub const WM_COMMAND: u32 = 0x0111;
pub const WM_TIMER: u32 = 0x0113;
pub const WM_SIZE: u32 = 0x0005;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_TRAY_USER: u32 = 0x0400 + 1;
// [RUST-FULL] 自绘与列表框所需消息/样式常量
pub const WM_DRAWITEM: u32 = 0x002B;
pub const WM_NOTIFY: u32 = 0x004E;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_PAINT: u32 = 0x000F;
pub const WM_ERASEBKGND: u32 = 0x0014;
pub const WM_CLOSE: u32 = 0x0010;
pub const WM_SETTEXT: u32 = 0x000C;
pub const BS_OWNERDRAW: u32 = 0x0000000C;
pub const ODT_BUTTON: u32 = 4;
pub const ODS_SELECTED: u32 = 0x0001;
pub const ODS_DISABLED: u32 = 0x0004;
pub const ODS_FOCUS: u32 = 0x0010;
pub const DT_CENTER: u32 = 0x00000001;
pub const DT_VCENTER: u32 = 0x00000004;
pub const DT_SINGLELINE: u32 = 0x00000020;
pub const DT_WORDBREAK: u32 = 0x00000002;
pub const DT_NOPREFIX: u32 = 0x00000800;
pub const DT_END_ELLIPSIS: u32 = 0x00008000;
pub const TRANSPARENT: i32 = 1;
pub const COLOR_BTNTEXT: i32 = 18;
pub const COLOR_HIGHLIGHT: i32 = 13;
pub const COLOR_HIGHLIGHTTEXT: i32 = 14;
pub const COLOR_GRAYTEXT: i32 = 17;
// ListBox 样式与消息（规则管理对话框）
pub const LBS_NOTIFY: u32 = 0x0001;
pub const LBS_SORT: u32 = 0x0002;
pub const LBS_STANDARD: u32 = LBS_NOTIFY | LBS_SORT | 0x00200000 | 0x00800000; // WS_VSCROLL|WS_BORDER
pub const LB_ADDSTRING: u32 = 0x0180;
pub const LB_INSERTSTRING: u32 = 0x0181;
pub const LB_DELETESTRING: u32 = 0x0182;
pub const LB_RESETCONTENT: u32 = 0x0184;
pub const LB_GETCOUNT: u32 = 0x018B;
pub const LB_GETCURSEL: u32 = 0x0188;
pub const LB_GETTEXT: u32 = 0x0189;
pub const LB_GETTEXTLEN: u32 = 0x018A;
pub const LB_SETCURSEL: u32 = 0x0186;
pub const LBN_SELCHANGE: u32 = 1;
// [RUST-FULL] Tooltip 控件（悬停显示完整名称），类名用字符串 "tooltips_class32"
pub const TTS_NOPREFIX: u32 = 0x00000002;
pub const TTS_ALWAYSTIP: u32 = 0x00000001;
pub const TTF_SUBCLASS: u32 = 0x00000010;
pub const TTF_IDISHWND: u32 = 0x00000001;
pub const TTM_ADDTOOLW: u32 = 0x0400 + 50;
pub const TTM_SETMAXTIPWIDTH: u32 = 0x0400 + 24;
pub const TTM_ACTIVATE: u32 = 0x0400 + 1;
pub const GWLP_USERDATA: i32 = -21;
pub const GWLP_HINSTANCE: i32 = -6;
pub const SW_SHOW: i32 = 5;
pub const IDI_APPLICATION: *const u16 = 32512usize as *const u16;
pub const IDC_ARROW: *const u16 = 32512usize as *const u16;
pub const COLOR_WINDOW: u32 = 5;
/// [DPI] 与 WinForms 版一致使用物理像素，避免 150% 缩放下控件被放大错位。
pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: DPI_AWARENESS_CONTEXT = -4;

// Button 样式
pub const BS_PUSHBUTTON: u32 = 0x00000000;
pub const BS_DEFPUSHBUTTON: u32 = 0x00000001;
pub const BS_AUTOCHECKBOX: u32 = 0x00000003;
pub const BM_SETCHECK: u32 = 0x00F1;
pub const BM_GETCHECK: u32 = 0x00F0;
pub const BST_CHECKED: WPARAM = 1;
pub const BST_UNCHECKED: WPARAM = 0;

// Static 样式
pub const SS_LEFT: u32 = 0x0000;

// 托盘通知
pub const NIM_ADD: u32 = 0;
pub const NIM_DELETE: u32 = 2;
pub const NIF_MESSAGE: u32 = 0x1;
pub const NIF_ICON: u32 = 0x2;
pub const NIF_TIP: u32 = 0x4;

// 菜单
pub const MF_STRING: u32 = 0x00000000;
pub const MF_SEPARATOR: u32 = 0x00000800;
pub const TPM_LEFTALIGN: u32 = 0x0000;
pub const TPM_RIGHTBUTTON: u32 = 0x0002;
pub const TPM_RETURNCMD: u32 = 0x0100;

// 消息框
pub const MB_OK: u32 = 0x0;
pub const MB_OKCANCEL: u32 = 0x1;
pub const MB_YESNOCANCEL: u32 = 0x3; // [RUST-FULL] 是/否/取消
pub const MB_YESNO: u32 = 0x4;
pub const MB_ICONINFORMATION: u32 = 0x40;
pub const MB_ICONERROR: u32 = 0x10;
pub const MB_ICONQUESTION: u32 = 0x20;
pub const MB_ICONWARNING: u32 = 0x30;
pub const MB_DEFBUTTON2: u32 = 0x100;
pub const IDOK: i32 = 1;
pub const IDCANCEL: i32 = 2;
pub const IDYES: i32 = 6;
pub const IDNO: i32 = 7;

// 工具栏消息（与 NativeTray.cs 完全一致）
pub const TB_BUTTONCOUNT: u32 = 0x0418;
pub const TB_GETBUTTON: u32 = 0x0417;
pub const TB_GETBUTTONTEXTW: u32 = 0x044B;
pub const TB_HIDEBUTTON: u32 = 0x0404;
pub const TB_AUTOSIZE: u32 = 0x0421;
/// [DEL-FIX] 从工具栏移除一个按钮（按索引）。Explorer 的托盘工具栏只接受删除，
/// 不接受 TB_INSERTBUTTONW 插回（实测返回 0），因此恢复只能靠重启资源管理器。
pub const TB_DELETEBUTTON: u32 = 0x0416;
pub const TB_GETIMAGELIST: u32 = 0x0431; // [RUST-FULL] 取 Explorer 共享 image list
pub const TBSTATE_HIDDEN: u8 = 0x08;
// [RUST-FULL] 图标相关
pub const ILD_NORMAL: u32 = 0x00000000;
pub const DI_NORMAL: u32 = 0x0003; // DrawIconEx: 使用掩码并按 alpha 绘制
pub const IMAGE_ICON: u32 = 1;
/// [ICON-FIX] 从文件加载图标（配合 IMAGE_ICON 使用）。
pub const LR_LOADFROMFILE: u32 = 0x0010;
/// [TRAY-FIX] 点窗口 × 时用 SW_HIDE 隐藏到托盘，而不是销毁窗口。
pub const SW_HIDE: i32 = 0;
pub const BM_SETIMAGE: u32 = 0x00F7;

// [RULE-GRID] 按进程名取图标所需的快照常量与结构
pub const TH32CS_SNAPPROCESS: u32 = 0x00000002;
pub const INVALID_HANDLE_VALUE: HANDLE = -1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct PROCESSENTRY32W {
    pub dw_size: u32,
    pub cnt_usage: u32,
    pub process_id: u32,
    pub default_heap_id: u32,
    pub module_id: u32,
    pub cnt_threads: i32,
    pub owner_process_id: u32,
    pub base_priority: i32,
    pub flags: u32,
    pub sz_exe_file: [u16; 260],
}
impl Default for PROCESSENTRY32W {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

// 进程权限
pub const PROCESS_VM_OPERATION: u32 = 0x0008;
pub const PROCESS_VM_READ: u32 = 0x0010;
pub const PROCESS_VM_WRITE: u32 = 0x0020;
pub const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

// 内存分配
pub const MEM_COMMIT: u32 = 0x1000;
pub const MEM_RESERVE: u32 = 0x2000;
pub const MEM_RELEASE: u32 = 0x8000;
pub const PAGE_READWRITE: u32 = 0x04;

// TBBUTTON x64 布局（32 字节）
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct TBBUTTON64 {
    pub i_bitmap: i32,
    pub id_command: i32,
    pub fs_state: u8,
    pub fs_style: u8,
    pub reserved0: u8,
    pub reserved1: u8,
    pub reserved2: u8,
    pub reserved3: u8,
    pub dw_data: isize,
    pub i_string: isize,
}

#[link(name = "user32")]
extern "system" {
    pub fn FindWindowW(lp_class_name: *const u16, lp_window_name: *const u16) -> HWND;
    pub fn EnumChildWindows(hwnd_parent: HWND, lp_enum_func: WNDENUMPROC, l_param: LPARAM) -> BOOL;
    pub fn GetClassNameW(hwnd: HWND, lp_class_name: *mut u16, n_max_count: i32) -> i32;
    pub fn GetWindowThreadProcessId(hwnd: HWND, lpdw_process_id: *mut u32) -> u32;
    pub fn IsWindow(hwnd: HWND) -> BOOL;
    pub fn IsWindowVisible(hwnd: HWND) -> BOOL;
    pub fn RegisterWindowMessageW(lp_string: *const u16) -> u32;
    pub fn SendMessageW(hwnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    pub fn BeginPaint(hwnd: HWND, lp_paint: *mut PAINTSTRUCT) -> HDC;
    pub fn EndPaint(hwnd: HWND, lp_paint: *const PAINTSTRUCT) -> BOOL;
    pub fn InvalidateRect(hwnd: HWND, lp_rect: *const RECT, erase: BOOL) -> BOOL;
    pub fn UpdateWindow(hwnd: HWND) -> BOOL;
    pub fn GetWindowRect(hwnd: HWND, lp_rect: *mut RECT) -> BOOL;
    pub fn RegisterClassExW(lp_wc: *const WNDCLASSEXW) -> u16;
    pub fn CreateWindowExW(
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
        lp_param: *const c_void,
    ) -> HWND;
    pub fn DestroyWindow(hwnd: HWND) -> BOOL;
    pub fn ShowWindow(hwnd: HWND, n_cmd_show: i32) -> BOOL;
    pub fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    pub fn GetMessageW(lp_msg: *mut MSG, hwnd: HWND, filter_min: u32, filter_max: u32) -> BOOL;
    pub fn TranslateMessage(lp_msg: *const MSG) -> BOOL;
    pub fn DispatchMessageW(lp_msg: *const MSG) -> LRESULT;
    pub fn DefWindowProcW(hwnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> LRESULT;
    pub fn PostQuitMessage(n_exit_code: i32);
    pub fn SetWindowLongPtrW(hwnd: HWND, n_index: i32, dw_new_long: isize) -> isize;
    pub fn GetWindowLongPtrW(hwnd: HWND, n_index: i32) -> isize;
    pub fn SetTimer(hwnd: HWND, n_id_event: usize, u_elapse: u32, lp_timer_proc: Option<unsafe extern "system" fn(HWND, u32, usize, u32)>) -> usize;
    pub fn KillTimer(hwnd: HWND, n_id_event: usize) -> BOOL;
    pub fn LoadIconW(h_instance: HINSTANCE, lp_icon_name: *const u16) -> HICON;
    /// [ICON-FIX] 从文件加载图标：LoadImageW(0, 路径, IMAGE_ICON, 0, 0, LR_LOADFROMFILE)。
    pub fn LoadImageW(h_instance: HINSTANCE, lp_name: *const u16, u_type: u32, cx: i32, cy: i32, fu_load: u32) -> HANDLE;
    pub fn LoadCursorW(h_instance: HINSTANCE, lp_cursor_name: *const u16) -> HCURSOR;
    pub fn GetCursorPos(lp_point: *mut POINT) -> BOOL;
    pub fn SetProcessDpiAwarenessContext(context: DPI_AWARENESS_CONTEXT) -> BOOL;
    pub fn SetProcessDPIAware() -> BOOL;
    pub fn GetDpiForSystem() -> u32;
    pub fn CreatePopupMenu() -> HMENU;
    pub fn AppendMenuW(h_menu: HMENU, u_flags: u32, u_id_new_item: usize, lp_new_item: *const u16) -> BOOL;
    pub fn TrackPopupMenu(h_menu: HMENU, u_flags: u32, x: i32, y: i32, n_reserved: i32, hwnd: HWND, lp_rect: *const RECT) -> BOOL;
    pub fn DestroyMenu(h_menu: HMENU) -> BOOL;
    pub fn MessageBoxW(hwnd: HWND, lp_text: *const u16, lp_caption: *const u16, u_type: u32) -> i32;
    pub fn SetWindowPos(hwnd: HWND, hwnd_insert_after: HWND, x: i32, y: i32, cx: i32, cy: i32, u_flags: u32) -> BOOL;
    pub fn GetDlgItem(h_dlg: HWND, n_id_dlg_item: i32) -> HWND;
    pub fn SetWindowTextW(h_wnd: HWND, lp_string: *const u16) -> BOOL;
    pub fn EnableWindow(h_wnd: HWND, b_enable: BOOL) -> BOOL;
    pub fn GetClientRect(h_wnd: HWND, lp_rect: *mut RECT) -> BOOL;
    pub fn CheckDlgButton(h_dlg: HWND, n_id_button: i32, u_check: u32) -> BOOL;
    pub fn IsDlgButtonChecked(h_dlg: HWND, n_id_button: i32) -> u32;
    // [RUST-FULL] DrawIcon / 自绘所需
    pub fn DrawIconEx(hdc: HDC, x_left: i32, y_top: i32, h_icon: HICON, cx_width: i32, cy_height: i32, istep_if_ani_cur: u32, hbr_flicker_free_draw: HBRUSH, di_flags: u32) -> BOOL;
    pub fn DrawTextW(hdc: HDC, lp_string: *const u16, n_count: i32, lp_rect: *mut RECT, u_format: u32) -> i32;
    pub fn FillRect(hdc: HDC, lp_rect: *const RECT, hbr: HBRUSH) -> i32;
    pub fn FrameRect(hdc: HDC, lp_rect: *const RECT, hbr: HBRUSH) -> i32;
    pub fn GetSysColor(n_index: i32) -> u32;
    pub fn GetSysColorBrush(n_index: i32) -> HBRUSH;
    pub fn SetTextColor(hdc: HDC, cr_color: u32) -> u32;
    pub fn SetBkMode(hdc: HDC, i_bk_mode: i32) -> i32;
    pub fn GetDC(h_wnd: HWND) -> HDC;
    pub fn ReleaseDC(h_wnd: HWND, h_dc: HDC) -> i32;
    pub fn CopyIcon(h_icon: HICON) -> HICON;
    pub fn DestroyIcon(h_icon: HICON) -> BOOL;
    pub fn GetDlgItemTextW(h_dlg: HWND, n_id_dlg_item: i32, lp_out: *mut u16, cch_max: i32) -> i32;
    pub fn MoveWindow(h_wnd: HWND, x: i32, y: i32, width: i32, height: i32, repaint: BOOL) -> BOOL;
    pub fn SetFocus(h_wnd: HWND) -> HWND;
    pub fn GetFocus() -> HWND;
    pub fn PostMessageW(h_wnd: HWND, msg: u32, w_param: WPARAM, l_param: LPARAM) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    pub fn OpenProcess(dw_desired_access: u32, b_inherit_handle: BOOL, dw_process_id: u32) -> HANDLE;
    pub fn CloseHandle(h_object: HANDLE) -> BOOL;
    pub fn VirtualAllocEx(h_process: HANDLE, lp_address: *const c_void, dw_size: usize, fl_allocation_type: u32, fl_protect: u32) -> *mut c_void;
    pub fn VirtualFreeEx(h_process: HANDLE, lp_address: *mut c_void, dw_size: usize, dw_free_type: u32) -> BOOL;
    pub fn ReadProcessMemory(h_process: HANDLE, lp_base_address: *const c_void, lp_buffer: *mut c_void, n_size: usize, lp_number_of_bytes_read: *mut usize) -> BOOL;
    pub fn QueryFullProcessImageNameW(h_process: HANDLE, dw_flags: u32, lp_exe_name: *mut u16, lpdw_size: *mut u32) -> BOOL;
    pub fn GetModuleHandleW(lp_module_name: *const u16) -> HINSTANCE;
    // [RULE-GRID] 只读快照：按规则里的进程名找可执行文件图标
    pub fn CreateToolhelp32Snapshot(dw_flags: u32, th32_process_id: u32) -> HANDLE;
    pub fn Process32FirstW(h_snapshot: HANDLE, lp_process_entry: *mut PROCESSENTRY32W) -> BOOL;
    pub fn Process32NextW(h_snapshot: HANDLE, lp_process_entry: *mut PROCESSENTRY32W) -> BOOL;
}

#[link(name = "gdi32")]
extern "system" {
    pub fn CreateSolidBrush(cr_color: u32) -> HBRUSH;
    pub fn CreateCompatibleDC(hdc: HDC) -> HDC;
    pub fn SelectObject(hdc: HDC, hgdiobj: isize) -> isize;
    pub fn DeleteDC(hdc: HDC) -> BOOL;
    pub fn DeleteObject(h_object: isize) -> BOOL;
}

pub const ICC_TAB_CLASSES: u32 = 0x00000008; // 含 tooltips_class32
pub const ICC_STANDARD_CLASSES: u32 = 0x00004000;

// [RUST-FULL] comctl32：从 Explorer 共享 image list 取图标副本（不读目标进程）
#[link(name = "comctl32")]
extern "system" {
    pub fn ImageList_GetIcon(himl: HIMAGELIST, i: i32, flags: u32) -> HICON;
    pub fn InitCommonControlsEx(lp_icce: *const INITCOMMONCONTROLSEX) -> BOOL;
}

// [RUST-FULL] shell32：从拥有者进程的可执行文件提取图标（图标降级链的一环）
#[link(name = "shell32")]
extern "system" {
    pub fn ExtractIconExW(lpsz_file: *const u16, n_icon_index: i32, phicon_large: *mut HICON, phicon_small: *mut HICON, n_icons: u32) -> u32;
}

// Shell_NotifyIconW 位于 shell32.dll（用于注册本工具自己的托盘图标，非隐藏目标图标）
#[link(name = "shell32")]
extern "system" {
    pub fn Shell_NotifyIconW(dw_message: u32, lp_data: *mut NOTIFYICONDATAW) -> BOOL;
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

pub fn from_wide(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}
