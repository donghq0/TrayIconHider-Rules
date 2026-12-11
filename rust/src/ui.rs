//! 原生 Win32 UI —— 与 C# 版同风格：按钮行 + 图标网格（真实图标 + 勾选态）+ 状态栏 + 托盘菜单。
//! [RUST-FULL] 本次补齐：真实图标自绘、悬停 tooltip、三选确认、规则管理对话框。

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

// [RUST-FULL] 规则管理对话框控件 ID
const ID_RULE_LIST: u16 = 5000;
const ID_RULE_DELETE: u16 = 5001;
const ID_RULE_CLEAR: u16 = 5002;
const ID_RULE_CLOSE: u16 = 5003;

const TIMER_STARTUP: usize = 4001;
const TIMER_REAPPLY: usize = 4002;

const ID_TRAY_OPEN: usize = 1;
const ID_TRAY_RESTORE: usize = 2;
const ID_TRAY_RESTORE_CLEAR: usize = 3;
const ID_TRAY_EXIT: usize = 4;

/// [RUST-FULL] 一个网格显示项：按钮数据 + 已复制到本进程的图标 + 稳定的 tooltip 文本。
struct GridItem {
    btn: TrayButton,
    icon: HICON,      // 由 native::get_icon 复制，销毁责任在本结构
    tip: Vec<u16>,    // 悬停显示的完整名称，指针交给 tooltip 控件，需与控件同生命周期
}

/// [RUST-FULL] 规则管理对话框状态
struct RuleDlgState {
    main_hwnd: HWND,
    list: HWND,
}

struct AppState {
    hwnd: HWND,
    buttons: Vec<TrayButton>,
    grid: Vec<GridItem>,     // [RUST-FULL] 排序后的显示项，含图标
    rules: Vec<HideRule>,
    changed: Vec<TrayButton>,
    status: HWND,
    tooltip: HWND,           // [RUST-FULL] tooltip 控件
    rule_dialog: HWND,       // [RUST-FULL] 防止重复打开规则对话框
    startup_retries: usize,
    exit_requested: bool,
}

fn set_status(state: &AppState, text: &str) {
    unsafe {
        SetWindowTextW(state.status, wide(text).as_ptr());
    }
}

fn set_checked(hwnd: HWND, id: u16, checked: bool) {
    // id=0 表示直接对 hwnd（复选框自身）设置勾选状态
    unsafe {
        if id == 0 {
            SendMessageW(hwnd, BM_SETCHECK, if checked { BST_CHECKED } else { BST_UNCHECKED }, 0);
        } else {
            CheckDlgButton(hwnd, id as i32, if checked { 1 } else { 0 });
        }
    }
}

/// [RUST-FULL] 销毁当前网格持有的所有图标句柄，避免重复扫描时句柄泄漏。
fn clear_grid_icons(state: &mut AppState) {
    for item in state.grid.drain(..) {
        if item.icon != 0 {
            unsafe { DestroyIcon(item.icon) };
        }
    }
}

/// [RUST-FULL] 重建 tooltip：销毁旧控件、用当前 grid 的完整名称重新注册工具。
fn rebuild_tooltips(state: &mut AppState, instance: HINSTANCE) {
    unsafe {
        if state.tooltip != NULL {
            DestroyWindow(state.tooltip);
            state.tooltip = NULL;
        }
        // tooltip 属于 comctl32 控件类，必须先初始化。
        let icce = INITCOMMONCONTROLSEX {
            dw_size: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
            dw_icc: ICC_TAB_CLASSES | ICC_STANDARD_CLASSES,
        };
        InitCommonControlsEx(&icce);

        let cls = wide("tooltips_class32");
        let tip_hwnd = CreateWindowExW(
            0x00000008, // WS_EX_TOPMOST
            cls.as_ptr(),
            ptr::null(),
            TTS_NOPREFIX | TTS_ALWAYSTIP,
            0, 0, 0, 0,
            state.hwnd, 0, instance, ptr::null(),
        );
        if tip_hwnd == NULL {
            return;
        }
        state.tooltip = tip_hwnd;
        for (i, item) in state.grid.iter().enumerate() {
            let mut ti = TOOLINFOW::default();
            ti.cb_size = std::mem::size_of::<TOOLINFOW>() as u32;
            ti.u_flags = TTF_SUBCLASS;
            ti.hwnd = state.hwnd;
            ti.u_id = (ID_GRID_BASE as usize) + i;
            ti.lp_str_text = item.tip.as_ptr();
            SendMessageW(tip_hwnd, TTM_ADDTOOLW, 0, &mut ti as *mut _ as LPARAM);
        }
        SendMessageW(tip_hwnd, TTM_SETMAXTIPWIDTH, 0, 320);
    }
}

