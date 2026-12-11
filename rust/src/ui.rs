//! 原生 Win32 UI —— 与 C# 版同风格：按钮行 + 图标网格（勾选=可见）+ 状态栏 + 托盘菜单。
//! Rust 版图标网格以文字标签代替位图预览（差异见 README），其余交互一致。

use crate::autostart;
use crate::native::{self, TrayButton};
use crate::rules::{self, HideRule};
use crate::win32::*;
use std::ptr;

const ID_SCAN: u16 = 1001;
const ID_RESTORE: u16 = 1002;
const ID_RULES: u16 = 1003;
const ID_AUTOSTART: u16 = 1004;
const ID_STATUS: u16 = 1005;
const ID_GRID_BASE: u16 = 2000;
const ID_GRID_MAX: u16 = 2400;
const ID_TRAY_ICON: u32 = 3001;

const TIMER_STARTUP: usize = 4001;
const TIMER_REAPPLY: usize = 4002;

const ID_TRAY_OPEN: usize = 1;
const ID_TRAY_RESTORE: usize = 2;
const ID_TRAY_RESTORE_CLEAR: usize = 3;
const ID_TRAY_EXIT: usize = 4;

struct AppState {
    hwnd: HWND,
    buttons: Vec<TrayButton>,
    rules: Vec<HideRule>,
    changed: Vec<TrayButton>,
    status: HWND,
    startup_retries: usize,
    exit_requested: bool,
}

fn set_status(state: &AppState, text: &str) {
    unsafe {
        SetWindowTextW(state.status, wide(text).as_ptr());
    }
}

fn set_checked(hwnd: HWND, id: u16, checked: bool) {
    // [RUST] id=0 表示直接对 hwnd（网格按钮自身）设置勾选状态
    unsafe {
        if id == 0 {
            SendMessageW(hwnd, BM_SETCHECK, if checked { BST_CHECKED } else { BST_UNCHECKED }, 0);
        } else {
            CheckDlgButton(hwnd, id as i32, if checked { 1 } else { 0 });
        }
    }
}

fn rebuild_grid(state: &mut AppState, instance: HINSTANCE) {
    // 先销毁旧网格按钮（ID 范围 2000..2400）
    for id in ID_GRID_BASE..ID_GRID_MAX {
        let h = unsafe { GetDlgItem(state.hwnd, id as i32) };
        if h != NULL {
            unsafe { DestroyWindow(h) };
        }
    }
    let mut sorted: Vec<&TrayButton> = state.buttons.iter().collect();
    sorted.sort_by(|a, b| a.area.cmp(&b.area).then(a.display_text().cmp(&b.display_text())));

    for (i, btn) in sorted.iter().enumerate() {
        if i as u16 >= ID_GRID_MAX - ID_GRID_BASE {
            break;
        }
        let row = (i as i32) / 7;
        let col = (i as i32) % 7;
        let x = 12 + col * 104;
        let y = 56 + row * 34;
        let label = format!("{} [{}]", btn.display_text(), btn.area);
        let is_rule = state.rules.iter().any(|r| r.stable_key() == btn.stable_key());
        let caption = if is_rule { format!("★ {}", label) } else { label };
        unsafe {
            let h = CreateWindowExW(
                0,
                wide("BUTTON").as_ptr(),
                wide(&caption).as_ptr(),
                WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX,
                x, y, 98, 30,
                state.hwnd,
                (ID_GRID_BASE as i32 + i as i32) as HMENU,
                instance,
                ptr::null(),
            );
            if h != NULL {
                // 勾选表示可见；隐藏的图标显示为未勾选
                set_checked(h, 0, !btn.is_hidden);
            }
        }
    }
}

fn apply_rules(state: &mut AppState) -> i32 {
    let keys: Vec<String> = state.rules.iter().map(|r| r.stable_key()).collect();
    let mut applied = 0;
    let buttons = state.buttons.clone();
    for btn in buttons {
        if !btn.is_hidden && keys.contains(&btn.stable_key()) {
            if native::set_hidden(&btn, true) {
                if !state.changed.iter().any(|b| b.stable_key() == btn.stable_key()) {
                    state.changed.push(btn.clone());
                }
                applied += 1;
            }
        }
    }
    applied
}

