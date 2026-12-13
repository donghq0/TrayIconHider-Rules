//! 规则持久化 —— 与 C# 版 RuleStore.cs 使用完全相同的配置文件路径与 JSON 结构，
//! 因此两个版本可以共用 rules.json / settings.json。
//! 只写当前用户 APPDATA 目录，不碰注册表、不联网。

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct HideRule {
    #[serde(default)]
    pub area: String,
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub process_name: String,
}

/// [MATCH-FIX] 把悬浮文本里的数字串归一化为 `#`。
///
/// 许多托盘图标的提示文字带实时数值（GHelper 的 `CPU: 61°C 风扇: 3300RPM`、
/// Argus 的 `CPU 15% 内存 44%`），数值一变规则就静默失效，导致展开区图标数量
/// 在 4 个（单列竖条）和 6 个（两列）之间来回跳。归一化后规则稳定命中。
pub fn normalize_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_digits = false;
    for ch in s.trim().chars() {
        if ch.is_ascii_digit() {
            if !in_digits {
                out.push('#');
                in_digits = true;
            }
        } else {
            in_digits = false;
            out.push(ch);
        }
    }
    out
}

impl HideRule {
    pub fn stable_key(&self) -> String {
        format!("{}|{}", self.area, self.text)
    }

    /// [MATCH-FIX] 用于去重的键：优先按进程名，其次按归一化文本。
    pub fn dedup_key(&self) -> String {
        if !self.process_name.trim().is_empty() {
            format!("{}|proc:{}", self.area, self.process_name.trim().to_lowercase())
        } else {
            format!("{}|{}", self.area, normalize_text(&self.text))
        }
    }

    /// [MATCH-FIX] 规则是否命中某个托盘按钮。
    ///
    /// 1. 区域必须一致；
    /// 2. 规则带进程名且与按钮进程名相同 → 命中（文本怎么变都不影响）；
    /// 3. 否则按归一化文本（数字视为 `#`）比较。
    pub fn matches(&self, area: &str, text: &str, process_name: &str) -> bool {
        if self.area != area {
            return false;
        }
        let rule_proc = self.process_name.trim();
        let btn_proc = process_name.trim();
        if !rule_proc.is_empty() && !btn_proc.is_empty() {
            return rule_proc.eq_ignore_ascii_case(btn_proc);
        }
        if self.text.trim().is_empty() {
            return false;
        }
        normalize_text(&self.text) == normalize_text(text)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_true")]
    pub restore_on_exit: bool,
    #[serde(default)]
    pub clear_rules_on_restore: bool,
    /// [AUTO-EXIT] 每完成一次成功隐藏/移除后直接退出程序。
    #[serde(default)]
    pub exit_after_hide: bool,
    /// [MANUAL-RESTART] 退出时若仍有展开区图标待恢复，是否重启一次资源管理器。
    #[serde(default)]
    pub restart_explorer_on_exit: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            restore_on_exit: true,
            clear_rules_on_restore: false,
            exit_after_hide: false,
            restart_explorer_on_exit: false,
        }
    }
}

fn config_dir() -> PathBuf {
    // APPDATA 环境变量在当前用户会话中始终存在；缺失时退回用户主目录。
    let appdata = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| dirs_fallback());
    appdata.join("TrayIconHider")
}

fn dirs_fallback() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}

pub fn rules_path() -> PathBuf {
    config_dir().join("rules.json")
}

pub fn settings_path() -> PathBuf {
    config_dir().join("settings.json")
}

/// 原子写入：先写临时文件，再覆盖目标，避免崩溃产生半截 JSON。
fn write_atomic<T: Serialize>(path: &PathBuf, value: &T) -> bool {
    let Ok(_) = std::fs::create_dir_all(config_dir()) else {
        return false;
    };
    let tmp = path.with_extension("json.tmp");
    let Ok(json) = serde_json::to_string_pretty(value) else {
        return false;
    };
    if std::fs::write(&tmp, json.as_bytes()).is_err() {
        return false;
    }
    match std::fs::copy(&tmp, path) {
        Ok(_) => {
            let _ = std::fs::remove_file(&tmp);
            true
        }
        Err(_) => false,
    }
}

pub fn load_rules() -> Vec<HideRule> {
    let Ok(text) = std::fs::read_to_string(rules_path()) else {
        return Vec::new();
    };
    let Ok(mut rules) = serde_json::from_str::<Vec<HideRule>>(&text) else {
        return Vec::new();
    };
    // [MATCH-FIX] 只要有文本或有进程名就保留（原来只保留有文本的，
    // 会把「仅按进程名匹配」的规则误删）。
    rules.retain(|r| !r.text.trim().is_empty() || !r.process_name.trim().is_empty());
    // [MATCH-FIX] 按 dedup_key 全量去重（保留首次出现的一条）：
    // 同一进程的重复规则、仅数值不同的重复规则都合并。
    let mut seen = std::collections::HashSet::new();
    rules.retain(|r| seen.insert(r.dedup_key()));
    rules
}

pub fn save_rules(rules: &[HideRule]) -> bool {
    write_atomic(&rules_path(), &rules)
}

pub fn load_settings() -> AppSettings {
    let Ok(text) = std::fs::read_to_string(settings_path()) else {
        return AppSettings::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_settings(settings: &AppSettings) -> bool {
    write_atomic(&settings_path(), settings)
}

/// [DEL-FIX] 「已删除按钮」标记文件路径。
///
/// 删除按钮后只能靠重启资源管理器恢复。若本程序在恢复前崩溃或被强杀，
/// 那些图标会一直是缺失状态，直到用户重启电脑。下次启动时若发现这个标记还在，
/// 说明上次没有正常还原，先重启一次资源管理器把图标找回来，再重新应用规则。
pub fn deleted_marker_path() -> PathBuf {
    config_dir().join("deleted-buttons.marker")
}

pub fn mark_deleted() {
    let _ = std::fs::create_dir_all(config_dir());
    let _ = std::fs::write(deleted_marker_path(), b"1");
}

pub fn clear_deleted_marker() {
    let _ = std::fs::remove_file(deleted_marker_path());
}

/// 上次运行是否遗留了未还原的删除（崩溃 / 被强杀）。
pub fn has_stale_deleted_marker() -> bool {
    deleted_marker_path().exists()
}
