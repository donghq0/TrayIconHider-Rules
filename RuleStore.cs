// [CHANGE][规则持久化] 新增文件：负责把用户确认隐藏的图标规则保存到
// %APPDATA%\TrayIconHider\rules.json，并在启动时读回。
// 本模块只读写"当前用户"的应用数据目录，不碰注册表、不联网、不访问其他进程。
using System;
using System.Collections.Generic;
using System.IO;
using System.Linq;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace TrayIconHider
{
    /// <summary>
    /// 一条持久化隐藏规则。匹配键沿用程序原有的"区域 + 提示文字"语义；
    /// 进程名只是备注，不参与匹配，避免进程路径变化导致规则失效。
    /// </summary>
    internal sealed class HideRule
    {
        [JsonPropertyName("area")]
        public string Area { get; set; } = string.Empty;

        [JsonPropertyName("text")]
        public string Text { get; set; } = string.Empty;

        // [CHANGE] 可选备注：拥有者进程名，仅用于界面展示和排查问题。
        [JsonPropertyName("processName")]
        public string ProcessName { get; set; } = string.Empty;

        [JsonIgnore]
        public string StableKey
        {
            get { return Area + "|" + Text; }
        }
    }

    /// <summary>
    /// 程序设置（与规则分开存放，便于用户单独备份规则）。
    /// </summary>
    internal sealed class AppSettings
    {
        // [CHANGE] 退出程序时是否恢复本次隐藏。默认 true 保持原行为。
        [JsonPropertyName("restoreOnExit")]
        public bool RestoreOnExit { get; set; } = true;

        // [CHANGE] 恢复全部隐藏时是否同时清除持久化规则。默认 false（只恢复、不删规则）。
        [JsonPropertyName("clearRulesOnRestore")]
        public bool ClearRulesOnRestore { get; set; } = false;
    }

    /// <summary>
    /// 配置文件读写。所有方法都做容错：文件损坏时返回空集合而不是让程序崩溃。
    /// </summary>
    internal static class RuleStore
    {
        private static readonly JsonSerializerOptions JsonOptions = new()
        {
            WriteIndented = true,
            PropertyNameCaseInsensitive = true
        };

        public static string ConfigDirectory
        {
            get
            {
                string appData = Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData);
                return Path.Combine(appData, "TrayIconHider");
            }
        }

        public static string RulesFilePath
        {
            get { return Path.Combine(ConfigDirectory, "rules.json"); }
        }

        public static string SettingsFilePath
        {
            get { return Path.Combine(ConfigDirectory, "settings.json"); }
        }

        public static IReadOnlyList<HideRule> LoadRules()
        {
            try
            {
                if (!File.Exists(RulesFilePath))
                    return Array.Empty<HideRule>();

                string json = File.ReadAllText(RulesFilePath);
                List<HideRule>? rules = JsonSerializer.Deserialize<List<HideRule>>(json, JsonOptions);
                if (rules == null)
                    return Array.Empty<HideRule>();

                // [CHANGE] 过滤掉没有提示文字的残缺规则，保持"保守跳过无名称按钮"的原有策略。
                return rules
                    .Where(r => r != null && !string.IsNullOrWhiteSpace(r.Text))
                    .GroupBy(r => r.StableKey, StringComparer.Ordinal)
                    .Select(g => g.First())
                    .ToList();
            }
            catch
            {
                // 配置损坏时静默降级为空规则，不隐藏任何图标。
                return Array.Empty<HideRule>();
            }
        }

        // [CHANGE] 返回 bool 以便界面在写入失败时给出提示（例如配置目录被策略锁定）。
        public static bool SaveRules(IEnumerable<HideRule> rules)
        {
            return WriteJsonAtomic(RulesFilePath, rules.ToList());
        }

        public static AppSettings LoadSettings()
        {
            try
            {
                if (!File.Exists(SettingsFilePath))
                    return new AppSettings();

                string json = File.ReadAllText(SettingsFilePath);
                return JsonSerializer.Deserialize<AppSettings>(json, JsonOptions) ?? new AppSettings();
            }
            catch
            {
                return new AppSettings();
            }
        }

        public static bool SaveSettings(AppSettings settings)
        {
            return WriteJsonAtomic(SettingsFilePath, settings);
        }

        // [CHANGE] 原子写入：先写同目录临时文件，再覆盖目标文件，避免写入中途崩溃产生半截 JSON。
        private static bool WriteJsonAtomic<T>(string path, T value)
        {
            try
            {
                Directory.CreateDirectory(ConfigDirectory);
                string temp = path + ".tmp";
                File.WriteAllText(temp, JsonSerializer.Serialize(value, JsonOptions));
                File.Copy(temp, path, true);
                File.Delete(temp);
                return true;
            }
            catch
            {
                // 配置保存失败不应该影响隐藏操作本身，由调用方通过状态栏提示。
                return false;
            }
        }
    }
}
