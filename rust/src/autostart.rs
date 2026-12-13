//! [RUST-FULL] 开机自启 —— 在当前用户“启动”文件夹创建 .lnk 快捷方式，
//! 与 C# 版行为完全一致（不再用 .cmd，避免登录时闪黑窗）。
//! 通过 COM IShellLinkW + IPersistFile 实现，等效于 C# 版的 WScript.Shell COM 调用；
//! 只写当前用户启动文件夹这一个 .lnk 文件，不写注册表、不创建服务/计划任务、不需要管理员。

use crate::win32::wide;
use std::ffi::c_void;
use std::path::{Path, PathBuf};

#[repr(C)]
#[derive(Clone, Copy)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const CLSID_SHELL_LINK: Guid = Guid {
    data1: 0x00021401, data2: 0x0000, data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_ISHELL_LINK_W: Guid = Guid {
    data1: 0x000214F9, data2: 0x0000, data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};
const IID_IPERSIST_FILE: Guid = Guid {
    data1: 0x0000010B, data2: 0x0000, data3: 0x0000,
    data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
};

const CLSCTX_INPROC_SERVER: u32 = 0x1;
const COINIT_APARTMENTTHREADED: u32 = 0x2;

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(pv_reserved: *const c_void, dw_co_init: u32) -> i32;
    fn CoCreateInstance(
        rclsid: *const Guid,
        p_outer: *const c_void,
        dw_cls_context: u32,
        riid: *const Guid,
        ppv: *mut *mut c_void,
    ) -> i32;
    fn CoUninitialize();
}

// COM vtable 函数签名（stdcall）
type QueryInterfaceFn = unsafe extern "system" fn(*mut c_void, *const Guid, *mut *mut c_void) -> i32;
type ReleaseFn = unsafe extern "system" fn(*mut c_void) -> u32;
type SetStringFn = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;

/// 从 COM 对象取 vtable 中第 index 个函数指针。
unsafe fn vfunc<T: Copy>(obj: *mut c_void, index: usize) -> T {
    let vtable = *(obj as *const *const *const c_void);
    std::mem::transmute_copy(&*vtable.add(index))
}

fn startup_dir() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("Microsoft")
            .join("Windows")
            .join("Start Menu")
            .join("Programs")
            .join("Startup"),
    )
}

fn shortcut_path() -> Option<PathBuf> {
    // [RUST-FULL] 与 C# 版同名；若之前用旧 .cmd 版开过自启，也一并识别为“已开启”。
    let lnk = startup_dir()?.join("TrayIconHider-Rules.lnk");
    if lnk.exists() {
        return Some(lnk);
    }
    let old_cmd = startup_dir()?.join("TrayIconHider-Rules.cmd");
    if old_cmd.exists() {
        return Some(old_cmd);
    }
    Some(lnk)
}

pub fn shortcut_exists() -> bool {
    shortcut_path().map(|p| p.exists()).unwrap_or(false)
}

/// [AUTO-EXIT] 确认弹窗里展示给用户的启动快捷方式完整路径。
pub fn shortcut_path_display() -> String {
    shortcut_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// [AUTO-EXIT] 当前 exe 的完整路径，用于确认弹窗告诉用户以后从哪里重新打开。
pub fn executable_path_display() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|_| "（无法取得程序路径）".to_string())
}

/// [RUST-FULL] 用 COM IShellLinkW 创建指向 exe 的 .lnk 快捷方式。
unsafe fn create_shortcut(path: &Path, exe: &Path) -> Result<(), String> {
    let hr_init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED);
    // S_OK/S_FALSE 表示本次调用拥有初始化引用，退出时需要 CoUninitialize。
    let owns_init = hr_init >= 0;

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let _com_guard = ComGuard(owns_init);

    let mut shell_link: *mut c_void = std::ptr::null_mut();
    let hr = CoCreateInstance(
        &CLSID_SHELL_LINK,
        std::ptr::null(),
        CLSCTX_INPROC_SERVER,
        &IID_ISHELL_LINK_W,
        &mut shell_link,
    );
    if hr < 0 || shell_link.is_null() {
        return Err(format!("创建 ShellLink 失败（HRESULT {:#x}）。", hr as u32));
    }
    struct LinkGuard(*mut c_void);
    impl Drop for LinkGuard {
        fn drop(&mut self) {
            if self.0.is_null() {
                return;
            }
            unsafe {
                let release: ReleaseFn = vfunc(self.0, 2); // IUnknown::Release
                release(self.0);
            }
        }
    }
    let _link_guard = LinkGuard(shell_link);

    let exe_w = wide(&exe.to_string_lossy());
    // IShellLinkW vtable：0..2=IUnknown，7=SetDescription，9=SetWorkingDirectory，20=SetPath
    let set_path: SetStringFn = vfunc(shell_link, 20);
    let set_desc: SetStringFn = vfunc(shell_link, 7);
    let set_workdir: SetStringFn = vfunc(shell_link, 9);
    if set_path(shell_link, exe_w.as_ptr()) < 0 {
        return Err("设置快捷方式目标失败。".into());
    }
    let desc = wide("TrayIconHider-Rules 托盘图标隐藏器");
    let _ = set_desc(shell_link, desc.as_ptr());
    if let Some(dir) = exe.parent() {
        let dir_w = wide(&dir.to_string_lossy());
        let _ = set_workdir(shell_link, dir_w.as_ptr());
    }

    // 取得 IPersistFile 以保存 .lnk
    let mut persist_file: *mut c_void = std::ptr::null_mut();
    let qi: QueryInterfaceFn = vfunc(shell_link, 0); // IUnknown::QueryInterface
    let hr = qi(shell_link, &IID_IPERSIST_FILE, &mut persist_file);
    if hr < 0 || persist_file.is_null() {
        return Err(format!("获取 IPersistFile 失败（HRESULT {:#x}）。", hr as u32));
    }
    struct PersistGuard(*mut c_void);
    impl Drop for PersistGuard {
        fn drop(&mut self) {
            if self.0.is_null() {
                return;
            }
            unsafe {
                let release: ReleaseFn = vfunc(self.0, 2);
                release(self.0);
            }
        }
    }
    let _persist_guard = PersistGuard(persist_file);

    // IPersistFile vtable：3=GetClassID，4=IsDirty，5=Load，6=Save
    type SaveFn = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
    let save: SaveFn = vfunc(persist_file, 6);
    let path_w = wide(&path.to_string_lossy());
    if save(persist_file, path_w.as_ptr(), 1) < 0 {
        return Err("保存 .lnk 快捷方式失败。".into());
    }
    Ok(())
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let dir = startup_dir().ok_or_else(|| "找不到当前用户启动文件夹。".to_string())?;
    let lnk = dir.join("TrayIconHider-Rules.lnk");
    let old_cmd = dir.join("TrayIconHider-Rules.cmd");

    if !enabled {
        if lnk.exists() {
            std::fs::remove_file(&lnk).map_err(|e| e.to_string())?;
        }
        // 兼容清理旧版 Rust 遗留的 .cmd 启动器
        if old_cmd.exists() {
            let _ = std::fs::remove_file(&old_cmd);
        }
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    unsafe { create_shortcut(&lnk, &exe) }?;
    // 创建 .lnk 成功后清理旧版 .cmd，避免重复自启
    if old_cmd.exists() {
        let _ = std::fs::remove_file(&old_cmd);
    }
    Ok(())
}
