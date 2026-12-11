//! Win32 托盘按钮枚举与隐藏 —— 与 C# 版 NativeTray.cs 完全等价。
//! 安全边界：只在 explorer.exe 中申请固定大小临时缓冲区读回按钮数据并释放；
//! 不注入、不创建远程线程、不写可执行代码、不结束/重启任何进程。

use crate::win32::*;
use std::ptr;

const TRAY_DATA_BYTES: usize = 128;
const TEXT_CHARS: usize = 512;

#[derive(Clone, Debug)]
pub struct TrayButton {
    pub toolbar: HWND,
    pub command_id: i32,
    pub image_index: i32,
    pub data_pointer: isize,
    pub area: String,
    pub text: String,
    pub is_hidden: bool,
    pub process_name: String,
}

impl TrayButton {
    pub fn stable_key(&self) -> String {
        format!("{}|{}", self.area, self.text)
    }
    pub fn display_text(&self) -> String {
        if self.text.trim().is_empty() {
            format!("(未提供名称，按钮 ID {})", self.command_id)
        } else {
            self.text.clone()
        }
    }
}

fn window_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
    pid
}

unsafe fn read_mem(handle: HANDLE, addr: *const std::ffi::c_void, buf: &mut [u8]) -> bool {
    ReadProcessMemory(handle, addr, buf.as_mut_ptr() as *mut _, buf.len(), ptr::null_mut()) != FALSE
}

fn find_descendant(root: HWND, class: &str) -> HWND {
    struct State {
        class: Vec<u16>,
        found: HWND,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let state = &mut *(lparam as *mut State);
        let mut name = [0u16; 128];
        let len = GetClassNameW(hwnd, name.as_mut_ptr(), name.len() as i32);
        if len > 0 && from_wide(&name[..len as usize]) == from_wide(&state.class) {
            state.found = hwnd;
            return FALSE; // 停止枚举
        }
        TRUE
    }
    let mut state = State {
        class: wide(class),
        found: NULL,
    };
    unsafe { EnumChildWindows(root, cb, &mut state as *mut _ as LPARAM) };
    state.found
}

/// [RUST-FULL] 只读地从 TRAYDATA 固定前缀里找拥有者进程的可执行文件路径。
/// 复用与图标提取完全相同的偏移范围和 QueryFullProcessImageName 调用。
fn owner_process_path(data: &[u8; TRAY_DATA_BYTES]) -> String {
    let step = std::mem::size_of::<isize>();
    let mut offset = 0usize;
    while offset + step <= 32 {
        let bytes: [u8; std::mem::size_of::<isize>()] = data[offset..offset + step].try_into().unwrap();
        let value = isize::from_ne_bytes(bytes);
        offset += step;
        if value == 0 {
            continue;
        }
        let pid = window_pid(value as HWND);
        if pid == 0 {
            continue;
        }
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
        if h == 0 {
            continue;
        }
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let ok = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size) };
        unsafe { CloseHandle(h) };
        if ok != FALSE && size > 0 {
            return from_wide(&buf[..size as usize]);
        }
    }
    String::new()
}

/// 只读地从 TRAYDATA 前缀解析拥有者进程名（与 C# TryGetOwnerProcessName 等价）。
fn owner_process_name(data_pointer: isize, explorer_pid: u32) -> String {
    if data_pointer == 0 || explorer_pid == 0 {
        return String::new();
    }
    let process = unsafe { OpenProcess(PROCESS_VM_READ, FALSE, explorer_pid) };
    if process == 0 {
        return String::new();
    }
    let result = unsafe {
        let mut data = [0u8; TRAY_DATA_BYTES];
        if !read_mem(process, data_pointer as *const _, &mut data) {
            String::new()
        } else {
            let path = owner_process_path(&data);
            std::path::Path::new(&path)
                .file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        }
    };
    unsafe { CloseHandle(process) };
    result
}