fn rebuild_grid(state: &mut AppState, _instance: HINSTANCE) {
    // [FIX-ICON] 不再创建 BS_OWNERDRAW 子按钮：该机制在本环境不会向父窗口发送
    // WM_DRAWITEM，导致网格永远空白。改为把网格数据存入 state.grid，由主窗口
    // 在 WM_PAINT 里统一自绘（见 paint_grid），点击用坐标命中检测（见 wnd_proc）。
    clear_grid_icons(state);

    let mut sorted: Vec<TrayButton> = state.buttons.clone();
    sorted.sort_by(|a, b| a.area.cmp(&b.area).then(a.display_text().cmp(&b.display_text())));

    for btn in sorted.into_iter() {
        if state.grid.len() >= (ID_GRID_MAX - ID_GRID_BASE) as usize {
            break;
        }
        // [RUST-FULL] 取图标副本（只读/复制），失败时 icon=0 由自绘逻辑画占位方块。
        let icon = native::get_icon(&btn);
        // [RUST-FULL] tooltip 文本：完整名称 + 区域 + 进程名
        let tip_text = if btn.process_name.is_empty() {
            format!("{}\n区域：{}", btn.display_text(), btn.area)
        } else {
            format!("{}\n区域：{}\n进程：{}", btn.display_text(), btn.area, btn.process_name)
        };
        let tip = wide(&tip_text);
        state.grid.push(GridItem { btn, icon, tip });
    }
    // [FIX-ICON] 触发主窗口重绘，paint_grid 会把图标/文字画出来。
    unsafe {
        InvalidateRect(state.hwnd, ptr::null(), TRUE);
        UpdateWindow(state.hwnd);
    }
}

/// [FIX-ICON] 网格格子尺寸与布局（ WM_PAINT 自绘 + 点击命中共用）。
const CELL_W: i32 = 98;
const CELL_H: i32 = 52;
const CELL_GAP_X: i32 = 104;
const CELL_GAP_Y: i32 = 56;
const GRID_X: i32 = 12;
const GRID_Y: i32 = 56;
const GRID_COLS: i32 = 7;

/// 由格子索引算屏幕（客户区）矩形。
fn cell_rect(index: usize) -> RECT {
    let row = (index as i32) / GRID_COLS;
    let col = (index as i32) % GRID_COLS;
    let x = GRID_X + col * CELL_GAP_X;
    let y = GRID_Y + row * CELL_GAP_Y;
    RECT { left: x, top: y, right: x + CELL_W, bottom: y + CELL_H }
}