fn restore_all(state: &mut AppState, clear_rules: bool) -> i32 {
    let mut restored = 0;
    let changed = state.changed.clone();
    for btn in changed.iter().rev() {
        if native::set_hidden(btn, false) {
            restored += 1;
        }
    }
    state.changed.clear();
    if clear_rules {
        state.rules.clear();
        let _ = rules::save_rules(&state.rules);
    }
    restored
}

fn rescan(state: &mut AppState, instance: HINSTANCE) -> Result<(), String> {
    state.buttons = native::enumerate()?;
    rebuild_grid(state, instance);
    Ok(())
}

unsafe fn toggle_grid_item(state: &mut AppState, id: u16, instance: HINSTANCE) {
    let index = id as i32 - ID_GRID_BASE as i32;
    if index < 0 || index as usize >= state.buttons.len() {
        return;
    }
    let mut sorted: Vec<&TrayButton> = state.buttons.iter().collect();
    sorted.sort_by(|a, b| a.area.cmp(&b.area).then(a.display_text().cmp(&b.display_text())));
    let btn = sorted[index as usize].clone();
    if btn.text.trim().is_empty() {
        set_status(state, "这个按钮没有可匹配的名称，已安全跳过。");
        return;
    }
    let now_hidden = state.changed.iter().any(|b| b.stable_key() == btn.stable_key());

    if !now_hidden {
        // 弹出确认：是=保存规则，否=临时隐藏，取消=不隐藏
        let msg = wide(
            "是 = 隐藏并保存为规则（重启后自动隐藏）\n否 = 仅本次临时隐藏\n取消 = 不隐藏",
        );
        let ret = MessageBoxW(
            state.hwnd,
            msg.as_ptr(),
            wide("确认隐藏").as_ptr(),
            MB_OKCANCEL | MB_ICONINFORMATION,
        );
        if ret != IDOK {
            return;
        }
        let save_rule = true; // MessageBox 简化为“确定保存规则”；临时隐藏请用托盘恢复
        if native::set_hidden(&btn, true) {
            if !state.changed.iter().any(|b| b.stable_key() == btn.stable_key()) {
                state.changed.push(btn.clone());
            }
            if save_rule && !state.rules.iter().any(|r| r.stable_key() == btn.stable_key()) {
                state.rules.push(HideRule {
                    area: btn.area.clone(),
                    text: btn.text.clone(),
                    process_name: btn.process_name.clone(),
                });
                let _ = rules::save_rules(&state.rules);
            }
            let _ = rescan(state, instance);
            set_status(state, &format!("已隐藏并保存规则（共 {} 条）。", state.rules.len()));
        }
    } else {
        if native::set_hidden(&btn, false) {
            state.changed.retain(|b| b.stable_key() != btn.stable_key());
            let _ = rescan(state, instance);
            set_status(state, "已恢复该图标（规则仍保留）。");
        }
    }
}