/// [RUST-FULL] 只读地读取 TRAYDATA 固定前缀，返回副本。
fn read_tray_data(data_pointer: isize) -> Option<[u8; TRAY_DATA_BYTES]> {
    if data_pointer == 0 {
        return None;
    }
    let pid = window_pid(unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null()) });
    if pid == 0 {
        return None;
    }
    let process = unsafe { OpenProcess(PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION, FALSE, pid) };
    if process == 0 {
        return None;
    }
    let mut data = [0u8; TRAY_DATA_BYTES];
    let ok = unsafe { read_mem(process, data_pointer as *const _, &mut data) };
    unsafe { CloseHandle(process) };
    if ok { Some(data) } else { None }
}

/// [RUST-FULL] 从 TRAYDATA 里取图标副本：优先拥有者进程的可执行文件图标，
/// 再逐个指针大小的候选句柄用 CopyIcon 验证（与 C# TryGetTrayDataIcon 等价）。
fn tray_data_icon(button: &TrayButton) -> HICON {
    let Some(data) = read_tray_data(button.data_pointer) else {
        return 0;
    };
    // 可执行文件图标在运行期切换托盘位图时仍稳定，优先使用。
    let path = owner_process_path(&data);
    if !path.is_empty() {
        let file = wide(&path);
        let mut large: HICON = 0;
        unsafe {
            if ExtractIconExW(file.as_ptr(), 0, &mut large, ptr::null_mut(), 1) > 0 && large != 0 {
                return large; // 调用方负责 DestroyIcon
            }
        }
    }
    // 逐指针大小候选验证，不信任任何单一硬编码偏移。
    let step = std::mem::size_of::<isize>();
    let mut offset = 0usize;
    while offset + step <= TRAY_DATA_BYTES {
        let bytes: [u8; std::mem::size_of::<isize>()] = data[offset..offset + step].try_into().unwrap();
        let value = isize::from_ne_bytes(bytes);
        if value != 0 {
            let copied = unsafe { CopyIcon(value as HICON) };
            if copied != 0 {
                return copied; // 调用方负责 DestroyIcon
            }
        }
        offset += step;
    }
    0
}

/// [RUST-FULL] 取按钮图标副本，降级链与 C# TryGetIcon 一致：
/// TRAYDATA 图标 → Explorer 共享 image list。全程只读/复制，不写其他进程内存。
/// 返回 0 表示无图标；非 0 句柄由调用方负责 DestroyIcon。
pub fn get_icon(button: &TrayButton) -> HICON {
    if unsafe { IsWindow(button.toolbar) } == FALSE {
        return 0;
    }
    let icon = tray_data_icon(button);
    if icon != 0 {
        return icon;
    }
    if button.image_index >= 0 {
        unsafe {
            let image_list = SendMessageW(button.toolbar, TB_GETIMAGELIST, 0, 0) as HIMAGELIST;
            if image_list != 0 {
                let h = ImageList_GetIcon(image_list, button.image_index, ILD_NORMAL);
                if h != 0 {
                    return h;
                }
            }
        }
    }
    0
}

fn read_button_text(toolbar: HWND, process: HANDLE, remote: *mut std::ffi::c_void, id: i32) -> String {
    unsafe {
        let len = SendMessageW(toolbar, TB_GETBUTTONTEXTW, id as WPARAM, remote as LPARAM) as i32;
        if len <= 0 || len >= TEXT_CHARS as i32 {
            return String::new();
        }
        let mut bytes = vec![0u8; ((len + 1) * 2) as usize];
        if !read_mem(process, remote, &mut bytes) {
            return String::new();
        }
        let wide: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|c| u16::from_ne_bytes([c[0], c[1]]))
            .collect();
        from_wide(&wide).trim().to_string()
    }
}

