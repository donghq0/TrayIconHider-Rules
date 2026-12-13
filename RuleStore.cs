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
    /// 一条持久化隐藏规则。优先按进程名匹配，否则按"区域 + 数字归一化文本"匹配；
    /// StableKey 只用于本次隐藏跟踪，DedupKey 用于规则去重。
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

        // [RULE-GRID] 去重键：优先按进程名，其次按数字归一化后的文本。
        // StableKey 继续用于“本次隐藏”跟踪，DedupKey 用于规则自身去重。
        [JsonIgnore]
        public string DedupKey
        {
            get
            {
                string proc = ProcessName.Trim();
                if (!string.IsNullOrEmpty(proc))
                    return Area + "|proc:" + proc.ToLowerInvariant();
                return Area + "|" + NormalizeText(Text).ToLowerInvariant();
            }
        }

        // [RULE-GRID] 把提示文字里的数字串归一化成 #，避免动态数值让规则失效。
        internal static string NormalizeText(string? text)
        {
            if (string.IsNullOrEmpty(text))
                return string.Empty;

            var sb = new System.Text.StringBuilder(text.Length);
            bool inDigits = false;
            foreach (char ch in text.Trim())
            {
                if (ch >= '0' && ch <= '9')
                {
                    if (!inDigits)
                    {
                        sb.Append('#');
                        inDigits = true;
                    }
                }
                else
                {
                    inDigits = false;
                    sb.Append(ch);
                }
            }
            return sb.ToString();
        }

        // [RULE-GRID] 严格匹配：进程名优先；否则按归一化文本匹配。
        // 只有这一处用于真正隐藏图标，避免误隐藏别的按钮。
        public bool Matches(string area, string text, string processName)
        {
            if (!string.Equals(Area, area, StringComparison.Ordinal))
                return false;

            string ruleProc = ProcessName.Trim();
            string btnProc = (processName ?? string.Empty).Trim();
            if (!string.IsNullOrEmpty(ruleProc) && !string.IsNullOrEmpty(btnProc))
                return string.Equals(ruleProc, btnProc, StringComparison.OrdinalIgnoreCase);

            string ruleText = NormalizeText(Text);
            string buttonText = NormalizeText(text);
            return !string.IsNullOrEmpty(ruleText)
                && string.Equals(ruleText, buttonText, StringComparison.Ordinal);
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

        // [AUTO-EXIT] 每完成一次隐藏/移除后是否直接退出程序。
        // 默认 false；开启后由弹窗确认，且自动退出时不会恢复图标或重启 explorer。
        [JsonPropertyName("exitAfterHide")]
        public bool ExitAfterHide { get; set; } = false;

        // [MANUAL-RESTART] 退出程序时是否重启资源管理器以恢复展开区图标。
        // 默认 false：启动/退出都不再打扰用户，需要时点主窗口按钮，或自行勾选。
        [JsonPropertyName("restartExplorerOnExit")]
        public bool RestartExplorerOnExit { get; set; } = false;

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

        // [DEL-FIX] 展开区按钮被删除后无法用 TB_INSERTBUTTON 原样插回，只能靠重启
        // 资源管理器恢复。若程序在恢复前崩溃/被强杀，这些图标会一直缺失，所以写
        // 一个标记；下次启动时发现它还在，就先重启 explorer 自愈。
        public static string DeletedMarkerPath
        {
            get { return Path.Combine(ConfigDirectory, "deleted-buttons.marker"); }
        }

        public static void MarkDeleted()
        {
            try
            {
                Directory.CreateDirectory(ConfigDirectory);
                File.WriteAllText(DeletedMarkerPath, "1");
            }
            catch
            {
                // 自愈标记写入失败不应影响本次移除操作。
            }
        }

        public static void ClearDeletedMarker()
        {
            try
            {
                if (File.Exists(DeletedMarkerPath))
                    File.Delete(DeletedMarkerPath);
            }
            catch
            {
                // 标记残留最多导致下次多重启一次 explorer，不影响图标本身。
            }
        }

        public static bool HasStaleDeletedMarker()
        {
            try { return File.Exists(DeletedMarkerPath); }
            catch { return false; }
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

                // [RULE-GRID] 有文本或有进程名就保留；按 DedupKey 全量去重，
                // 合并“仅数值不同”和“同一进程多条”的重复规则。
                return rules
                    .Where(r => r != null &&
                                (!string.IsNullOrWhiteSpace(r.Text) ||
                                 !string.IsNullOrWhiteSpace(r.ProcessName)))
                    .GroupBy(r => r.DedupKey, StringComparer.OrdinalIgnoreCase)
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