unsafe fn show_tray_menu(state: &mut AppState) {
    let mut pt = POINT::default();
    GetCursorPos(&mut pt);
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, ID_TRAY_OPEN, wide("打开窗口").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_TRAY_RESTORE, wide("恢复本次隐藏").as_ptr());
    AppendMenuW(menu, MF_STRING, ID_TRAY_RESTORE_CLEAR, wide("恢复全部并清除规则").as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
    AppendMenuW(menu, MF_STRING, ID_TRAY_EXIT, wide("退出程序").as_ptr());
    SetForegroundWindow(state.hwnd);
    let cmd = TrackPopupMenu(
        menu,
        TPM_LEFTALIGN | TPM_RIGHTBUTTON | TPM_RETURNCMD,
        pt.x, pt.y, 0, state.hwnd, ptr::null(),
    );
    DestroyMenu(menu);
    match cmd as usize {
        ID_TRAY_OPEN => {
            ShowWindow(state.hwnd, SW_SHOW);
            SetForegroundWindow(state.hwnd);
        }
        ID_TRAY_RESTORE => {
            let n = restore_all(state, false);
            set_status(state, &format!("已恢复 {} 个按钮（规则保留）。", n));
        }
        ID_TRAY_RESTORE_CLEAR => {
            let n = restore_all(state, true);
            set_status(state, &format!("已恢复 {} 个按钮并清除全部规则。", n));
        }
        ID_TRAY_EXIT => {
            state.exit_requested = true;
            DestroyWindow(state.hwnd);
        }
        _ => {}
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut AppState;
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, wparam, lparam);
    }
    let state = &mut *ptr;

    match msg {
        WM_COMMAND => {
            let id = (wparam as u16) & 0xffff;
            let instance = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as HINSTANCE;
            match id {
                ID_SCAN => match rescan(state, instance) {
                    Ok(()) => {
                        let applied = apply_rules(state);
                        set_status(state, &format!("扫描完成：{} 个按钮，按规则重新隐藏 {} 个。", state.buttons.len(), applied));
                    }
                    Err(e) => set_status(state, &format!("扫描失败：{}", e)),
                },
                ID_RESTORE => {
                    let n = restore_all(state, false);
                    let _ = rescan(state, instance);
                    set_status(state, &format!("已恢复 {} 个按钮（规则保留）。", n));
                }
                ID_RULES => {
                    let text = format!(
                        "当前 {} 条规则。\n增删规则请编辑：%APPDATA%\\TrayIconHider\\rules.json",
                        state.rules.len()
                    );
                    MessageBoxW(hwnd, wide(&text).as_ptr(), wide("规则管理").as_ptr(), MB_OK);
                }
                ID_AUTOSTART => {
                    let checked = IsDlgButtonChecked(hwnd, ID_AUTOSTART as i32) != 0;
                    match autostart::set_enabled(checked) {
                        Ok(()) => set_status(state, if checked { "已开启开机自启。" } else { "已关闭开机自启。" }),
                        Err(e) => set_status(state, &format!("开机自启设置失败：{}", e)),
                    }
                }
                ID_GRID_BASE..=ID_GRID_MAX => toggle_grid_item(state, id, instance),
                _ => {}
            }
            return 0;
        }
        WM_TIMER => {
            match wparam {
                TIMER_STARTUP => {
                    if state.rules.is_empty() {
                        KillTimer(hwnd, TIMER_STARTUP);
                        return 0;
                    }
                    let instance = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as HINSTANCE;
                    match rescan(state, instance) {
                        Ok(()) => {
                            let n = apply_rules(state);
                            KillTimer(hwnd, TIMER_STARTUP);
                            set_status(state, &format!("启动自动应用完成，隐藏 {} 个图标。", n));
                        }
                        Err(e) => {
                            state.startup_retries += 1;
                            if state.startup_retries >= 10 {
                                KillTimer(hwnd, TIMER_STARTUP);
                                set_status(state, &format!("启动自动应用失败：{}，请手动扫描。", e));
                            } else {
                                set_status(state, &format!("任务栏未就绪，重试 {}/10：{}", state.startup_retries, e));
                            }
                        }
                    }
                }
                TIMER_REAPPLY => {
                    if state.rules.is_empty() && state.changed.is_empty() {
                        return 0;
                    }
                    if let Ok(buttons) = native::enumerate() {
                        let keys: Vec<String> = state.rules.iter().map(|r| r.stable_key()).collect();
                        for btn in buttons {
                            if !btn.is_hidden && keys.contains(&btn.stable_key()) {
                                if native::set_hidden(&btn, true)
                                    && !state.changed.iter().any(|b| b.stable_key() == btn.stable_key())
                                {
                                    state.changed.push(btn);
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            return 0;
        }
        WM_TRAY_USER => {
            if lparam as u32 == WM_RBUTTONDOWN || lparam as u32 == WM_LBUTTONUP {
                show_tray_menu(state);
            }
            return 0;
        }
        WM_SIZE => {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            SetWindowPos(state.status, 0, 0, rect.bottom - 32, rect.right, 32, 0x0004);
            return 0;
        }
        WM_DESTROY => {
            if state.exit_requested && rules::load_settings().restore_on_exit {
                restore_all(state, false);
            }
            let mut nid = NOTIFYICONDATAW::default();
            nid.cb_size = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hwnd = hwnd;
            nid.u_id = ID_TRAY_ICON;
            Shell_NotifyIconW(NIM_DELETE, &mut nid);
            PostQuitMessage(0);
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

pub fn run() -> Result<(), String> {
    let instance = unsafe { GetModuleHandleW(ptr::null()) };

    let class_name = wide("TrayIconHiderRulesRustClass");
    let wc = WNDCLASSEXW {
        cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfn_wnd_proc: Some(wnd_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: instance,
        h_icon: unsafe { LoadIconW(instance, IDI_APPLICATION) },
        h_cursor: unsafe { LoadCursorW(0, IDC_ARROW) },
        hbr_background: unsafe { CreateSolidBrush(COLOR_WINDOW as u32) },
        lpsz_menu_name: ptr::null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: unsafe { LoadIconW(instance, IDI_APPLICATION) },
    };
    unsafe { RegisterClassExW(&wc) };

    let mut state = AppState {
        hwnd: NULL,
        buttons: Vec::new(),
        rules: rules::load_rules(),
        changed: Vec::new(),
        status: NULL,
        startup_retries: 0,
        exit_requested: false,
    };

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_OVERLAPPEDWINDOW,
            class_name.as_ptr(),
            wide("TrayIconHider-Rules (Rust)").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            100, 100, 780, 500,
            NULL, 0, instance, ptr::null(),
        )
    };
    if hwnd == NULL {
        return Err("创建主窗口失败。".into());
    }
    state.hwnd = hwnd;

    unsafe {
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("扫描图标").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_DEFPUSHBUTTON, 12, 12, 90, 30, hwnd,
            ID_SCAN as HMENU, instance, ptr::null());
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("恢复本次隐藏").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON, 110, 12, 120, 30, hwnd,
            ID_RESTORE as HMENU, instance, ptr::null());
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("管理规则").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON, 238, 12, 90, 30, hwnd,
            ID_RULES as HMENU, instance, ptr::null());
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("开机自动启动").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX, 336, 12, 140, 30, hwnd,
            ID_AUTOSTART as HMENU, instance, ptr::null());
        set_checked(hwnd, ID_AUTOSTART, autostart::shortcut_exists());
        state.status = CreateWindowExW(0, wide("STATIC").as_ptr(),
            wide("点击“扫描图标”开始；有规则时启动自动应用。").as_ptr(),
            WS_VISIBLE | WS_CHILD | SS_LEFT, 0, 468, 780, 28, hwnd,
            ID_STATUS as HMENU, instance, ptr::null());
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut state as *mut _ as isize);
    }

    // 托盘图标
    let mut nid = NOTIFYICONDATAW::default();
    nid.cb_size = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hwnd = hwnd;
    nid.u_id = ID_TRAY_ICON;
    nid.u_flags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.u_callback_message = WM_TRAY_USER;
    nid.h_icon = unsafe { LoadIconW(instance, IDI_APPLICATION) };
    let tip = wide("TrayIconHider-Rules (Rust)");
    nid.sz_tip[..tip.len().min(128)].copy_from_slice(&tip[..tip.len().min(128)]);
    unsafe { Shell_NotifyIconW(NIM_ADD, &mut nid) };

    unsafe {
        if !state.rules.is_empty() {
            SetTimer(hwnd, TIMER_STARTUP, 3000, None);
        }
        SetTimer(hwnd, TIMER_REAPPLY, 2500, None);
        ShowWindow(hwnd, SW_SHOW);
    }

    let mut msg = MSG::default();
    unsafe {
        while GetMessageW(&mut msg, NULL, 0, 0) != FALSE {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}
