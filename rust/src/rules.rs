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

impl HideRule {
    pub fn stable_key(&self) -> String {
        format!("{}|{}", self.area, self.text)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppSettings {
    #[serde(default = "default_true")]
    pub restore_on_exit: bool,
    #[serde(default)]
    pub clear_rules_on_restore: bool,
}

fn default_true() -> bool {
    true
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            restore_on_exit: true,
            clear_rules_on_restore: false,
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
    // 保守过滤：没有提示文字的规则不参与匹配。
    rules.retain(|r| !r.text.trim().is_empty());
    rules.dedup_by(|a, b| a.stable_key() == b.stable_key());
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
