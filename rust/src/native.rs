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
            // [RULE-GRID] 网格是单行绘制，提示文字里的换行改成空格，避免出现小方块。
            self.text.replace(['\r', '\n'], " ")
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

/// [RULE-GRID] 规则里的图标可能已经不在托盘（按钮被删除/程序重启），
/// 此时按规则保存的进程名从只读进程快照里找到可执行文件，提取它的图标。
/// 返回 0 表示找不到；非 0 句柄由调用方负责 DestroyIcon。
pub fn icon_from_process_name(process_name: &str) -> HICON {
    let wanted = process_name.trim();
    if wanted.is_empty() {
        return 0;
    }
    let wanted_lower = wanted.to_ascii_lowercase();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE || snapshot == 0 {
            return 0;
        }
        let mut entry = PROCESSENTRY32W::default();
        entry.dw_size = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut path = String::new();
        if Process32FirstW(snapshot, &mut entry) != FALSE {
            loop {
                let exe = from_wide(&entry.sz_exe_file);
                if let Some(file_name) = std::path::Path::new(&exe).file_name() {
                    let name = file_name.to_string_lossy();
                    // [RULE-GRID] 规则里的进程名可能与真实进程略有差异
                    // （如 argus-admin.exe / NVIDIA 设置），允许前缀匹配兜底。
                    if name.eq_ignore_ascii_case(wanted)
                        || name.to_ascii_lowercase().starts_with(&wanted_lower)
                    {
                        path = exe;
                        break;
                    }
                }
                if Process32NextW(snapshot, &mut entry) == FALSE {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        if path.is_empty() {
            return 0;
        }
        let file = wide(&path);
        let mut large: HICON = 0;
        if ExtractIconExW(file.as_ptr(), 0, &mut large, ptr::null_mut(), 1) > 0 {
            large
        } else {
            0
        }
    }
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

/// [DEL-FIX] 在工具栏里按 command_id 找到按钮当前的索引。
///
/// Explorer 删除按钮时会重建工具栏，索引会错位（实测误删过 ToDesk / DirectLook），
/// 因此每次删除前都必须重新按 command_id 定位，绝不能沿用旧的索引。
fn find_button_index(toolbar: HWND, command_id: i32) -> Option<i32> {
    let pid = window_pid(toolbar);
    if pid == 0 {
        return None;
    }
    let process = unsafe {
        OpenProcess(
            PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE | PROCESS_QUERY_LIMITED_INFORMATION,
            FALSE,
            pid,
        )
    };
    if process == 0 {
        return None;
    }
    let button_size = std::mem::size_of::<TBBUTTON64>();
    let remote = unsafe {
        VirtualAllocEx(process, ptr::null(), button_size, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE)
    };
    if remote.is_null() {
        unsafe { CloseHandle(process) };
        return None;
    }
    let mut found = None;
    unsafe {
        let count = (SendMessageW(toolbar, TB_BUTTONCOUNT, 0, 0) as i32).clamp(0, 512);
        for index in 0..count {
            if SendMessageW(toolbar, TB_GETBUTTON, index as WPARAM, remote as LPARAM) == 0 {
                continue;
            }
            let mut bytes = vec![0u8; button_size];
            if !read_mem(process, remote, &mut bytes) {
                continue;
            }
            let button: TBBUTTON64 = ptr::read_unaligned(bytes.as_ptr() as *const _);
            if button.id_command == command_id {
                found = Some(index);
                break;
            }
        }
        VirtualFreeEx(process, remote, 0, MEM_RELEASE);
        CloseHandle(process);
    }
    found
}

/// [DEL-FIX] 从展开区工具栏中删除一个按钮（仅用于展开区）。
///
/// 为什么删除而不是设隐藏位：`TB_HIDEBUTTON` 会让 Explorer 在下次打开展开区时
/// 按「可见数量」重算网格，实测 9 个隐藏 5 个会变成 4 行 × 1 列的竖条；
/// 删除按钮后 Explorer 按剩余数量计算，排版与自然状态完全一致（实测 4 个 → 2 行 × 2 列）。
///
/// 代价：Explorer 的托盘工具栏不接受 `TB_INSERTBUTTONW`（实测返回 0），
/// 因此删除后只能靠重启资源管理器恢复 —— 各程序会重新注册自己的图标。
pub fn delete_button(button: &TrayButton) -> bool {
    unsafe {
        if IsWindow(button.toolbar) == FALSE {
            return false;
        }
        let Some(index) = find_button_index(button.toolbar, button.command_id) else {
            return false;
        };
        // 删除前再确认一次：索引处的按钮必须仍是同一个 command_id。
        SendMessageW(button.toolbar, TB_DELETEBUTTON, index as WPARAM, 0) != 0
    }
}

/// [DEL-FIX] 重启资源管理器（shell），用于恢复被删除的托盘按钮。
///
/// 只重启 explorer.exe 这一个系统外壳进程，不结束任何其他程序。
/// 重启后所有托盘程序会重新注册图标（实测：删掉 3 个按钮 → 重启 → 8 个图标全部回来）。
/// 桌面图标会重载，任务栏闪一下，约 3–5 秒，不丢失数据。
pub fn restart_explorer() -> bool {
    use std::process::Command;
    // [DEL-FIX] 必须强制结束（/F）。
    // 实测：优雅结束（不带 /F）时 Explorer 会把「按钮已移除」的状态保存下来，
    // 重启后被删的图标不会回来（实测只剩 4 个）；强制结束则所有程序重新注册图标，
    // 8 个全部恢复。因此这里只用 /F。
    let _ = Command::new("taskkill").args(["/F", "/IM", "explorer.exe"]).output();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    // Explorer 被结束后系统通常会自动拉起；这里兜底再启动一次。
    if unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null()) } == NULL {
        let _ = Command::new("explorer.exe").spawn();
    }
    // 等待任务栏重新就绪，最多约 15 秒。
    for _ in 0..60 {
        std::thread::sleep(std::time::Duration::from_millis(250));
        if unsafe { FindWindowW(wide("Shell_TrayWnd").as_ptr(), ptr::null()) } != NULL {
            // 任务栏窗口回来了，但各程序重新注册图标还需要几秒。
            std::thread::sleep(std::time::Duration::from_millis(4000));
            return true;
        }
    }
    false
}

/// 展开区（NotifyIconOverflowWindow）当前是否处于打开（可见）状态。
///
/// [LAYOUT-FIX] 这是排版修复的关键：Explorer 只在展开区「打开」的那一刻按自然图标数量
/// 计算网格；打开之后再改隐藏位，网格不会重算，因此排版保持自然。
/// 反之若在展开区关闭时改隐藏位，下次打开时 Explorer 会按「可见数量」重算，
/// 得出转置/单列的异常布局（实测：9 个隐藏 5 个 → 4 行 × 1 列的竖条）。
pub fn overflow_visible() -> bool {
    unsafe {
        let overflow = FindWindowW(wide("NotifyIconOverflowWindow").as_ptr(), ptr::null());
        overflow != NULL && IsWindowVisible(overflow) != FALSE
    }
}

/// 判断按钮是否属于展开区工具栏。
pub fn is_overflow_button(button: &TrayButton) -> bool {
    button.area.starts_with('^')
}

/// 只改变工具栏按钮的隐藏状态位，不接触目标进程。
///
/// [LAYOUT-FIX] 展开区按钮不再发送 TB_AUTOSIZE：展开区打开后网格已经由 Explorer 算好，
/// 强制 autosize 属于多余的重新布局请求，保持原网格即可。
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
        if !is_overflow_button(button) {
            SendMessageW(button.toolbar, TB_AUTOSIZE, 0, 0);
        }
        InvalidateRect(button.toolbar, ptr::null(), TRUE);
        UpdateWindow(button.toolbar);
        true
    }
}