/// [FIX-ICON] 在主窗口 WM_PAINT 里直接绘制整个图标网格：图标 + 勾选态 + 名称。
/// 完全自控，不依赖 BS_OWNERDRAW 子按钮的 WM_DRAWITEM 通知。
unsafe fn paint_grid(state: &AppState, hdc: HDC) {
    SetBkMode(hdc, TRANSPARENT);
    for (index, item) in state.grid.iter().enumerate() {
        let rc = cell_rect(index);
        let hidden = item.btn.is_hidden;
        let mark = if hidden { "[ ] " } else { "[x] " };

        // 格子背景（浅色边框区分各格）
        let bg = RECT { left: rc.left, top: rc.top, right: rc.right, bottom: rc.bottom };
        FillRect(hdc, &bg, GetSysColorBrush(COLOR_WINDOW as i32));
        let border = CreateSolidBrush(0x00D0D0D0);
        FrameRect(hdc, &bg, border);
        let _ = DeleteObject(border as isize);

        SetTextColor(hdc, if hidden { GetSysColor(COLOR_GRAYTEXT) } else { GetSysColor(COLOR_BTNTEXT) });

        // 图标 32x32
        if item.icon != 0 {
            DrawIconEx(hdc, rc.left + 2, rc.top + 2, item.icon, 32, 32, 0, 0, DI_NORMAL);
        } else {
            let ph = RECT { left: rc.left + 2, top: rc.top + 2, right: rc.left + 34, bottom: rc.top + 34 };
            FillRect(hdc, &ph, GetSysColorBrush(COLOR_GRAYTEXT));
        }

        // 名称（图标右侧，单行省略）
        let mut text_rect = RECT {
            left: rc.left + 36, top: rc.top + 2, right: rc.right - 2, bottom: rc.bottom - 2,
        };
        let caption = format!("{}{}", mark, item.btn.display_text());
        let cap = wide(&caption);
        DrawTextW(hdc, cap.as_ptr(), -1, &mut text_rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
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
    if index < 0 || index as usize >= state.grid.len() {
        return;
    }
    let btn = state.grid[index as usize].btn.clone();
    if btn.text.trim().is_empty() {
        set_status(state, "这个按钮没有可匹配的名称，已安全跳过。");
        return;
    }
    let now_hidden = state.changed.iter().any(|b| b.stable_key() == btn.stable_key());

    if !now_hidden {
        // [RUST-FULL] 修正原 bug：真正提供 是/否/取消 三选
        let msg = wide(
            "是 = 隐藏并保存为规则（重启后自动隐藏）\n否 = 仅本次临时隐藏\n取消 = 不隐藏",
        );
        let ret = MessageBoxW(
            state.hwnd,
            msg.as_ptr(),
            wide("确认隐藏").as_ptr(),
            MB_YESNOCANCEL | MB_ICONINFORMATION,
        );
        if ret == IDCANCEL {
            return;
        }
        let save_rule = ret == IDYES;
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
            let status = if save_rule {
                format!("已隐藏并保存规则（共 {} 条）。", state.rules.len())
            } else {
                "已临时隐藏（未写入规则，重启后不保留）。".to_string()
            };
            set_status(state, &status);
        }
    } else {
        if native::set_hidden(&btn, false) {
            state.changed.retain(|b| b.stable_key() != btn.stable_key());
            let _ = rescan(state, instance);
            set_status(state, "已恢复该图标（规则仍保留）。");
        }
    }
}

// ==================== [RUST-FULL] 规则管理对话框 ====================

unsafe fn fill_rule_list(state: &RuleDlgState) {
    SendMessageW(state.list, LB_RESETCONTENT, 0, 0);
    let rules = rules::load_rules();
    for r in &rules {
        let label = if r.process_name.is_empty() {
            format!("{} [{}]", r.text, r.area)
        } else {
            format!("{} [{}] ({})", r.text, r.area, r.process_name)
        };
        let w = wide(&label);
        SendMessageW(state.list, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
    }
}

unsafe extern "system" fn rule_dlg_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    _lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam as u16) & 0xffff;
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RuleDlgState;
            if ptr.is_null() {
                return 0;
            }
            let dlg = &*ptr;
            match id {
                ID_RULE_DELETE => {
                    let cur = SendMessageW(dlg.list, LB_GETCURSEL, 0, 0);
                    if cur >= 0 {
                        let mut rules = rules::load_rules();
                        let idx = cur as usize;
                        if idx < rules.len() {
                            let _removed = rules.remove(idx);
                            let _ = rules::save_rules(&rules);
                            SendMessageW(dlg.list, LB_DELETESTRING, cur as WPARAM, 0);
                        }
                    }
                }
                ID_RULE_CLEAR => {
                    let count = SendMessageW(dlg.list, LB_GETCOUNT, 0, 0);
                    if count > 0 {
                        let ret = MessageBoxW(
                            hwnd,
                            wide("确定清空全部隐藏规则吗？\n当前已隐藏的图标不会自动恢复。").as_ptr(),
                            wide("清空规则").as_ptr(),
                            MB_YESNO | MB_ICONQUESTION,
                        );
                        if ret == IDYES {
                            let _ = rules::save_rules(&[]);
                            SendMessageW(dlg.list, LB_RESETCONTENT, 0, 0);
                        }
                    }
                }
                ID_RULE_CLOSE => {
                    DestroyWindow(hwnd);
                }
                _ => {}
            }
            return 0;
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            return 0;
        }
        WM_DESTROY => {
            // [RUST-FULL] 通知主窗口重新扫描，刷新规则星标与勾选态
            let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RuleDlgState;
            if !ptr.is_null() {
                let dlg = &*ptr;
                PostMessageW(dlg.main_hwnd, WM_COMMAND, ID_SCAN as WPARAM, 0);
                // [RUST-FULL] 不在此处释放 Box：WM_DESTROY 可能被重复投递，
                // 释放会导致 double-free；对话框状态体量极小，随进程退出回收。
            }
            return 0;
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wparam, _lparam)
}

