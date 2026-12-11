//! 开机自启 —— 在当前用户“启动”文件夹放一个启动器，与 C# 版行为等价。
//! Rust 版采用 .cmd 启动器（而非 .lnk），同样在启动文件夹范围内，
//! 不写注册表、不创建服务/计划任务、不需要管理员权限。
//! 与 C# 版的区别已在 README 中说明。

use std::path::PathBuf;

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

fn launcher_path() -> Option<PathBuf> {
    startup_dir().map(|p| p.join("TrayIconHider-Rules.cmd"))
}

pub fn shortcut_exists() -> bool {
    launcher_path().map(|p| p.exists()).unwrap_or(false)
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let path = launcher_path().ok_or_else(|| "找不到当前用户启动文件夹。".to_string())?;
    if !enabled {
        if path.exists() {
            std::fs::remove_file(&path).map_err(|e| e.to_string())?;
        }
        return Ok(());
    }

    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe = exe.to_string_lossy();
    // start "" 让 exe 独立启动、不阻塞登录脚本；路径加引号处理空格。
    let content = format!("@echo off\r\nstart \"\" \"{}\"\r\n", exe);
    std::fs::write(&path, content).map_err(|e| e.to_string())?;
    Ok(())
}