fn read_toolbar(toolbar: HWND, area: &str, explorer_pid: u32) -> Result<Vec<TrayButton>, String> {
    let pid = window_pid(toolbar);
    if pid == 0 {
        return Ok(Vec::new());
    }
    let process = unsafe {
        OpenProcess(
            PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_LIMITED_INFORMATION,
            FALSE,
            pid,
        )
    };
    if process == 0 {
        return Err("无法读取 Explorer 托盘，请以管理员身份运行本工具。".into());
    }

    let button_size = std::mem::size_of::<TBBUTTON64>();
    let buffer_size = button_size.max(TEXT_CHARS * 2);
    let remote = unsafe {
        VirtualAllocEx(process, ptr::null(), buffer_size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE)
    };
    if remote.is_null() {
        unsafe { CloseHandle(process) };
        return Err("无法申请临时读取缓冲区。".into());
    }

    let mut result = Vec::new();
    unsafe {
        let count = SendMessageW(toolbar, TB_BUTTONCOUNT, 0, 0) as i32;
        let count = count.clamp(0, 512);
        for index in 0..count {
            let ok = SendMessageW(toolbar, TB_GETBUTTON, index as WPARAM, remote as LPARAM);
            if ok == 0 {
                continue;
            }
            let mut bytes = vec![0u8; button_size];
            if !read_mem(process, remote, &mut bytes) {
                continue;
            }
            let button: TBBUTTON64 = ptr::read_unaligned(bytes.as_ptr() as *const _);
            let text = read_button_text(toolbar, process, remote, button.id_command);
            let process_name = owner_process_name(button.dw_data, explorer_pid);
            result.push(TrayButton {
                toolbar,
                command_id: button.id_command,
                image_index: button.i_bitmap,
                data_pointer: button.dw_data,
                area: area.to_string(),
                text,
                is_hidden: (button.fs_state & TBSTATE_HIDDEN) != 0,
                process_name,
            });
        }
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        CloseHandle(process);
    }
    Ok(result)
}

pub fn enumerate() -> Result<Vec<TrayButton>, String> {
    if std::mem::size_of::<usize>() != 8 {
        return Err("只支持 64 位 Windows。".into());
    }
    let taskbar = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null()) };
    if taskbar == NULL {
        return Err("找不到 Windows 任务栏，请确认 explorer.exe 正在运行。".into());
    }
    let explorer_pid = window_pid(taskbar);
    let mut result = Vec::new();

    let tray_notify = find_descendant(taskbar, "TrayNotifyWnd");
    if tray_notify != NULL {
        let main_toolbar = find_descendant(tray_notify, "ToolbarWindow32");
        if main_toolbar != NULL {
            result.extend(read_toolbar(main_toolbar, "任务栏", explorer_pid)?);
        }
    }

    let overflow = unsafe { FindWindowW(wide("NotifyIconOverflowWindow").as_ptr(), ptr::null()) };
    if overflow != NULL {
        let overflow_toolbar = find_descendant(overflow, "ToolbarWindow32");
        if overflow_toolbar != NULL {
            result.extend(read_toolbar(overflow_toolbar, "^ 展开区", explorer_pid)?);
        }
    }
    Ok(result)
}

pub fn is_vertical_taskbar() -> bool {
    let taskbar = unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null()) };
    if taskbar == NULL {
        return false;
    }
    let mut rect = RECT::default();
    if unsafe { GetWindowRect(taskbar, &mut rect) } != FALSE {
        return (rect.bottom - rect.top) > (rect.right - rect.left);
    }
    false
}

/// 只改变工具栏按钮的隐藏状态位，不接触目标进程。
pub fn set_hidden(button: &TrayButton, hidden: bool) -> bool {
    unsafe {
        if IsWindow(button.toolbar) == FALSE {
            return false;
        }
        let result = SendMessageW(
            button.toolbar,
            TB_HIDEBUTTON,
            button.command_id as WPARAM,
            if hidden { 1 } else { 0 },
        );
        if result == 0 {
            return false;
        }
        SendMessageW(button.toolbar, TB_AUTOSIZE, 0, 0);
        InvalidateRect(button.toolbar, ptr::null(), TRUE);
        UpdateWindow(button.toolbar);
        true
    }
}