unsafe fn show_rule_manager(state: &mut AppState, instance: HINSTANCE) {
    if state.rule_dialog != NULL && IsWindow(state.rule_dialog) != FALSE {
        SetForegroundWindow(state.rule_dialog);
        return;
    }
    let class_name = wide("TrayIconHiderRuleDlgClass");
    // 注册一次即可（重复注册会失败，忽略即可）
    let wc = WNDCLASSEXW {
        cb_size: std::mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfn_wnd_proc: Some(rule_dlg_proc),
        cb_cls_extra: 0,
        cb_wnd_extra: 0,
        h_instance: instance,
        h_icon: LoadIconW(0, IDI_APPLICATION),
        h_cursor: LoadCursorW(0, IDC_ARROW),
        hbr_background: CreateSolidBrush(GetSysColor(COLOR_WINDOW as i32)),
        lpsz_menu_name: ptr::null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: LoadIconW(0, IDI_APPLICATION),
    };
    RegisterClassExW(&wc);

    let dlg = CreateWindowExW(
        0x00000004, // WS_EX_DLGMODALFRAME
        class_name.as_ptr(),
        wide("隐藏规则管理").as_ptr(),
        0x00C40000 | WS_VISIBLE, // WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE
        180, 140, 520, 360,
        NULL, 0, instance, ptr::null(),
    );
    if dlg == NULL {
        return;
    }
    state.rule_dialog = dlg;

    let list = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        wide("LISTBOX").as_ptr(),
        ptr::null(),
        WS_VISIBLE | WS_CHILD | LBS_STANDARD,
        12, 12, 496, 250,
        dlg, ID_RULE_LIST as HMENU, instance, ptr::null(),
    );
    let btn_y = 274;
    CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("删除选中").as_ptr(),
        WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON, 12, btn_y, 100, 28, dlg,
        ID_RULE_DELETE as HMENU, instance, ptr::null());
    CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("清空全部").as_ptr(),
        WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON, 120, btn_y, 100, 28, dlg,
        ID_RULE_CLEAR as HMENU, instance, ptr::null());
    CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("关闭").as_ptr(),
        WS_VISIBLE | WS_CHILD | BS_DEFPUSHBUTTON, 228, btn_y, 80, 28, dlg,
        ID_RULE_CLOSE as HMENU, instance, ptr::null());
    let status = CreateWindowExW(0, wide("STATIC").as_ptr(), ptr::null(),
        WS_VISIBLE | WS_CHILD | SS_LEFT, 12, 308, 496, 24, dlg,
        ID_STATUS as HMENU, instance, ptr::null());
    let _ = status;

    let dlg_state = Box::new(RuleDlgState { main_hwnd: state.hwnd, list });
    SetWindowLongPtrW(dlg, GWLP_USERDATA, Box::into_raw(dlg_state) as isize);
    fill_rule_list(&*(GetWindowLongPtrW(dlg, GWLP_USERDATA) as *const RuleDlgState));
    SetForegroundWindow(dlg);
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
                    show_rule_manager(state, instance);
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
        // [FIX-ICON] 主窗口自绘图标网格（不再依赖 BS_OWNERDRAW 子按钮）。
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = BeginPaint(hwnd, &mut ps);
            paint_grid(state, hdc);
            EndPaint(hwnd, &ps);
            return 0;
        }
        WM_ERASEBKGND => {
            // 我们自己画背景，避免系统擦除导致闪烁。
            return 1;
        }
        // [FIX-ICON] 坐标命中检测：点击某个格子切换其隐藏状态。
        WM_LBUTTONDOWN => {
            let x = (lparam as u32 & 0xffff) as i16 as i32;
            let y = ((lparam >> 16) as u32 & 0xffff) as i16 as i32;
            let col = (x - GRID_X) / CELL_GAP_X;
            let row = (y - GRID_Y) / CELL_GAP_Y;
            if col >= 0 && col < GRID_COLS && row >= 0 {
                let index = (row * GRID_COLS + col) as usize;
                let in_x = (x - GRID_X) - col * CELL_GAP_X;
                let in_y = (y - GRID_Y) - row * CELL_GAP_Y;
                if index < state.grid.len() && in_x >= 0 && in_x < CELL_W && in_y >= 0 && in_y < CELL_H {
                    let id = ID_GRID_BASE + index as u16;
                    let instance = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as HINSTANCE;
                    toggle_grid_item(state, id, instance);
                }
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
            clear_grid_icons(state);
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
        hbr_background: unsafe { CreateSolidBrush(GetSysColor(COLOR_WINDOW as i32)) },
        lpsz_menu_name: ptr::null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: unsafe { LoadIconW(instance, IDI_APPLICATION) },
    };
    unsafe { RegisterClassExW(&wc) };

    let mut state = AppState {
        hwnd: NULL,
        buttons: Vec::new(),
        grid: Vec::new(),
        rules: rules::load_rules(),
        changed: Vec::new(),
        status: NULL,
        tooltip: NULL,
        rule_dialog: NULL,
        startup_retries: 0,
        exit_requested: false,
    };

    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_OVERLAPPEDWINDOW,
            class_name.as_ptr(),
            wide("TrayIconHider-Rules (Rust)").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            100, 100, 780, 560,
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
            WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX, 336, 12, 150, 30, hwnd,
            ID_AUTOSTART as HMENU, instance, ptr::null());
        set_checked(hwnd, ID_AUTOSTART, autostart::shortcut_exists());
        state.status = CreateWindowExW(0, wide("STATIC").as_ptr(),
            wide("点击“扫描图标”开始；悬停图标查看完整名称。").as_ptr(),
            WS_VISIBLE | WS_CHILD | SS_LEFT, 0, 528, 780, 28, hwnd,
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
