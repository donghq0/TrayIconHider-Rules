//! 原生 Win32 UI —— 与 C# 版同风格：按钮行 + 图标网格（真实图标 + 勾选态）+ 状态栏 + 托盘菜单。
//! [RUST-FULL] 本次补齐：真实图标自绘、悬停 tooltip、三选确认、规则管理对话框。

use crate::autostart;
use crate::native::{self, TrayButton};
use crate::rules::{self, HideRule};
use crate::win32::*;
use std::collections::{HashMap, HashSet};
use std::ptr;

const ID_SCAN: u16 = 1001;
const ID_RESTORE: u16 = 1002;
const ID_RULES: u16 = 1003;
const ID_AUTOSTART: u16 = 1004;
const ID_STATUS: u16 = 1005;
// [C-PARITY] 与 C# 主窗口一一对应的新增控件
const ID_KEEP_HIDDEN: u16 = 1006;
const ID_EXIT_AFTER_HIDE: u16 = 1007;
const ID_RESTART: u16 = 1008;
const ID_RESTART_ON_EXIT: u16 = 1009;
const ID_HINT: u16 = 1010;
const ID_GRID_BASE: u16 = 2000;
const ID_GRID_MAX: u16 = 2400;
const ID_TRAY_ICON: u32 = 3001;

// [MANUAL-RESTART] 后台线程重启完成后回主线程更新 UI。
const WM_RESTART_DONE: u32 = 0x0400 + 2;
// [AUTO-EXIT] 完成隐藏后回到主线程真正退出。
const WM_AUTO_EXIT: u32 = 0x0400 + 3;

// [RUST-FULL] 规则管理对话框控件 ID
const ID_RULE_LIST: u16 = 5000;
const ID_RULE_DELETE: u16 = 5001;
const ID_RULE_CLEAR: u16 = 5002;
const ID_RULE_CLOSE: u16 = 5003;

const TIMER_STARTUP: usize = 4001;
const TIMER_REAPPLY: usize = 4002;
/// [LAYOUT-FIX] 监听展开区开/关状态切换的轮询定时器。
const TIMER_OVERFLOW: usize = 4003;

const ID_TRAY_OPEN: usize = 1;
const ID_TRAY_RESTORE: usize = 2;
const ID_TRAY_RESTORE_CLEAR: usize = 3;
const ID_TRAY_EXIT: usize = 4;

/// [RUST-FULL] 一个网格显示项：按钮数据 + 已复制到本进程的图标 + 稳定的 tooltip 文本。
struct GridItem {
    btn: TrayButton,
    icon: HICON,      // 由 native::get_icon 复制，销毁责任在本结构
    tip: Vec<u16>,    // 悬停显示的完整名称，指针交给 tooltip 控件，需与控件同生命周期
    /// [C-PARITY] 图标下方显示的短名称（GHelper 这类动态长文本改显示进程名）。
    label: String,
    /// [C-PARITY] 与 C# 一致：无名称或本工具自身图标不可点击。
    enabled: bool,
    /// [RULE-GRID] 该图标由哪条规则控制；有值时点击=删除规则并恢复图标。
    rule_key: Option<String>,
}

/// [RUST-FULL] 规则管理对话框状态
struct RuleDlgState {
    main_hwnd: HWND,
    list: HWND,
    /// [RULE-DLG] 列表项与规则的对应关系（LISTBOX 会排序，不能用索引直接当规则下标）。
    keys: Vec<String>,
}

struct AppState {
    hwnd: HWND,
    buttons: Vec<TrayButton>,
    grid: Vec<GridItem>,     // [RUST-FULL] 排序后的显示项，含图标
    /// [RULE-GRID] 扫描时缓存的图标副本：按钮被删除后仍能用它显示规则项。
    icon_cache: HashMap<String, HICON>,
    rules: Vec<HideRule>,
    changed: Vec<TrayButton>,
    /// [DEL-FIX] 已从展开区删除的按钮（只能靠重启资源管理器恢复）。
    deleted: Vec<TrayButton>,
    status: HWND,
    hint: HWND,              // [C-PARITY] 底部“退出时如何处理”提示
    restore_button: HWND,    // [C-PARITY] 有可恢复项时才启用
    restart_button: HWND,    // [MANUAL-RESTART] 手动重启 explorer 按钮
    tooltip: HWND,           // [RUST-FULL] tooltip 控件
    rule_dialog: HWND,       // [RUST-FULL] 防止重复打开规则对话框
    startup_retries: usize,
    exit_requested: bool,
    // [C-PARITY] 与 C# AppSettings / 复选框一一对应的运行时状态
    keep_hidden: bool,
    exit_after_hide: bool,
    restart_on_exit: bool,
    auto_exit_pending: bool,
    /// [DPI] CreateWindowEx 坐标折算比例，WM_SIZE 重新定位子控件时复用。
    dpi_scale: f64,
    /// [LAYOUT-FIX] 展开区上一轮是否可见，用于检测「刚打开 / 刚关闭」的边沿。
    overflow_was_visible: bool,
    /// [DEL-FIX] 展开区打开期间是否还有待删除的规则（等它关闭再删，避免闪烁）。
    overflow_pending: bool,
}

fn set_status(state: &AppState, text: &str) {
    unsafe {
        SetWindowTextW(state.status, wide(text).as_ptr());
    }
}

/// [DPI] 子控件坐标按物理像素写死；顶层窗口在 DPI 感知模式下需按系统 DPI 补偿，
/// 否则 820×600 会被系统折算成 547×400，网格少两列。
fn window_dpi_scale() -> f64 {
    let dpi = unsafe { GetDpiForSystem() };
    if dpi == 0 { 1.0 } else { dpi as f64 / 96.0 }
}

fn px(v: i32, scale: f64) -> i32 {
    (v as f64 * scale).round() as i32
}

/// [ICON-FIX] 加载项目自带的 TrayIconHider.ico（原来用的是系统默认空白图标，
/// 所以托盘里看起来是透明的）。
///
/// 图标用 include_bytes! 编译进 exe，运行时释放到配置目录再从文件加载，
/// 这样分发时只需要一个 exe，不需要额外带 .ico 文件。
fn load_app_icon() -> HICON {
    const ICO_BYTES: &[u8] = include_bytes!("../../TrayIconHider.ico");
    let Some(dir) = std::env::var_os("APPDATA") else {
        return unsafe { LoadIconW(0, IDI_APPLICATION) };
    };
    let path = std::path::Path::new(&dir).join("TrayIconHider").join("app.ico");
    if std::fs::create_dir_all(path.parent().unwrap()).is_err() || std::fs::write(&path, ICO_BYTES).is_err() {
        return unsafe { LoadIconW(0, IDI_APPLICATION) };
    }
    let mut wide_path = path.to_string_lossy().encode_utf16().collect::<Vec<u16>>();
    wide_path.push(0);
    let icon = unsafe {
        LoadImageW(
            0,
            wide_path.as_ptr(),
            IMAGE_ICON,
            0, 0,
            LR_LOADFROMFILE,
        )
    };
    if icon == 0 {
        unsafe { LoadIconW(0, IDI_APPLICATION) }
    } else {
        icon as HICON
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

/// [C-PARITY] 与 C# DisplayNameFor 一致：动态硬件监控长文本改显示进程名，
/// Argus 这类短动态文本保留原文字。
fn display_name_for(btn: &TrayButton) -> String {
    let mut text = btn.display_text().replace(['\r', '\n'], " ");
    while text.contains("  ") {
        text = text.replace("  ", " ");
    }
    let trimmed = text.trim();
    let lower = trimmed.to_ascii_lowercase();
    let dynamic = trimmed.chars().count() > 30
        || lower.contains("gpu")
        || lower.contains("rpm")
        || trimmed.contains("风扇")
        || trimmed.contains("°C");
    if dynamic && !btn.process_name.trim().is_empty() {
        btn.process_name.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// [MANUAL-RESTART] 是否存在“只能靠重启 explorer 才能恢复”的展开区图标。
fn has_pending_deleted(state: &AppState) -> bool {
    !state.deleted.is_empty() || rules::has_stale_deleted_marker()
}

/// [C-PARITY] 只有存在可恢复项时“恢复本次隐藏”按钮才可用。
fn update_restore_button(state: &AppState) {
    if state.restore_button != NULL {
        unsafe {
            EnableWindow(
                state.restore_button,
                if !state.changed.is_empty() || has_pending_deleted(state) { TRUE } else { FALSE },
            );
        }
    }
}

/// [C-PARITY] 持久规则始终自动重应用；“保持重隐藏”只额外控制本次临时隐藏。
fn update_reapply_timer(hwnd: HWND, state: &AppState) {
    unsafe {
        KillTimer(hwnd, TIMER_REAPPLY);
        if !state.rules.is_empty() || state.keep_hidden {
            SetTimer(hwnd, TIMER_REAPPLY, 2500, None);
        }
    }
}

/// [C-PARITY] 成功隐藏/移除后按设置退出；自动退出不恢复图标、不重启资源管理器。
fn maybe_exit_after_hide(state: &mut AppState, hidden: i32, deleted: i32) {
    if !rules::load_settings().exit_after_hide || state.auto_exit_pending || hidden + deleted <= 0 {
        return;
    }
    state.auto_exit_pending = true;
    set_status(state, "隐藏完成，程序即将退出。");
    unsafe { PostMessageW(state.hwnd, WM_AUTO_EXIT, 0, 0) };
}

/// [AUTO-EXIT] 勾选前确认用户知道程序位置与恢复方法。
fn confirm_auto_exit_option() -> bool {
    let startup_info = if autostart::shortcut_exists() {
        format!("开机自启快捷方式：{}", autostart::shortcut_path_display())
    } else {
        "当前未启用开机自启；可从下面的路径重新打开。".to_string()
    };
    let message = format!(
        "启用后，每完成一次成功隐藏/移除，本程序会自动退出，不会留在托盘。\n\n\
         程序位置：\n{}\n{}\n\n\
         需要恢复图标时：\n\
         1. 从上述位置重新打开本程序，点击“重启资源管理器”；\n\
         2. 或自行重启资源管理器/电脑。\n\n\
         确定启用吗？",
        autostart::executable_path_display(),
        startup_info
    );
    unsafe {
        MessageBoxW(
            0,
            wide(&message).as_ptr(),
            wide("确认启用“完成隐藏后退出程序”").as_ptr(),
            MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
        ) == IDYES
    }
}

/// [MANUAL-RESTART] 手动重启成功后清掉“待恢复”记录；TaskbarCreated 也会清。
fn clear_deleted_records(state: &mut AppState) {
    state.deleted.clear();
    rules::clear_deleted_marker();
}

/// [MANUAL-RESTART] 唯一主动重启 explorer 的入口：必须由用户点击按钮触发。
unsafe fn manual_restart(state: &mut AppState) {
    let ret = MessageBoxW(
        state.hwnd,
        wide(
            "会强制结束并重启 explorer.exe：任务栏和桌面会闪一下，未保存的资源管理器窗口可能关闭。\n\n\
             用于恢复从托盘展开区移除的图标；其余规则会在任务栏重建后自动重新应用。\n\n\
             确定现在重启吗？",
        )
        .as_ptr(),
        wide("手动重启资源管理器").as_ptr(),
        MB_YESNO | MB_ICONWARNING | MB_DEFBUTTON2,
    );
    if ret != IDYES {
        return;
    }
    EnableWindow(state.restart_button, FALSE);
    set_status(state, "正在重启资源管理器，请稍候……");
    let hwnd = state.hwnd;
    std::thread::spawn(move || {
        let ok = native::restart_explorer();
        PostMessageW(hwnd, WM_RESTART_DONE, if ok { 1 } else { 0 }, 0);
    });
}

/// [RUST-FULL] 销毁当前网格持有的所有图标句柄，避免重复扫描时句柄泄漏。
fn clear_grid_icons(state: &mut AppState) {
    for item in state.grid.drain(..) {
        if item.icon != 0 {
            unsafe { DestroyIcon(item.icon) };
        }
    }
}

/// [RULE-GRID] 进程退出时释放缓存的图标句柄。
fn clear_icon_cache(state: &mut AppState) {
    for icon in state.icon_cache.values() {
        if *icon != 0 {
            unsafe { DestroyIcon(*icon) };
        }
    }
    state.icon_cache.clear();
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

fn rebuild_grid(state: &mut AppState, instance: HINSTANCE) {
    // [FIX-ICON] 主窗口自绘网格；[RULE-GRID] 规则控制的图标即使已从托盘删除也保留一格。
    clear_grid_icons(state);

    let mut sorted: Vec<TrayButton> = state.buttons.clone();
    sorted.sort_by(|a, b| a.area.cmp(&b.area).then(a.display_text().cmp(&b.display_text())));

    let mut keep: HashSet<String> = HashSet::new();

    for btn in sorted.into_iter() {
        if state.grid.len() >= (ID_GRID_MAX - ID_GRID_BASE) as usize {
            break;
        }
        let key = btn.stable_key();
        keep.insert(key.clone());

        // [RULE-GRID] 扫描时留一份图标副本，按钮稍后被删除/隐藏也能在网格里显示。
        let icon = native::get_icon(&btn);
        if icon != 0 {
            let cached = unsafe { CopyIcon(icon) };
            if cached != 0 {
                if let Some(old) = state.icon_cache.insert(key.clone(), cached) {
                    unsafe { DestroyIcon(old) };
                }
            }
        }

        // [RULE-GRID] 展示层用宽松关联：动态文字变化后仍能认出是同一条规则，
        // 避免“规则格子 + 当前按钮格子”重复出现。
        let rule_index = state.rules.iter().position(|r| {
            r.matches(&btn.area, &btn.text, &btn.process_name) || loosely_related(r, &btn)
        });
        let rule_key = rule_index.map(|i| state.rules[i].dedup_key());
        if let Some(i) = rule_index {
            let rkey = state.rules[i].stable_key();
            keep.insert(rkey.clone());
            if icon != 0 {
                let cached = unsafe { CopyIcon(icon) };
                if cached != 0 {
                    if let Some(old) = state.icon_cache.insert(rkey, cached) {
                        unsafe { DestroyIcon(old) };
                    }
                }
            }
        }

        let mut tip_text = if btn.process_name.is_empty() {
            format!("{}\n区域：{}", btn.display_text(), btn.area)
        } else {
            format!("{}\n区域：{}\n进程：{}", btn.display_text(), btn.area, btn.process_name)
        };
        if rule_key.is_some() {
            tip_text.push_str("\n规则隐藏：点击可删除规则并恢复图标");
        }
        let label = display_name_for(&btn);
        let is_self = btn.text.trim() == "TrayIconHider-Rules (Rust)";
        let enabled = !btn.text.trim().is_empty() && !is_self;
        state.grid.push(GridItem { btn, icon, tip: wide(&tip_text), label, enabled, rule_key });
    }

    // [RULE-GRID] 已被规则移除、托盘里已经不存在的按钮：用规则信息补一个“幽灵格子”，
    // 图标优先用刚才缓存的副本，其次按规则里的进程名从 exe 提取。
    for rule in state.rules.clone() {
        if state.grid.len() >= (ID_GRID_MAX - ID_GRID_BASE) as usize {
            break;
        }
        if state.buttons.iter().any(|b| {
            rule.matches(&b.area, &b.text, &b.process_name) || loosely_related(&rule, b)
        }) {
            continue;
        }
        let key = rule.stable_key();
        keep.insert(key.clone());
        let mut icon = state.icon_cache.get(&key).copied()
            .filter(|h| *h != 0)
            .map(|h| unsafe { CopyIcon(h) })
            .unwrap_or(0);
        if icon == 0 {
            // [RULE-GRID] 没有进程名时，用规则文字的首词（如 NVIDIA）做前缀兜底。
            let hint = if rule.process_name.trim().is_empty() {
                rules::normalize_text(&rule.text)
                    .lines().next().unwrap_or("")
                    .split_whitespace().next().unwrap_or("")
                    .to_string()
            } else {
                rule.process_name.clone()
            };
            icon = native::icon_from_process_name(&hint);
        }
        let ghost = TrayButton {
            toolbar: NULL,
            command_id: 0,
            image_index: -1,
            data_pointer: 0,
            area: rule.area.clone(),
            text: rule.text.clone(),
            is_hidden: true,
            process_name: rule.process_name.clone(),
        };
        let mut tip_text = format!("规则隐藏：{}\n区域：{}", rule.text, rule.area);
        if !rule.process_name.is_empty() {
            tip_text.push_str(&format!("\n进程：{}", rule.process_name));
        }
        tip_text.push_str("\n点击可删除规则并恢复图标");
        let label = display_name_for(&ghost);
        state.grid.push(GridItem {
            btn: ghost,
            icon,
            tip: wide(&tip_text),
            label,
            enabled: true,
            rule_key: Some(rule.dedup_key()),
        });
    }

    // 只保留仍被按钮或规则引用的图标缓存，避免反复扫描累积句柄。
    let mut stale = Vec::new();
    state.icon_cache.retain(|k, v| {
        if keep.contains(k) { true } else { stale.push(*v); false }
    });
    for icon in stale {
        if icon != 0 {
            unsafe { DestroyIcon(icon) };
        }
    }

    rebuild_tooltips(state, instance);
    // [FIX-ICON] 触发主窗口重绘，paint_grid 会把图标/文字画出来。
    unsafe {
        InvalidateRect(state.hwnd, ptr::null(), TRUE);
        UpdateWindow(state.hwnd);
    }
}

/// [C-PARITY] 网格格子尺寸与布局（ WM_PAINT 自绘 + 点击命中共用）。
/// 与 C# 一致：图标在上、名称在下，规则项淡红底提示可点击删规则。
const CELL_W: i32 = 116;
const CELL_H: i32 = 84;
const CELL_GAP_X: i32 = 122;
const CELL_GAP_Y: i32 = 90;
const GRID_X: i32 = 12;
const GRID_Y: i32 = 92;
const GRID_COLS: i32 = 6;
const STATUS_H: i32 = 28;
const HINT_H: i32 = 24;

/// 由格子索引算屏幕（客户区）矩形。
fn cell_rect(index: usize) -> RECT {
    let row = (index as i32) / GRID_COLS;
    let col = (index as i32) % GRID_COLS;
    let x = GRID_X + col * CELL_GAP_X;
    let y = GRID_Y + row * CELL_GAP_Y;
    RECT { left: x, top: y, right: x + CELL_W, bottom: y + CELL_H }
}

/// 当前客户区高度下可见的网格行数（底部留给提示栏和状态栏）。
fn grid_visible_rows(client_height: i32) -> i32 {
    ((client_height - GRID_Y - HINT_H - STATUS_H - 4) / CELL_GAP_Y).max(0)
}

/// [FIX-ICON] 在主窗口 WM_PAINT 里直接绘制整个图标网格：图标在上、名称在下。
/// 完全自控，不依赖 BS_OWNERDRAW 子按钮的 WM_DRAWITEM 通知。
unsafe fn paint_grid(state: &AppState, hdc: HDC) {
    SetBkMode(hdc, TRANSPARENT);
    let mut client = RECT::default();
    if GetClientRect(state.hwnd, &mut client) == FALSE {
        return;
    }
    let visible = (grid_visible_rows(client.bottom).max(0) as usize) * (GRID_COLS as usize);
    for (index, item) in state.grid.iter().enumerate().take(visible) {
        let rc = cell_rect(index);
        let hidden = item.btn.is_hidden || item.rule_key.is_some();

        // 背景：规则项淡红、可见项淡蓝、隐藏项系统窗口色。
        let bg = if item.rule_key.is_some() {
            0x00E0E0FF
        } else if hidden {
            GetSysColor(COLOR_WINDOW as i32)
        } else {
            0x00FFEBDA
        };
        let brush = CreateSolidBrush(bg);
        FillRect(hdc, &rc, brush);
        let _ = DeleteObject(brush as isize);
        let border = CreateSolidBrush(if item.rule_key.is_some() { 0x00A0A0FF } else { 0x00D0D0D0 });
        FrameRect(hdc, &rc, border);
        let _ = DeleteObject(border as isize);

        // 左上角勾选态
        let mut check = RECT {
            left: rc.left + 6, top: rc.top + 6, right: rc.left + 18, bottom: rc.top + 18,
        };
        let cb_bg = CreateSolidBrush(GetSysColor(COLOR_WINDOW as i32));
        FillRect(hdc, &check, cb_bg);
        let _ = DeleteObject(cb_bg as isize);
        let cb_border = CreateSolidBrush(0x00808080);
        FrameRect(hdc, &check, cb_border);
        let _ = DeleteObject(cb_border as isize);
        if !hidden {
            let mark = wide("x");
            DrawTextW(hdc, mark.as_ptr(), -1, &mut check, DT_CENTER | DT_VCENTER | DT_NOPREFIX);
        }

        // 图标 32x32，水平居中
        if item.icon != 0 {
            DrawIconEx(
                hdc,
                rc.left + (CELL_W - 32) / 2,
                rc.top + 8,
                item.icon, 32, 32, 0, 0, DI_NORMAL,
            );
        } else {
            let ph = RECT {
                left: rc.left + (CELL_W - 32) / 2,
                top: rc.top + 8,
                right: rc.left + (CELL_W - 32) / 2 + 32,
                bottom: rc.top + 40,
            };
            FillRect(hdc, &ph, GetSysColorBrush(COLOR_GRAYTEXT as i32));
        }

        // 图标下方名称，最多两行
        let mut text_rect = RECT {
            left: rc.left + 4, top: rc.top + 44, right: rc.right - 4, bottom: rc.bottom - 4,
        };
        SetTextColor(
            hdc,
            if hidden || !item.enabled {
                GetSysColor(COLOR_GRAYTEXT)
            } else {
                GetSysColor(COLOR_BTNTEXT)
            },
        );
        let cap = wide(&item.label);
        DrawTextW(
            hdc, cap.as_ptr(), -1, &mut text_rect,
            DT_CENTER | DT_WORDBREAK | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
    }
}

/// [MATCH-FIX] 按钮是否被任意一条规则命中（进程名优先 + 数字归一化）。
fn matches_rules(rules: &[HideRule], btn: &TrayButton) -> bool {
    rules.iter().any(|r| r.matches(&btn.area, &btn.text, &btn.process_name))
}

/// [RULE-GRID] 仅用于“网格展示”的宽松关联：进程名相同、或首词/文本包含关系即可。
/// 真正的隐藏/恢复仍用严格的 HideRule::matches，避免误隐藏别的图标。
fn loosely_related(rule: &HideRule, btn: &TrayButton) -> bool {
    if rule.area != btn.area {
        return false;
    }
    let rp = rule.process_name.trim();
    let bp = btn.process_name.trim();
    if !rp.is_empty() && !bp.is_empty() && rp.eq_ignore_ascii_case(bp) {
        return true;
    }
    let rt = rules::normalize_text(&rule.text).to_lowercase();
    let bt = rules::normalize_text(&btn.text).to_lowercase();
    if rt.is_empty() || bt.is_empty() {
        return false;
    }
    let r_first = rt.lines().next().unwrap_or("").split_whitespace().next().unwrap_or("");
    let b_first = bt.lines().next().unwrap_or("").split_whitespace().next().unwrap_or("");
    if !r_first.is_empty() && r_first == b_first {
        return true;
    }
    rt.contains(&bt) || bt.contains(&rt)
}

/// [LAYOUT-FIX] 应用规则。
///
/// 任务栏区的按钮随时可以隐藏；展开区的按钮**只在展开区打开时**隐藏。
/// [DEL-FIX] 应用规则。
///
/// - 任务栏按钮：仍然只设隐藏位（可逆，一行还原）。
/// - 展开区按钮：**从工具栏删除**。隐藏位会让 Explorer 下次打开展开区时按「可见数量」
///   重算网格，实测 9 个隐藏 5 个会变成 4 行 × 1 列的竖条；删除后 Explorer 按剩余数量
///   计算，排版与自然状态完全一致（实测 4 个 → 2 行 × 2 列），且不会留空白。
///   删除只在展开区**关闭**时进行，用户看不到任何过程，因此不闪烁。
///
/// 返回 (已隐藏数, 已删除数, 因展开区打开而推迟的规则数)。
fn apply_rules(state: &mut AppState) -> (i32, i32, i32) {
    let mut hidden = 0;
    let mut deleted = 0;
    let mut deferred = 0;
    let overflow_open = native::overflow_visible();
    let rules = state.rules.clone();
    let buttons = state.buttons.clone();
    for btn in buttons {
        if btn.is_hidden || !matches_rules(&rules, &btn) {
            continue;
        }
        if native::is_overflow_button(&btn) {
            if overflow_open {
                // 展开区开着：删按钮会被用户看到过程（闪烁），等它关闭再删。
                deferred += 1;
                continue;
            }
            if native::delete_button(&btn) {
                if !state.deleted.iter().any(|b| b.stable_key() == btn.stable_key()) {
                    state.deleted.push(btn.clone());
                }
                rules::mark_deleted();
                deleted += 1;
            }
            continue;
        }
        if native::set_hidden(&btn, true) {
            if !state.changed.iter().any(|b| b.stable_key() == btn.stable_key()) {
                state.changed.push(btn.clone());
            }
            hidden += 1;
        }
    }
    state.overflow_pending = deferred > 0;
    (hidden, deleted, deferred)
}

/// [MANUAL-RESTART] 展开区删除项无法原样插回；恢复入口只有主窗口“重启资源管理器”按钮，
/// 或退出时显式勾选的“退出时重启资源管理器”。任何自动路径都不得重启 explorer。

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
    // [C-PARITY] 展开区删除项不在这里恢复；保留 marker，提示用户点手动按钮。
    update_reapply_timer(state.hwnd, state);
    update_restore_button(state);
    restored
}

fn rescan(state: &mut AppState, instance: HINSTANCE) -> Result<(), String> {
    // [RULE-GRID] 规则管理对话框可能直接改了 rules.json，这里同步回内存，
    // 否则网格里的“规则项”会显示已经删掉的规则。
    state.rules = rules::load_rules();
    state.buttons = native::enumerate()?;
    rebuild_grid(state, instance);
    Ok(())
}

unsafe fn toggle_grid_item(state: &mut AppState, id: u16, instance: HINSTANCE) {
    let index = id as i32 - ID_GRID_BASE as i32;
    if index < 0 || index as usize >= state.grid.len() {
        return;
    }
    let (btn, rule_key) = {
        let item = &state.grid[index as usize];
        (item.btn.clone(), item.rule_key.clone())
    };
    // [MATCH-FIX] 有进程名也可以匹配，不再要求必须有提示文字。
    if btn.text.trim().is_empty() && btn.process_name.trim().is_empty() {
        set_status(state, "这个按钮既没有名称也查不到所属进程，已安全跳过。");
        return;
    }

    // [RULE-GRID] 规则项：点击 = 删除规则。展开区删除项只提示手动重启，绝不自动重启。
    if let Some(key) = rule_key {
        let is_overflow = native::is_overflow_button(&btn);
        let need_restart = is_overflow && has_pending_deleted(state);
        let msg = if need_restart {
            wide(
                "该图标已被规则从展开区移除。\n\n\
                 是 = 删除这条规则；随后点击“重启资源管理器”恢复展开区图标\n\
                 否 = 不做改动",
            )
        } else {
            wide("该图标由规则隐藏。\n\n是 = 删除这条规则并恢复显示\n否 = 不做改动")
        };
        let ret = MessageBoxW(
            state.hwnd,
            msg.as_ptr(),
            wide("移除这条规则").as_ptr(),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        );
        if ret != IDYES {
            return;
        }
        let removed = state.rules.iter().find(|r| r.dedup_key() == key).cloned();
        state.rules.retain(|r| r.dedup_key() != key);
        let _ = rules::save_rules(&state.rules);
        if let Some(rule) = removed {
            state.changed.retain(|b| b.stable_key() != rule.stable_key() && !loosely_related(&rule, b));
        }

        if !need_restart && btn.toolbar != NULL {
            let _ = native::set_hidden(&btn, false);
        }
        update_reapply_timer(state.hwnd, state);
        update_restore_button(state);
        let _ = rescan(state, instance);
        let status = if need_restart {
            format!(
                "已删除规则（剩余 {} 条）；请点击“重启资源管理器”恢复展开区图标。",
                state.rules.len()
            )
        } else {
            format!("已删除该图标的规则并恢复显示（剩余 {} 条）。", state.rules.len())
        };
        set_status(state, &status);
        return;
    }

    let now_hidden = btn.is_hidden || state.changed.iter().any(|b| b.stable_key() == btn.stable_key());

    if !now_hidden {
        let is_overflow = native::is_overflow_button(&btn);
        // [DEL-FIX] 展开区按钮必须从工具栏删除，且只能在展开区关闭时删。
        if is_overflow && native::overflow_visible() {
            set_status(state, "请先关闭任务栏的「^ 展开区」，再移除其中的图标（否则会闪烁）。");
            return;
        }
        let msg = if is_overflow {
            wide(
                "展开区图标将从工具栏移除（这样排版才会紧凑自然）。\n\n\
                 是 = 移除并保存为规则（重启后自动移除）\n\
                 否 = 仅本次临时移除\n\
                 取消 = 不移除\n\n\
                 注意：恢复需点击主窗口“重启资源管理器”，或勾选“退出时重启资源管理器”（任务栏闪一下，约 3–5 秒）。",
            )
        } else {
            wide(
                "只会隐藏这个托盘按钮，不会结束所属进程。\n\n\
                 是 = 隐藏并保存为规则（重启后自动隐藏）\n\
                 否 = 本次临时隐藏（退出程序后不保留）\n\
                 取消 = 不隐藏",
            )
        };
        let ret = MessageBoxW(
            state.hwnd,
            msg.as_ptr(),
            wide(if is_overflow { "确认移除" } else { "确认隐藏" }).as_ptr(),
            MB_YESNOCANCEL | MB_ICONINFORMATION,
        );
        if ret == IDCANCEL {
            return;
        }
        let save_rule = ret == IDYES;
        let ok = if is_overflow {
            let done = native::delete_button(&btn);
            if done {
                if !state.deleted.iter().any(|b| b.stable_key() == btn.stable_key()) {
                    state.deleted.push(btn.clone());
                }
                rules::mark_deleted();
            }
            done
        } else {
            let done = native::set_hidden(&btn, true);
            if done && !state.changed.iter().any(|b| b.stable_key() == btn.stable_key()) {
                state.changed.push(btn.clone());
            }
            done
        };
        if ok {
            if save_rule && !state.rules.iter().any(|r| r.matches(&btn.area, &btn.text, &btn.process_name)) {
                state.rules.push(HideRule {
                    area: btn.area.clone(),
                    text: btn.text.clone(),
                    process_name: btn.process_name.clone(),
                });
            }
            let saved = rules::save_rules(&state.rules);
            update_reapply_timer(state.hwnd, state);
            let _ = rescan(state, instance);
            update_restore_button(state);
            let status = if !saved {
                "警告：规则文件保存失败，本次隐藏仍有效但重启后不会恢复。".to_string()
            } else if save_rule {
                format!("已{}并保存规则（共 {} 条）；所属进程仍在运行。", if is_overflow { "移除" } else { "隐藏" }, state.rules.len())
            } else {
                format!("已临时{}（未写入规则，重启后不保留）。", if is_overflow { "移除" } else { "隐藏" })
            };
            set_status(state, &status);
            maybe_exit_after_hide(state, if is_overflow { 0 } else { 1 }, if is_overflow { 1 } else { 0 });
        }
    } else if native::set_hidden(&btn, false) {
        state.changed.retain(|b| b.stable_key() != btn.stable_key());
        update_restore_button(state);
        let _ = rescan(state, instance);
        set_status(state, "已恢复；当前仍隐藏 0 个图标（规则仍保留）。");
    }
}

// ==================== [RUST-FULL] 规则管理对话框 ====================

unsafe fn fill_rule_list(state: &mut RuleDlgState) {
    SendMessageW(state.list, LB_RESETCONTENT, 0, 0);
    state.keys.clear();
    let rules = rules::load_rules();
    for r in &rules {
        let label = if r.process_name.trim().is_empty() {
            format!("{}｜{}", r.area, r.text)
        } else {
            format!("{}｜{}  [{}]", r.area, r.text, r.process_name)
        };
        let w = wide(&label);
        SendMessageW(state.list, LB_ADDSTRING, 0, w.as_ptr() as LPARAM);
        state.keys.push(r.dedup_key());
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
            let dlg = &mut *ptr;
            match id {
                ID_RULE_DELETE => {
                    // [RULE-DLG] LISTBOX 带 LBS_SORT，选中索引不能直接当下标；按 dedup_key 删除。
                    let cur = SendMessageW(dlg.list, LB_GETCURSEL, 0, 0);
                    if cur >= 0 && (cur as usize) < dlg.keys.len() {
                        let key = dlg.keys[cur as usize].clone();
                        let mut rules = rules::load_rules();
                        rules.retain(|r| r.dedup_key() != key);
                        let _ = rules::save_rules(&rules);
                        dlg.keys.remove(cur as usize);
                        SendMessageW(dlg.list, LB_DELETESTRING, cur as WPARAM, 0);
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
                            dlg.keys.clear();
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
        h_icon: load_app_icon(),
        h_cursor: LoadCursorW(0, IDC_ARROW),
        hbr_background: CreateSolidBrush(GetSysColor(COLOR_WINDOW as i32)),
        lpsz_menu_name: ptr::null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: load_app_icon(),
    };
    RegisterClassExW(&wc);

    let scale = state.dpi_scale;
    let dlg = CreateWindowExW(
        0x00000004, // WS_EX_DLGMODALFRAME
        class_name.as_ptr(),
        wide("隐藏规则管理").as_ptr(),
        0x00C40000 | WS_VISIBLE, // WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_VISIBLE
        px(180, scale), px(140, scale), px(560, scale), px(380, scale),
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
        px(12, scale), px(12, scale), px(536, scale), px(260, scale),
        dlg, ID_RULE_LIST as HMENU, instance, ptr::null(),
    );
    let btn_y = px(282, scale);
    CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("删除选中").as_ptr(),
        WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON,
        px(12, scale), btn_y, px(100, scale), px(28, scale), dlg,
        ID_RULE_DELETE as HMENU, instance, ptr::null());
    CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("清空全部").as_ptr(),
        WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON,
        px(120, scale), btn_y, px(100, scale), px(28, scale), dlg,
        ID_RULE_CLEAR as HMENU, instance, ptr::null());
    CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("关闭").as_ptr(),
        WS_VISIBLE | WS_CHILD | BS_DEFPUSHBUTTON,
        px(440, scale), btn_y, px(80, scale), px(28, scale), dlg,
        ID_RULE_CLOSE as HMENU, instance, ptr::null());
    let status = CreateWindowExW(0, wide("STATIC").as_ptr(), ptr::null(),
        WS_VISIBLE | WS_CHILD | SS_LEFT,
        px(12, scale), px(318, scale), px(536, scale), px(24, scale), dlg,
        ID_STATUS as HMENU, instance, ptr::null());
    let _ = status;

    let dlg_state = Box::new(RuleDlgState { main_hwnd: state.hwnd, list, keys: Vec::new() });
    SetWindowLongPtrW(dlg, GWLP_USERDATA, Box::into_raw(dlg_state) as isize);
    fill_rule_list(&mut *(GetWindowLongPtrW(dlg, GWLP_USERDATA) as *mut RuleDlgState));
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
            state.keep_hidden = false;
            set_checked(state.hwnd, ID_KEEP_HIDDEN, false);
            let n = restore_all(state, false);
            update_restore_button(state);
            set_status(state, &if has_pending_deleted(state) {
                format!("已恢复 {} 个按钮；展开区图标请点击“重启资源管理器”恢复。规则仍保留。", n)
            } else {
                format!("已恢复 {} 个按钮；规则仍保留。", n)
            });
        }
        ID_TRAY_RESTORE_CLEAR => {
            state.keep_hidden = false;
            set_checked(state.hwnd, ID_KEEP_HIDDEN, false);
            let n = restore_all(state, true);
            update_restore_button(state);
            set_status(state, &if has_pending_deleted(state) {
                format!("已恢复 {} 个按钮并清除全部规则；展开区图标请点击“重启资源管理器”恢复。", n)
            } else {
                format!("已恢复 {} 个按钮并清除全部规则。", n)
            });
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
                        let (hidden, deleted, deferred) = apply_rules(state);
                        let mut msg = format!(
                            "扫描完成：发现 {} 个按钮，隐藏 {} 个，从展开区移除 {} 个。",
                            state.buttons.len(), hidden, deleted
                        );
                        if state.rules.is_empty() && native::is_vertical_taskbar() {
                            msg.push_str(" 检测到任务栏停靠在屏幕侧边，Windows 会将托盘展开区竖向排列。");
                        }
                        if deferred > 0 {
                            msg.push_str(&format!("另有 {} 个展开区规则将在展开区关闭后生效。", deferred));
                        }
                        if has_pending_deleted(state) {
                            msg.push_str(" 如需恢复展开区图标，请点击“重启资源管理器”。");
                        }
                        set_status(state, &msg);
                        maybe_exit_after_hide(state, hidden, deleted);
                    }
                    Err(e) => set_status(state, &format!("扫描失败：{}", e)),
                },
                ID_RESTORE => {
                    state.keep_hidden = false;
                    set_checked(hwnd, ID_KEEP_HIDDEN, false);
                    let n = restore_all(state, false);
                    let _ = rescan(state, instance);
                    let msg = if has_pending_deleted(state) {
                        format!("已恢复 {} 个按钮；展开区图标请点击“重启资源管理器”恢复。规则仍保留。", n)
                    } else {
                        format!("已恢复 {} 个按钮；规则仍保留。", n)
                    };
                    set_status(state, &msg);
                    update_restore_button(state);
                }
                ID_KEEP_HIDDEN => {
                    state.keep_hidden = IsDlgButtonChecked(hwnd, ID_KEEP_HIDDEN as i32) != 0;
                    update_reapply_timer(hwnd, state);
                    set_status(state, if state.keep_hidden {
                        "已启用“图标重新出现时再次隐藏”；临时隐藏也会持续生效。"
                    } else {
                        "已关闭“图标重新出现时再次隐藏”；持久规则仍会自动重应用。"
                    });
                }
                ID_EXIT_AFTER_HIDE => {
                    let checked = IsDlgButtonChecked(hwnd, ID_EXIT_AFTER_HIDE as i32) != 0;
                    let previous = state.exit_after_hide;
                    if checked && !previous && !confirm_auto_exit_option() {
                        set_checked(hwnd, ID_EXIT_AFTER_HIDE, false);
                        return 0;
                    }
                    state.exit_after_hide = checked;
                    let mut settings = rules::load_settings();
                    settings.exit_after_hide = checked;
                    let _ = rules::save_settings(&settings);
                    set_status(state, if checked {
                        "已启用完成隐藏后退出；自动退出时不会恢复图标或重启资源管理器。"
                    } else {
                        "已关闭完成隐藏后退出；程序会保持运行。"
                    });
                }
                ID_RESTART => manual_restart(state),
                ID_RESTART_ON_EXIT => {
                    let checked = IsDlgButtonChecked(hwnd, ID_RESTART_ON_EXIT as i32) != 0;
                    state.restart_on_exit = checked;
                    let mut settings = rules::load_settings();
                    settings.restart_explorer_on_exit = checked;
                    let _ = rules::save_settings(&settings);
                    set_status(state, if checked {
                        "已启用退出时重启资源管理器（仅在有展开区图标待恢复时生效）。"
                    } else {
                        "已关闭退出时重启资源管理器；可随时点击“重启资源管理器”。"
                    });
                }
                ID_RULES => {
                    show_rule_manager(state, instance);
                }
                ID_AUTOSTART => {
                    let checked = IsDlgButtonChecked(hwnd, ID_AUTOSTART as i32) != 0;
                    match autostart::set_enabled(checked) {
                        Ok(()) => {
                            let msg = if checked {
                                format!("已开启开机自启（当前用户）：{}", autostart::shortcut_path_display())
                            } else {
                                "已关闭开机自启；启动文件夹中的快捷方式已移除。".to_string()
                            };
                            set_status(state, &msg);
                        }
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
            let mut client = RECT::default();
            let rows = if GetClientRect(hwnd, &mut client) != FALSE {
                grid_visible_rows(client.bottom)
            } else {
                0
            };
            if col >= 0 && col < GRID_COLS && row >= 0 && row < rows {
                let index = (row * GRID_COLS + col) as usize;
                let in_x = (x - GRID_X) - col * CELL_GAP_X;
                let in_y = (y - GRID_Y) - row * CELL_GAP_Y;
                if index < state.grid.len()
                    && state.grid[index].enabled
                    && in_x >= 0 && in_x < CELL_W && in_y >= 0 && in_y < CELL_H
                {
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
                            let (hidden, deleted, deferred) = apply_rules(state);
                            KillTimer(hwnd, TIMER_STARTUP);
                            let mut msg = format!(
                                "启动自动应用完成：隐藏 {} 个，从展开区移除 {} 个。",
                                hidden, deleted
                            );
                            if deferred > 0 {
                                msg.push_str(&format!("另有 {} 个待展开区关闭后生效。", deferred));
                            }
                            if has_pending_deleted(state) {
                                msg.push_str(" 如需恢复展开区图标，请点击“重启资源管理器”。");
                            }
                            set_status(state, &msg);
                            update_reapply_timer(hwnd, state);
                            update_restore_button(state);
                            maybe_exit_after_hide(state, hidden, deleted);
                        }
                        Err(e) => {
                            state.startup_retries += 1;
                            if state.startup_retries >= 10 {
                                KillTimer(hwnd, TIMER_STARTUP);
                                set_status(state, &format!(
                                    "启动自动应用失败（已重试 {} 次）：{}。请手动点击“扫描图标”。",
                                    state.startup_retries, e
                                ));
                            } else {
                                // [C-PARITY] 首次失败后改为 5 秒间隔重试。
                                KillTimer(hwnd, TIMER_STARTUP);
                                SetTimer(hwnd, TIMER_STARTUP, 5000, None);
                                set_status(state, &format!(
                                    "任务栏尚未就绪，{}/10 次重试中：{}",
                                    state.startup_retries, e
                                ));
                            }
                        }
                    }
                }
                TIMER_REAPPLY => {
                    if state.rules.is_empty() && !state.keep_hidden && state.changed.is_empty() {
                        return 0;
                    }
                    if let Ok(buttons) = native::enumerate() {
                        let mut hidden_count = 0;
                        let mut deleted_count = 0;
                        let overflow_open = native::overflow_visible();
                        let rules = state.rules.clone();
                        // [C-PARITY] 持久规则 + 临时隐藏键；keepHidden 控制临时隐藏是否重应用。
                        let mut keys: HashSet<String> = state.changed.iter().map(|b| b.stable_key()).collect();
                        for r in &rules {
                            keys.insert(r.stable_key());
                        }
                        for btn in buttons {
                            if btn.is_hidden
                                || !(keys.contains(&btn.stable_key())
                                    || rules.iter().any(|r| r.matches(&btn.area, &btn.text, &btn.process_name)))
                            {
                                continue;
                            }
                            if native::is_overflow_button(&btn) {
                                if overflow_open {
                                    state.overflow_pending = true;
                                    continue;
                                }
                                if native::delete_button(&btn) {
                                    if !state.deleted.iter().any(|b| b.stable_key() == btn.stable_key()) {
                                        state.deleted.push(btn);
                                    }
                                    rules::mark_deleted();
                                    deleted_count += 1;
                                }
                                continue;
                            }
                            if native::set_hidden(&btn, true) {
                                if !state.changed.iter().any(|b| b.stable_key() == btn.stable_key()) {
                                    state.changed.push(btn);
                                }
                                hidden_count += 1;
                            }
                        }
                        update_restore_button(state);
                        maybe_exit_after_hide(state, hidden_count, deleted_count);
                    }
                }
                // [DEL-FIX] 展开区「刚关闭」时补上被推迟的删除。
                TIMER_OVERFLOW => {
                    let visible = native::overflow_visible();
                    if !visible && state.overflow_was_visible && !state.rules.is_empty() {
                        let (hidden, deleted, _) = apply_rules(state);
                        if deleted > 0 {
                            set_status(state, &format!("展开区已关闭，按规则移除 {} 个图标。", deleted));
                        }
                        update_restore_button(state);
                        maybe_exit_after_hide(state, hidden, deleted);
                    }
                    state.overflow_was_visible = visible;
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
        // [MANUAL-RESTART] 后台重启线程回传结果，主线程恢复按钮并提示。
        WM_RESTART_DONE => {
            EnableWindow(state.restart_button, TRUE);
            let ok = wparam != 0;
            set_status(state, if ok {
                "资源管理器已重启；如有规则，程序会自动重新应用。"
            } else {
                "资源管理器重启可能未完成；请检查任务栏，必要时再点一次。"
            });
            return 0;
        }
        // [AUTO-EXIT] 成功隐藏后按设置退出；此时绝不还原图标或重启 explorer。
        WM_AUTO_EXIT => {
            state.exit_requested = true;
            DestroyWindow(hwnd);
            return 0;
        }
        // [TRAY-FIX] 资源管理器重启后托盘图标会丢失，必须重新注册。
        _ if msg == taskbar_created_message() => {
            let instance = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as HINSTANCE;
            add_tray_icon(hwnd, instance);
            state.overflow_was_visible = false;
            state.overflow_pending = !state.rules.is_empty();
            // 资源管理器重建后各程序已重新注册图标，之前的删除记录作废。
            clear_deleted_records(state);
            if let Ok(()) = rescan(state, instance) {
                let (hidden, deleted, deferred) = apply_rules(state);
                set_status(state, &format!(
                    "任务栏已重建：隐藏 {} 个，从展开区移除 {} 个（另有 {} 个待展开区关闭）。",
                    hidden, deleted, deferred
                ));
                update_reapply_timer(hwnd, state);
                update_restore_button(state);
                maybe_exit_after_hide(state, hidden, deleted);
            }
            return 0;
        }
        WM_SIZE => {
            let mut rect = RECT::default();
            GetClientRect(hwnd, &mut rect);
            // SetWindowPos 不再做 DPI 折算，GetClientRect 已是物理客户区尺寸。
            SetWindowPos(
                state.hint, 0, 0, rect.bottom - HINT_H - STATUS_H, rect.right, HINT_H, 0x0004,
            );
            SetWindowPos(
                state.status, 0, 0, rect.bottom - STATUS_H, rect.right, STATUS_H, 0x0004,
            );
            InvalidateRect(hwnd, ptr::null(), TRUE);
            return 0;
        }
        // [TRAY-FIX] 点窗口 × 只隐藏到托盘；托盘菜单「退出程序」才真正退出。
        WM_CLOSE => {
            ShowWindow(hwnd, SW_HIDE);
            set_status(state, "窗口已最小化到托盘；托盘右键 → 退出程序 才会真正退出。");
            return 0;
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_STARTUP);
            KillTimer(hwnd, TIMER_REAPPLY);
            KillTimer(hwnd, TIMER_OVERFLOW);
            let settings = rules::load_settings();
            let auto_exit = state.auto_exit_pending;
            if state.exit_requested && settings.restore_on_exit && !auto_exit {
                restore_all(state, false);
            }
            // [MANUAL-RESTART] 退出时只有显式勾选且有展开区删除项才重启一次；自动退出绝不重启。
            if state.exit_requested
                && settings.restart_explorer_on_exit
                && !auto_exit
                && has_pending_deleted(state)
                && native::restart_explorer()
            {
                clear_deleted_records(state);
            }
            clear_grid_icons(state);
            clear_icon_cache(state);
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

/// [TRAY-FIX] "TaskbarCreated" 注册消息：资源管理器重启时广播给所有顶层窗口。
fn taskbar_created_message() -> u32 {
    unsafe { RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()) }
}

/// [TRAY-FIX] 注册本工具自己的托盘图标（启动时与任务栏重建后共用）。
fn add_tray_icon(hwnd: HWND, _instance: HINSTANCE) {
    let mut nid = NOTIFYICONDATAW::default();
    nid.cb_size = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    nid.hwnd = hwnd;
    nid.u_id = ID_TRAY_ICON;
    nid.u_flags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
    nid.u_callback_message = WM_TRAY_USER;
    nid.h_icon = load_app_icon();
    let tip = wide("TrayIconHider-Rules (Rust)");
    nid.sz_tip[..tip.len().min(128)].copy_from_slice(&tip[..tip.len().min(128)]);
    unsafe { Shell_NotifyIconW(NIM_ADD, &mut nid) };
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
        h_icon: load_app_icon(),
        h_cursor: unsafe { LoadCursorW(0, IDC_ARROW) },
        hbr_background: unsafe { CreateSolidBrush(GetSysColor(COLOR_WINDOW as i32)) },
        lpsz_menu_name: ptr::null(),
        lpsz_class_name: class_name.as_ptr(),
        h_icon_sm: load_app_icon(),
    };
    unsafe { RegisterClassExW(&wc) };

    let settings = rules::load_settings();
    let loaded_rules = rules::load_rules();
    let mut state = AppState {
        hwnd: NULL,
        buttons: Vec::new(),
        grid: Vec::new(),
        icon_cache: std::collections::HashMap::new(),
        rules: loaded_rules.clone(),
        changed: Vec::new(),
        deleted: Vec::new(),
        status: NULL,
        hint: NULL,
        restore_button: NULL,
        restart_button: NULL,
        tooltip: NULL,
        rule_dialog: NULL,
        startup_retries: 0,
        exit_requested: false,
        // [C-PARITY] 有持久规则时默认勾选“图标重新出现时再次隐藏”。
        keep_hidden: !loaded_rules.is_empty(),
        exit_after_hide: settings.exit_after_hide,
        restart_on_exit: settings.restart_explorer_on_exit,
        auto_exit_pending: false,
        dpi_scale: 1.0,
        overflow_was_visible: false,
        overflow_pending: false,
    };

    let scale = window_dpi_scale();
    state.dpi_scale = scale;
    let (wx, wy) = ((100.0 * scale).round() as i32, (100.0 * scale).round() as i32);
    let (ww, wh) = ((820.0 * scale).round() as i32, (600.0 * scale).round() as i32);
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_OVERLAPPEDWINDOW,
            class_name.as_ptr(),
            wide("TrayIconHider-Rules (Rust)").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            wx, wy, ww, wh,
            NULL, 0, instance, ptr::null(),
        )
    };
    if hwnd == NULL {
        return Err("创建主窗口失败。".into());
    }
    state.hwnd = hwnd;
    unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, &mut state as *mut _ as isize) };

    // [C-PARITY] 两行控制条，与 C# 版按钮/复选框一一对应。
    // DPI 感知模式下 CreateWindowEx 的坐标会被系统按 96/DPI 折算，故统一乘 scale；
    // WM_PAINT 自绘网格使用物理像素，保持原常量不动。
    unsafe {
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("扫描图标").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_DEFPUSHBUTTON,
            px(12, scale), px(12, scale), px(90, scale), px(30, scale), hwnd,
            ID_SCAN as HMENU, instance, ptr::null());
        state.restore_button = CreateWindowExW(
            0, wide("BUTTON").as_ptr(), wide("恢复本次隐藏").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON,
            px(110, scale), px(12, scale), px(120, scale), px(30, scale), hwnd,
            ID_RESTORE as HMENU, instance, ptr::null(),
        );
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("图标重新出现时再次隐藏").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX,
            px(242, scale), px(12, scale), px(205, scale), px(30, scale), hwnd,
            ID_KEEP_HIDDEN as HMENU, instance, ptr::null());
        set_checked(hwnd, ID_KEEP_HIDDEN, state.keep_hidden);
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("完成隐藏后退出程序").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX,
            px(456, scale), px(12, scale), px(165, scale), px(30, scale), hwnd,
            ID_EXIT_AFTER_HIDE as HMENU, instance, ptr::null());
        set_checked(hwnd, ID_EXIT_AFTER_HIDE, state.exit_after_hide);

        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("管理规则").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON,
            px(12, scale), px(50, scale), px(90, scale), px(30, scale), hwnd,
            ID_RULES as HMENU, instance, ptr::null());
        state.restart_button = CreateWindowExW(
            0, wide("BUTTON").as_ptr(), wide("重启资源管理器").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_PUSHBUTTON,
            px(110, scale), px(50, scale), px(120, scale), px(30, scale), hwnd,
            ID_RESTART as HMENU, instance, ptr::null(),
        );
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("退出时重启资源管理器").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX,
            px(242, scale), px(50, scale), px(185, scale), px(30, scale), hwnd,
            ID_RESTART_ON_EXIT as HMENU, instance, ptr::null());
        set_checked(hwnd, ID_RESTART_ON_EXIT, state.restart_on_exit);
        CreateWindowExW(0, wide("BUTTON").as_ptr(), wide("开机自动启动（当前用户）").as_ptr(),
            WS_VISIBLE | WS_CHILD | BS_AUTOCHECKBOX,
            px(438, scale), px(50, scale), px(205, scale), px(30, scale), hwnd,
            ID_AUTOSTART as HMENU, instance, ptr::null());
        set_checked(hwnd, ID_AUTOSTART, autostart::shortcut_exists());

        let hint_text = if settings.restore_on_exit {
            "退出时：恢复本次隐藏（可在配置文件 settings.json 中修改）"
        } else {
            "退出时：保持隐藏（可在配置文件 settings.json 中修改）"
        };
        state.hint = CreateWindowExW(
            0, wide("STATIC").as_ptr(), wide(hint_text).as_ptr(),
            WS_VISIBLE | WS_CHILD | SS_LEFT,
            0, px(600 - HINT_H - STATUS_H, scale), px(820, scale), px(HINT_H, scale), hwnd,
            ID_HINT as HMENU, instance, ptr::null(),
        );
        state.status = CreateWindowExW(
            0, wide("STATIC").as_ptr(), ptr::null(),
            WS_VISIBLE | WS_CHILD | SS_LEFT,
            0, px(600 - STATUS_H, scale), px(820, scale), px(STATUS_H, scale), hwnd,
            ID_STATUS as HMENU, instance, ptr::null(),
        );
    }

    // 托盘图标
    add_tray_icon(hwnd, instance);

    // [MANUAL-RESTART] 过期 marker 只提示，不再自动重启 explorer。
    let stale = rules::has_stale_deleted_marker();
    let initial_status = if stale {
        "检测到上次有展开区图标被移除；如需恢复，请点击“重启资源管理器”。".to_string()
    } else if !state.rules.is_empty() {
        format!("已加载 {} 条规则，正在等待任务栏就绪后自动应用。", state.rules.len())
    } else {
        "首次使用请点击“扫描图标”；规则保存后会在启动时自动应用。".to_string()
    };
    set_status(&state, &initial_status);
    update_restore_button(&state);

    unsafe {
        // 创建子控件时状态栏/提示栏尚未定位，主动派发一次 WM_SIZE 完成布局。
        SendMessageW(hwnd, WM_SIZE, 0, 0);
        if !state.rules.is_empty() {
            SetTimer(hwnd, TIMER_STARTUP, 3000, None);
        }
        update_reapply_timer(hwnd, &state);
        // [LAYOUT-FIX] 轮询展开区开/关状态，120ms 足够跟上且开销可忽略。
        SetTimer(hwnd, TIMER_OVERFLOW, 120, None);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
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
