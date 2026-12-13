using System;
using System.Collections.Generic;
using System.Drawing;
using System.IO; // [CHANGE][规则持久化/开机自启] 配置目录与启动文件夹路径
using System.Linq;
using System.Reflection; // [CHANGE][开机自启] 通过 COM 创建启动文件夹快捷方式
using System.Runtime.InteropServices; // [CHANGE][开机自启] 释放 COM 对象
using System.Windows.Forms;

namespace TrayIconHider
{
    /// <summary>
    /// Icon-grid UI. A checked icon means the tray button is currently visible;
    /// clearing it hides that button. Closing the window moves it to the notification
    /// area instead of ending the process. Only the tray menu's exit command ends it.
    ///
    /// [CHANGE][规则持久化] 新增：确认隐藏时可选择"保存为规则"，规则写入 rules.json；
    /// 启动时延时读取规则并应用，定时重应用覆盖图标重建场景。
    /// </summary>
    internal sealed class MainForm : Form
    {
        private readonly FlowLayoutPanel _iconPanel = new();
        private readonly Button _scanButton = new();
        private readonly Button _restoreButton = new();
        // [MANUAL-RESTART] 恢复展开区图标的唯一入口：只有用户点击才重启 explorer。
        private readonly Button _restartExplorerButton = new();
        // [MANUAL-RESTART] 退出时是否顺带重启 explorer，默认关闭，由设置文件持久化。
        private readonly CheckBox _restartExplorerOnExit = new();
        // [AUTO-EXIT] 完成隐藏后直接退出程序，默认关闭。
        private readonly CheckBox _exitAfterHide = new();
        private readonly CheckBox _keepHidden = new();
        private readonly Label _status = new();
        private readonly ToolTip _toolTip = new();
        // [CHANGE] 显式限定为 WinForms Timer（.NET 8 隐式 using 引入 System.Threading.Timer 导致歧义）
        private readonly System.Windows.Forms.Timer _timer = new() { Interval = 2500 };
        private readonly HashSet<string> _hiddenKeys = new(StringComparer.Ordinal);
        private readonly List<TrayButton> _changedButtons = new();
        private readonly List<Image> _ownedImages = new();
        // [DEL-FIX] 从展开区删除的按钮：无法插回，只能重启 explorer 恢复。
        private readonly List<TrayButton> _deletedButtons = new();
        // [RULE-GRID] 扫描时缓存按钮图标，规则项在按钮消失后仍能显示原图标。
        private Dictionary<string, Bitmap> _iconCache = new(StringComparer.Ordinal);
        private readonly NotifyIcon _notifyIcon;
        private readonly ContextMenuStrip _notifyMenu;
        private bool _suspendIconEvents;
        private bool _exitRequested;
        // [AUTO-EXIT] 防止自动退出流程被多个隐藏动作重复触发。
        private bool _autoExitPending;

        // ===== [CHANGE] 规则持久化相关字段 =====
        private List<HideRule> _rules;                          // 内存中的持久化规则（扫描时可与磁盘同步）
        private readonly HashSet<string> _transientHiddenKeys = new(StringComparer.Ordinal); // 本次临时隐藏（不保存）
        private AppSettings _settings;                          // 程序设置
        private readonly System.Windows.Forms.Timer _startupTimer = new() { Interval = 3000 }; // [CHANGE] 启动后延时应用，失败重试
        private readonly System.Windows.Forms.Timer _taskbarTimer = new() { Interval = 4000 }; // [DEL-FIX] Explorer 重建后延时重扫
        private readonly System.Windows.Forms.Timer _overflowTimer = new() { Interval = 120 }; // [LAYOUT-FIX] 检测展开区关闭边沿
        private int _startupRetryCount;                         // 启动重试次数（防止无限轮询）
        private const int MaxStartupRetries = 10;               // 最多重试 10 次（约 50 秒）

        // ===== [CHANGE] 新增 UI 控件 =====
        private readonly Button _manageRulesButton = new();
        private readonly CheckBox _runAtStartup = new();
        private ToolStripMenuItem _restoreAllMenu = null!;      // [CHANGE] 托盘菜单"恢复全部并清除规则"

        // [DEL-FIX] Explorer 重建时 Windows 广播此消息；收到后必须重新显示托盘图标并重扫。
        private static readonly uint TaskbarCreatedMessage = RegisterWindowMessage("TaskbarCreated");
        private bool _overflowWasVisible;
        private bool _overflowPending;

        [DllImport("user32.dll", CharSet = CharSet.Unicode)]
        private static extern uint RegisterWindowMessage(string lpString);

        private int ActiveHiddenCount
        {
            get { return _changedButtons.Select(x => x.StableKey).Distinct().Count(); }
        }

        public MainForm()
        {
            // [CHANGE] 启动时先读取配置文件；任何读取失败都在 RuleStore 内降级为空。
            _rules = RuleStore.LoadRules().ToList();
            _settings = RuleStore.LoadSettings();

            Text = "TrayIconHider-Rules";
            StartPosition = FormStartPosition.CenterScreen;
            MinimumSize = new Size(560, 380);
            Size = new Size(780, 500);
            Font = new Font("Microsoft YaHei UI", 9F);
            Icon = LoadApplicationIcon();

            _notifyMenu = BuildNotifyMenu();
            _notifyIcon = new NotifyIcon
            {
                Icon = Icon ?? SystemIcons.Application,
                Text = "TrayIconHider-Rules",
                ContextMenuStrip = _notifyMenu,
                Visible = true
            };
            _notifyIcon.DoubleClick += (_, _) => ShowFromTray();

            var top = new FlowLayoutPanel
            {
                Dock = DockStyle.Top,
                Height = 84,
                Padding = new Padding(8),
                WrapContents = false
            };

            _scanButton.Text = "扫描图标";
            _scanButton.AutoSize = true;
            _scanButton.Click += (_, _) => Scan();

            _restoreButton.Text = "恢复本次隐藏";
            _restoreButton.AutoSize = true;
            _restoreButton.Enabled = false;
            _restoreButton.Click += (_, _) => RestoreAll(clearRules: false);

            // [MANUAL-RESTART] 不再在启动/退出/恢复时自动重启 explorer。
            _restartExplorerButton.Text = "重启资源管理器";
            _restartExplorerButton.AutoSize = true;
            _restartExplorerButton.Click += (_, _) => ManualRestartExplorer();
            _toolTip.SetToolTip(
                _restartExplorerButton,
                "用于恢复从托盘展开区移除的图标；任务栏会闪一下。程序不会在启动时自动执行。");

            // [MANUAL-RESTART] 退出时重启：仅用户主动勾选才生效，默认不影响开机/退出。
            _restartExplorerOnExit.Text = "退出时重启资源管理器";
            _restartExplorerOnExit.AutoSize = true;
            _restartExplorerOnExit.Margin = new Padding(18, 6, 0, 0);
            _restartExplorerOnExit.Checked = _settings.RestartExplorerOnExit;
            _toolTip.SetToolTip(
                _restartExplorerOnExit,
                "勾选后，仅在退出时仍有展开区图标需要恢复才重启一次；不勾选则完全由手动按钮控制。");
            _restartExplorerOnExit.CheckedChanged += (_, _) =>
            {
                _settings.RestartExplorerOnExit = _restartExplorerOnExit.Checked;
                RuleStore.SaveSettings(_settings);
                _status.Text = _restartExplorerOnExit.Checked
                    ? "已启用退出时重启资源管理器（仅在有展开区图标待恢复时生效）。"
                    : "已关闭退出时重启资源管理器；可随时点击“重启资源管理器”。";
            };

            // [AUTO-EXIT] 完成隐藏后退出程序：必须先确认用户知道如何重新打开软件。
            _exitAfterHide.Text = "完成隐藏后退出程序";
            _exitAfterHide.AutoSize = true;
            _exitAfterHide.Margin = new Padding(18, 6, 0, 0);
            _exitAfterHide.Checked = _settings.ExitAfterHide;
            _toolTip.SetToolTip(
                _exitAfterHide,
                "成功隐藏/移除图标后自动退出；自动退出时不会恢复图标，也不会重启资源管理器。");
            _exitAfterHide.CheckedChanged += OnExitAfterHideCheckedChanged;

            // [CHANGE][规则持久化] 规则管理入口
            _manageRulesButton.Text = "管理规则";
            _manageRulesButton.AutoSize = true;
            _manageRulesButton.Click += (_, _) => ShowRuleManager();

            _keepHidden.Text = "图标重新出现时再次隐藏";
            _keepHidden.AutoSize = true;
            // [CHANGE] 有持久化规则时默认勾选定时重应用，确保持久规则也能覆盖重建图标。
            _keepHidden.Checked = _rules.Count > 0;
            _keepHidden.Margin = new Padding(18, 6, 0, 0);
            _keepHidden.CheckedChanged += (_, _) => UpdateReapplyTimer();

            // [CHANGE][开机自启] 默认不开启；勾选后写启动文件夹快捷方式，取消则删除。
            _runAtStartup.Text = "开机自动启动（当前用户）";
            _runAtStartup.AutoSize = true;
            _runAtStartup.Margin = new Padding(18, 6, 0, 0);
            _runAtStartup.Checked = StartupShortcutExists();
            _runAtStartup.CheckedChanged += (_, _) => ApplyRunAtStartup(_runAtStartup.Checked);

            var secondRow = new FlowLayoutPanel
            {
                Dock = DockStyle.Top,
                Height = 40,
                Padding = new Padding(8),
                WrapContents = false
            };
            secondRow.Controls.AddRange(new Control[]
            {
                _manageRulesButton,
                _restartExplorerButton,
                _restartExplorerOnExit,
                _runAtStartup
            });

            top.Controls.AddRange(new Control[]
            {
                _scanButton,
                _restoreButton,
                _keepHidden,
                _exitAfterHide
            });

            _iconPanel.Dock = DockStyle.Fill;
            _iconPanel.AutoScroll = true;
            _iconPanel.BackColor = Color.White;
            _iconPanel.FlowDirection = FlowDirection.LeftToRight;
            _iconPanel.WrapContents = true;
            _iconPanel.Padding = new Padding(12);

            var bottom = new FlowLayoutPanel
            {
                Dock = DockStyle.Bottom,
                Height = 40,
                Padding = new Padding(8),
                WrapContents = false
            };
            var exitHint = new Label
            {
                AutoSize = true,
                Text = _settings.RestoreOnExit
                    ? "退出时：恢复本次隐藏（可在配置文件 settings.json 中修改）"
                    : "退出时：保持隐藏（可在配置文件 settings.json 中修改）"
            };
            bottom.Controls.Add(exitHint);

            _status.Dock = DockStyle.Bottom;
            _status.Height = 28;
            _status.Padding = new Padding(8, 4, 0, 0);
            _status.Text = _rules.Count > 0
                ? $"已加载 {_rules.Count} 条规则，正在等待任务栏就绪后自动应用。"
                : "首次使用请点击“扫描图标”；规则保存后会在启动时自动应用。";

            // [CHANGE] 先 bottom/status 再 top，保证 Dock 布局顺序正确
            Controls.Add(_iconPanel);
            Controls.Add(secondRow);
            Controls.Add(bottom);
            Controls.Add(_status);
            Controls.Add(top);

            _timer.Tick += (_, _) => ReapplyHiddenRules();
            // [CHANGE] 启动延时：Explorer 托盘就绪较慢，3 秒后尝试应用规则，失败按 5 秒间隔重试。
            _startupTimer.Tick += (_, _) => ApplyStartupRules();
            // [DEL-FIX] 资源管理器重建后延时重扫并重新应用规则，避免图标因重启全部回来。
            _taskbarTimer.Tick += (_, _) => OnTaskbarRebuilt();
            // [LAYOUT-FIX] 展开区关闭后补删被推迟的规则，打开期间不动按钮避免闪烁。
            _overflowTimer.Tick += (_, _) => OnOverflowTimerTick();
            _overflowTimer.Start();

            // [MANUAL-RESTART] 过期标记只提示，不再自动重启 explorer。
            // 展开区按钮删除后无法插回，重启确实能恢复，但开机/启动时强制重启
            // 会打断用户、偶发卡顿；改为由用户点按钮决定何时恢复。
            if (RuleStore.HasStaleDeletedMarker())
            {
                _status.Text = "检测到上次有展开区图标被移除；如需恢复，请点击“重启资源管理器”。";
            }
            else if (_rules.Count > 0)
            {
                _status.Text = $"已加载 {_rules.Count} 条规则，正在等待任务栏就绪后自动应用。";
            }

            if (_rules.Count > 0)
                _startupTimer.Start();

            UpdateReapplyTimer();
        }

        // ========== [CHANGE] 开机自启：启动文件夹快捷方式（当前用户，无需管理员/注册表） ==========
        private static string StartupShortcutPath
        {
            get
            {
                string startup = Environment.GetFolderPath(Environment.SpecialFolder.Startup);
                return Path.Combine(startup, "TrayIconHider-Rules.lnk");
            }
        }

        private static bool StartupShortcutExists()
        {
            try { return File.Exists(StartupShortcutPath); }
            catch { return false; }
        }

        private void ApplyRunAtStartup(bool enabled)
        {
            try
            {
                if (enabled)
                {
                    // [CHANGE] 使用 WScript.Shell COM 在启动文件夹创建快捷方式。
                    // 仅在"当前用户"的 Startup 目录写文件；不写注册表、不创建服务/计划任务。
                    Type shellType = Type.GetTypeFromProgID("WScript.Shell");
                    if (shellType == null)
                    {
                        _status.Text = "无法创建启动快捷方式：系统未提供 WScript.Shell。";
                        SetStartupCheckedSilently(false);
                        return;
                    }

                    object shell = Activator.CreateInstance(shellType)!;
                    try
                    {
                        object shortcut = shellType.InvokeMember(
                            "CreateShortcut", BindingFlags.InvokeMethod, null, shell,
                            new object[] { StartupShortcutPath })!;
                        Type shortcutType = shortcut.GetType();
                        shortcutType.InvokeMember("TargetPath", BindingFlags.SetProperty, null, shortcut,
                            new object[] { Application.ExecutablePath });
                        shortcutType.InvokeMember("Arguments", BindingFlags.SetProperty, null, shortcut,
                            new object[] { string.Empty });
                        shortcutType.InvokeMember("WorkingDirectory", BindingFlags.SetProperty, null, shortcut,
                            new object[] { AppDomain.CurrentDomain.BaseDirectory });
                        shortcutType.InvokeMember("Description", BindingFlags.SetProperty, null, shortcut,
                            new object[] { "TrayIconHider-Rules" });
                        shortcutType.InvokeMember("Save", BindingFlags.InvokeMethod, null, shortcut, null);
                    }
                    finally
                    {
                        Marshal.ReleaseComObject(shell);
                    }
                    _status.Text = $"已开启开机自启（当前用户）：{StartupShortcutPath}";
                }
                else
                {
                    if (File.Exists(StartupShortcutPath))
                        File.Delete(StartupShortcutPath);
                    _status.Text = "已关闭开机自启；启动文件夹中的快捷方式已移除。";
                }
            }
            catch (Exception ex)
            {
                _status.Text = $"开机自启设置失败：{ex.Message}";
                SetStartupCheckedSilently(false);
            }
        }

        private void SetStartupCheckedSilently(bool value)
        {
            _suspendIconEvents = true;
            try { _runAtStartup.Checked = value; }
            finally { _suspendIconEvents = false; }
        }

        // ========== [CHANGE] 规则管理对话框 ==========
        private void ShowRuleManager()
        {
            using var dialog = new Form
            {
                Text = "隐藏规则管理",
                Size = new Size(560, 380),
                StartPosition = FormStartPosition.CenterParent,
                Font = Font,
                MinimizeBox = false,
                MaximizeBox = false
            };

            var list = new ListBox
            {
                Dock = DockStyle.Fill,
                DisplayMember = "Text"
            };
            var buttonPanel = new FlowLayoutPanel
            {
                Dock = DockStyle.Bottom,
                Height = 44,
                Padding = new Padding(8),
                FlowDirection = FlowDirection.RightToLeft
            };
            var closeButton = new Button { Text = "关闭", AutoSize = true };
            var clearButton = new Button { Text = "清空全部", AutoSize = true };
            var deleteButton = new Button { Text = "删除选中", AutoSize = true };

            void RefreshList()
            {
                list.BeginUpdate();
                list.Items.Clear();
                foreach (HideRule rule in _rules)
                {
                    string note = string.IsNullOrWhiteSpace(rule.ProcessName)
                        ? string.Empty
                        : $"  [{rule.ProcessName}]";
                    list.Items.Add(new RuleListItem(rule, $"{rule.Area}｜{rule.Text}{note}"));
                }
                list.EndUpdate();
            }

            deleteButton.Click += (_, _) =>
            {
                if (list.SelectedItem is not RuleListItem item)
                    return;
                _rules.Remove(item.Rule);
                _hiddenKeys.Remove(item.Rule.StableKey);
                _transientHiddenKeys.Remove(item.Rule.StableKey);
                RuleStore.SaveRules(_rules);
                RefreshList();
                UpdateReapplyTimer();
                _status.Text = $"已删除规则：{item.Rule.Text}";
            };

            clearButton.Click += (_, _) =>
            {
                if (_rules.Count == 0)
                    return;
                if (MessageBox.Show(dialog, "确定清空全部隐藏规则吗？\n当前已隐藏的图标不会自动恢复。",
                        "清空规则", MessageBoxButtons.YesNo, MessageBoxIcon.Question) != DialogResult.Yes)
                    return;
                _rules.Clear();
                _hiddenKeys.Clear();
                _transientHiddenKeys.Clear();
                RuleStore.SaveRules(_rules);
                RefreshList();
                UpdateReapplyTimer();
                _status.Text = "已清空全部规则。";
            };

            closeButton.Click += (_, _) => dialog.Close();
            buttonPanel.Controls.AddRange(new Control[] { closeButton, clearButton, deleteButton });
            dialog.Controls.Add(list);
            dialog.Controls.Add(buttonPanel);
            // [RULE-GRID] 规则管理窗口关闭后刷新主窗口，规则格子立即增删。
            dialog.FormClosed += (_, _) =>
            {
                UpdateReapplyTimer();
                Populate(NativeTray.Enumerate());
            };
            RefreshList();
            dialog.ShowDialog(this);
        }

        private sealed class RuleListItem
        {
            public RuleListItem(HideRule rule, string text)
            {
                Rule = rule;
                Text = text;
            }
            public HideRule Rule { get; }
            public string Text { get; }
            public override string ToString() { return Text; }
        }

        // [RULE-GRID] 网格项：普通按钮或由规则控制的按钮。
        private sealed class GridItem
        {
            public GridItem(TrayButton button, HideRule? rule, bool wasChecked)
            {
                Button = button;
                Rule = rule;
                WasChecked = wasChecked;
            }
            public TrayButton Button { get; }
            public HideRule? Rule { get; }
            public bool WasChecked { get; }
        }

        #region 原有核心逻辑（保留）

        private static Icon LoadApplicationIcon()
        {
            try
            {
                return Icon.ExtractAssociatedIcon(Application.ExecutablePath) ?? SystemIcons.Application;
            }
            catch
            {
                return SystemIcons.Application;
            }
        }

        private void ShowFromTray()
        {
            Show();
            if (WindowState == FormWindowState.Minimized)
                WindowState = FormWindowState.Normal;
            Activate();
        }

        // [DEL-FIX] Explorer 重启后系统会广播 TaskbarCreated；WinForms NotifyIcon
        // 有时会掉，这里显式重新显示它，并安排重扫/重新应用规则。
        protected override void WndProc(ref Message m)
        {
            // [FIX-X] 直接拦截窗口关闭消息：只有托盘菜单会把 _exitRequested 设为 true，
            // 此时才交给 WinForms 真正退出。点 X 只隐藏窗口，进程继续运行。
            if (m.Msg == 0x0010 && !_exitRequested)
            {
                Hide();
                _status.Text = "窗口已最小化到托盘；托盘右键 → 退出程序 才会真正退出。";
                return;
            }
            if (TaskbarCreatedMessage != 0 && m.Msg == (int)TaskbarCreatedMessage && !_exitRequested)
            {
                _deletedButtons.Clear();
                RuleStore.ClearDeletedMarker();
                _overflowWasVisible = false;
                _overflowPending = _rules.Count > 0;
                try
                {
                    _notifyIcon.Visible = false;
                    _notifyIcon.Icon = Icon ?? SystemIcons.Application;
                    _notifyIcon.Visible = true;
                }
                catch { /* Explorer 尚未完全就绪，下一条消息再试 */ }
                _taskbarTimer.Stop();
                _taskbarTimer.Start();
            }
            base.WndProc(ref m);
        }

        private ContextMenuStrip BuildNotifyMenu()
        {
            var menu = new ContextMenuStrip();
            menu.Items.Add("打开窗口", null, (_, _) => ShowFromTray());
            menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add("恢复本次隐藏", null, (_, _) => RestoreAll(clearRules: false));
            // [CHANGE][规则持久化] 托盘菜单新增"恢复全部并清除规则"
            _restoreAllMenu = new ToolStripMenuItem("恢复全部并清除规则");
            _restoreAllMenu.Click += (_, _) => RestoreAll(clearRules: true);
            menu.Items.Add(_restoreAllMenu);
            menu.Items.Add(new ToolStripSeparator());
            menu.Items.Add("退出程序", null, (_, _) =>
            {
                _exitRequested = true;
                Close();
            });
            return menu;
        }

        private void Scan()
        {
            RunUiAction(() =>
            {
                _rules = RuleStore.LoadRules().ToList();
                var buttons = NativeTray.Enumerate();
                Populate(buttons);
                if (_rules.Count > 0)
                {
                    var (hidden, deleted, deferred) = ApplyRulesToVisibleButtons(buttons);
                    _status.Text = $"扫描完成：隐藏 {hidden} 个，从展开区移除 {deleted} 个。" +
                        (deferred > 0 ? $"另有 {deferred} 个展开区规则待关闭后生效。" : string.Empty);
                    if (hidden + deleted > 0)
                    {
                        Populate(NativeTray.Enumerate());
                        MaybeExitAfterHide(hidden, deleted);
                    }
                }
                else
                {
                    _status.Text = NativeTray.IsVerticalTaskbar()
                        ? $"扫描完成，发现 {_iconPanel.Controls.Count} 个按钮。检测到任务栏停靠在屏幕侧边，Windows 会将托盘展开区竖向排列。"
                        : $"扫描完成，发现 {_iconPanel.Controls.Count} 个按钮。悬停查看名称。";
                }
            });
        }

        // [RULE-GRID] 展示层宽松关联：进程名相同或首词/文本包含即认作同一项。
        // 真正的隐藏只用 HideRule.Matches，避免误隐藏别的图标。
        private static bool LooselyRelated(HideRule rule, TrayButton button)
        {
            if (!string.Equals(rule.Area, button.Area, StringComparison.Ordinal))
                return false;

            string rp = rule.ProcessName.Trim();
            string bp = (button.ProcessName ?? string.Empty).Trim();
            if (!string.IsNullOrEmpty(rp) && !string.IsNullOrEmpty(bp) &&
                string.Equals(rp, bp, StringComparison.OrdinalIgnoreCase))
                return true;

            string rt = HideRule.NormalizeText(rule.Text).ToLowerInvariant();
            string bt = HideRule.NormalizeText(button.Text).ToLowerInvariant();
            if (string.IsNullOrEmpty(rt) || string.IsNullOrEmpty(bt))
                return false;

            string rFirst = rt.Split('\n')[0].Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault() ?? string.Empty;
            string bFirst = bt.Split('\n')[0].Split(new[] { ' ', '\t' }, StringSplitOptions.RemoveEmptyEntries).FirstOrDefault() ?? string.Empty;
            if (!string.IsNullOrEmpty(rFirst) && string.Equals(rFirst, bFirst, StringComparison.Ordinal))
                return true;

            return rt.Contains(bt) || bt.Contains(rt);
        }

        private HideRule? RuleForButton(TrayButton button)
        {
            return _rules.FirstOrDefault(r =>
                r.Matches(button.Area, button.Text, button.ProcessName) || LooselyRelated(r, button));
        }

        // [LABEL-GRID] 图标下方的名称：短名称用原始文字；GHelper 这类动态
        // 参数文本改为显示进程名，避免一长串 CPU/GPU/风扇参数把格子撑乱。
        private static string DisplayNameFor(TrayButton button)
        {
            string text = (button.DisplayText ?? string.Empty)
                .Replace('\r', ' ')
                .Replace('\n', ' ');
            while (text.Contains("  "))
                text = text.Replace("  ", " ");
            text = text.Trim();

            // 只拦截真正长的硬件监控文本；Argus 这类短动态文本保留原名称，
            // 避免显示成被截断的进程名。
            bool dynamicText =
                text.Length > 30 ||
                text.IndexOf("GPU", StringComparison.OrdinalIgnoreCase) >= 0 ||
                text.IndexOf("RPM", StringComparison.OrdinalIgnoreCase) >= 0 ||
                text.IndexOf("风扇", StringComparison.Ordinal) >= 0 ||
                text.Contains("°C");

            if (dynamicText && !string.IsNullOrWhiteSpace(button.ProcessName))
                return button.ProcessName.Trim();
            return text;
        }

        private void Populate(IReadOnlyList<TrayButton> buttons)
        {
            _suspendIconEvents = true;
            try
            {
                // [RULE-GRID] 先为本轮扫描到的按钮建图标缓存，再清掉旧控件/旧位图。
                var newCache = new Dictionary<string, Bitmap>(StringComparer.Ordinal);
                var newImages = new List<Bitmap>();
                foreach (TrayButton button in buttons)
                {
                    Icon? icon = NativeTray.TryGetIcon(button);
                    Bitmap image = icon == null
                        ? SystemIcons.Application.ToBitmap()
                        : CreateIconImage(icon);
                    icon?.Dispose();
                    newImages.Add(image);
                    newCache[button.StableKey] = image;

                    HideRule? rule = RuleForButton(button);
                    if (rule != null)
                        newCache[rule.StableKey] = image;
                }

                ClearIconButtons();
                _ownedImages.AddRange(newImages);
                _iconCache = newCache;

                void AddGridItem(TrayButton button, HideRule? rule, Bitmap image)
                {
                    bool checkedState = !button.IsHidden && rule == null;
                    var grid = new GridItem(button, rule, checkedState);
                    bool isSelf = string.Equals(button.Text, _notifyIcon.Text, StringComparison.Ordinal);
                    var item = new CheckBox
                    {
                        Appearance = Appearance.Button,
                        AutoEllipsis = true,
                        AutoSize = false,
                        BackColor = Color.White,
                        Checked = checkedState,
                        Enabled = !string.IsNullOrWhiteSpace(button.Text) && !isSelf,
                        FlatStyle = FlatStyle.Flat,
                        Image = image,
                        ImageAlign = ContentAlignment.TopCenter,
                        Margin = new Padding(6),
                        Padding = new Padding(4, 6, 4, 4),
                        Size = new Size(116, 84),
                        TabStop = false,
                        Tag = grid,
                        Text = DisplayNameFor(button),
                        TextAlign = ContentAlignment.BottomCenter,
                        TextImageRelation = TextImageRelation.ImageAboveText,
                        UseVisualStyleBackColor = false
                    };
                    item.FlatAppearance.BorderColor = Color.FromArgb(190, 200, 215);
                    item.FlatAppearance.BorderSize = 1;
                    item.FlatAppearance.CheckedBackColor = rule != null
                        ? Color.FromArgb(255, 224, 224)   // 规则项：淡红边框提示点击可删规则
                        : Color.FromArgb(218, 235, 255);
                    item.FlatAppearance.MouseDownBackColor = Color.FromArgb(190, 220, 250);
                    item.FlatAppearance.MouseOverBackColor = Color.FromArgb(238, 246, 255);

                    string tooltip;
                    if (rule != null)
                    {
                        tooltip = $"规则隐藏：{button.DisplayText}";
                        if (!string.IsNullOrWhiteSpace(button.ProcessName))
                            tooltip += $"\n进程：{button.ProcessName}";
                        tooltip += "\n点击可删除规则并恢复图标";
                    }
                    else
                    {
                        tooltip = string.IsNullOrWhiteSpace(button.ProcessName)
                            ? button.DisplayText
                            : $"{button.DisplayText}\n进程：{button.ProcessName}";
                    }
                    _toolTip.SetToolTip(item, tooltip);
                    item.CheckedChanged += OnIconCheckedChanged;
                    _iconPanel.Controls.Add(item);
                }

                foreach (TrayButton button in buttons.OrderBy(x => x.Area).ThenBy(x => x.DisplayText))
                    AddGridItem(button, RuleForButton(button), _iconCache[button.StableKey]);

                // [RULE-GRID] 规则对应的按钮已经消失时，用规则信息补一个灰色/缓存图标格子，
                // 保证用户仍能在主窗口点它删除规则。
                foreach (HideRule rule in _rules)
                {
                    if (buttons.Any(b => LooselyRelated(rule, b)))
                        continue;

                    if (!_iconCache.TryGetValue(rule.StableKey, out Bitmap? image))
                    {
                        string hint = string.IsNullOrWhiteSpace(rule.ProcessName)
                            ? (HideRule.NormalizeText(rule.Text)
                                .Split(new[] { ' ', '\t', '\r', '\n' }, StringSplitOptions.RemoveEmptyEntries)
                                .FirstOrDefault() ?? string.Empty)
                            : rule.ProcessName;
                        Icon? fallback = NativeTray.TryGetIconByProcessHint(hint);
                        image = fallback == null
                            ? SystemIcons.Application.ToBitmap()
                            : CreateIconImage(fallback);
                        fallback?.Dispose();
                        _ownedImages.Add(image);
                        _iconCache[rule.StableKey] = image;
                    }

                    var ghost = new TrayButton(
                        IntPtr.Zero, 0, -1, IntPtr.Zero,
                        rule.Area, rule.Text, true, rule.ProcessName);
                    AddGridItem(ghost, rule, image);
                }
            }
            finally
            {
                _suspendIconEvents = false;
            }
        }

        private static Bitmap CreateIconImage(Icon icon)
        {
            var source = icon.ToBitmap();
            var target = new Bitmap(32, 32, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
            using (var graphics = Graphics.FromImage(target))
            {
                graphics.Clear(Color.Transparent);
                graphics.InterpolationMode = System.Drawing.Drawing2D.InterpolationMode.HighQualityBicubic;
                graphics.PixelOffsetMode = System.Drawing.Drawing2D.PixelOffsetMode.HighQuality;
                graphics.DrawImage(source, new Rectangle(0, 0, target.Width, target.Height));
            }
            source.Dispose();
            return target;
        }

        private void ClearIconButtons()
        {
            while (_iconPanel.Controls.Count > 0)
            {
                Control control = _iconPanel.Controls[0];
                _iconPanel.Controls.RemoveAt(0);
                control.Dispose();
            }
            foreach (Image image in _ownedImages)
                image.Dispose();
            _ownedImages.Clear();
            _iconCache.Clear();
        }

        private void OnIconCheckedChanged(object sender, EventArgs e)
        {
            if (_suspendIconEvents || sender is not CheckBox item || item.Tag is not GridItem grid)
                return;

            // [RULE-GRID] 规则项：点击即删除规则并恢复图标，不再走普通隐藏/显示流程。
            if (grid.Rule != null)
            {
                RemoveRuleFromGrid(grid, item);
                return;
            }

            TrayButton button = grid.Button;
            bool hide = !item.Checked;
            if (hide && string.IsNullOrWhiteSpace(button.Text))
            {
                SetItemChecked(item, true);
                _status.Text = "这个按钮没有可匹配的名称，已安全跳过。";
                return;
            }

            bool isOverflow = NativeTray.IsOverflowButton(button);
            if (hide && isOverflow && NativeTray.OverflowVisible())
            {
                SetItemChecked(item, true);
                _status.Text = "请先关闭任务栏的「^ 展开区」，再移除其中的图标（否则会闪烁）。";
                return;
            }

            if (hide)
            {
                // [DEL-FIX] 展开区按钮从工具栏删除才能紧凑排布；任务栏按钮仍只隐藏。
                DialogResult choice = MessageBox.Show(
                    this,
                    isOverflow
                        ? "展开区图标将从工具栏移除（这样排版才会紧凑自然）。\n\n" +
                          "是   = 移除并保存为规则（重启后自动移除）\n" +
                          "否   = 仅本次临时移除\n" +
                          "取消 = 不移除\n\n" +
                          "注意：恢复需点击主窗口“重启资源管理器”，或勾选“退出时重启资源管理器”（任务栏闪一下，约 3–5 秒）。"
                        : "只会隐藏这个托盘按钮，不会结束所属进程。\n\n" +
                          "是   = 隐藏并保存为规则（重启后自动隐藏）\n" +
                          "否   = 本次临时隐藏（退出程序后不保留）\n" +
                          "取消 = 不隐藏",
                    isOverflow ? "确认移除" : "确认隐藏",
                    MessageBoxButtons.YesNoCancel,
                    MessageBoxIcon.Information,
                    MessageBoxDefaultButton.Button3);
                if (choice == DialogResult.Cancel)
                {
                    SetItemChecked(item, true);
                    return;
                }
                _lastHideChoice = choice;
            }

            try
            {
                bool ok = isOverflow && hide
                    ? NativeTray.DeleteButton(button)
                    : NativeTray.SetHidden(button, hide);
                if (!ok)
                {
                    SetItemChecked(item, !hide);
                    _status.Text = "Explorer 没有接受这次状态更改。目标图标保持原状。";
                    return;
                }

                if (hide)
                {
                    if (isOverflow)
                    {
                        if (!_deletedButtons.Any(x => x.StableKey == button.StableKey))
                            _deletedButtons.Add(button);
                        RuleStore.MarkDeleted();
                    }
                    else
                    {
                        TrackHidden(button);
                    }
                    // [CHANGE] 选择"是"时把规则写入配置并加入内存集合。
                    bool saveRule = _lastHideChoice == DialogResult.Yes;
                    if (saveRule)
                    {
                        var rule = new HideRule
                        {
                            Area = button.Area,
                            Text = button.Text,
                            ProcessName = button.ProcessName
                        };
                        if (!_rules.Any(r => r.Matches(button.Area, button.Text, button.ProcessName)))
                            _rules.Add(rule);
                        _hiddenKeys.Add(rule.StableKey);
                        if (!RuleStore.SaveRules(_rules))
                            _status.Text = "警告：规则文件保存失败，本次隐藏仍有效但重启后不会恢复。";
                    }
                    UpdateReapplyTimer();
                    if (_status.Text.IndexOf("警告", StringComparison.Ordinal) < 0)
                        _status.Text = saveRule
                            ? $"已{(isOverflow ? "移除" : "隐藏")}并保存规则（共 {_rules.Count} 条）；所属进程仍在运行。"
                            : $"已临时{(isOverflow ? "移除" : "隐藏")}（未写入规则，重启后不保留）。";
                    Populate(NativeTray.Enumerate());
                    MaybeExitAfterHide(isOverflow ? 0 : 1, isOverflow ? 1 : 0);
                }
                else
                {
                    UntrackHidden(button);
                    _status.Text = $"已恢复；当前仍隐藏 {ActiveHiddenCount} 个图标。";
                }

                _restoreButton.Enabled = _changedButtons.Count > 0 || _deletedButtons.Count > 0;
            }
            catch (Exception ex)
            {
                SetItemChecked(item, !hide);
                _status.Text = ex.Message;
            }
        }

        // [RULE-GRID] 点击规则格子：确认后删规则、恢复按钮、刷新网格。
        private void RemoveRuleFromGrid(GridItem grid, CheckBox item)
        {
            HideRule rule = grid.Rule!;
            bool needManualRestart = NativeTray.IsOverflowButton(grid.Button) && HasPendingDeletedButtons();
            DialogResult ret = MessageBox.Show(
                this,
                needManualRestart
                    ? "该图标已被规则从展开区移除。\n\n" +
                      "是 = 删除这条规则；随后点击“重启资源管理器”恢复展开区图标\n" +
                      "否 = 不做改动"
                    : "该图标由规则隐藏。\n\n" +
                      "是 = 删除这条规则并恢复显示\n" +
                      "否 = 不做改动",
                "移除这条规则",
                MessageBoxButtons.YesNo,
                MessageBoxIcon.Question,
                MessageBoxDefaultButton.Button2);

            if (ret != DialogResult.Yes)
            {
                SetItemChecked(item, grid.WasChecked);
                return;
            }

            _rules.Remove(rule);
            RuleStore.SaveRules(_rules);
            _hiddenKeys.Remove(rule.StableKey);
            _changedButtons.RemoveAll(x =>
                x.StableKey == rule.StableKey || LooselyRelated(rule, x));

            // [MANUAL-RESTART] 删规则本身不重启 explorer；普通隐藏位可直接恢复，
            // 展开区删除项留给 manual 按钮统一处理。
            if (!needManualRestart && grid.Button.Toolbar != IntPtr.Zero)
            {
                try { NativeTray.SetHidden(grid.Button, false); }
                catch { /* Explorer 可能已重建工具栏，忽略 */ }
            }

            UpdateReapplyTimer();
            _status.Text = needManualRestart
                ? $"已删除规则（剩余 {_rules.Count} 条）；请点击“重启资源管理器”恢复展开区图标。"
                : $"已删除该图标的规则并恢复显示（剩余 {_rules.Count} 条）。";
            try { Populate(NativeTray.Enumerate()); }
            catch { /* 任务栏暂时不可用时规则已删除，下次扫描会刷新 */ }
        }

        // [CHANGE] 保存最近一次隐藏确认的选择，供 OnIconCheckedChanged 判断是否需要持久化。
        private DialogResult _lastHideChoice = DialogResult.None;

        private void SetItemChecked(CheckBox item, bool value)
        {
            _suspendIconEvents = true;
            try { item.Checked = value; }
            finally { _suspendIconEvents = false; }
        }

        private void TrackHidden(TrayButton button)
        {
            _hiddenKeys.Add(button.StableKey);
            if (!_changedButtons.Any(x =>
                    x.Toolbar == button.Toolbar &&
                    x.CommandId == button.CommandId &&
                    x.StableKey == button.StableKey))
            {
                _changedButtons.Add(button);
            }
        }

        private void UntrackHidden(TrayButton button)
        {
            _hiddenKeys.Remove(button.StableKey);
            _changedButtons.RemoveAll(x => x.StableKey == button.StableKey);
        }

        // [MANUAL-RESTART] 是否存在“只能靠重启 explorer 才能恢复”的展开区图标。
        // 标记文件在启动后也有效，避免上次异常退出后丢失提示。
        private bool HasPendingDeletedButtons()
        {
            return _deletedButtons.Count > 0 || RuleStore.HasStaleDeletedMarker();
        }

        // [MANUAL-RESTART] 唯一会真正重启 explorer 的入口，必须由用户点击触发。
        private void ManualRestartExplorer()
        {
            DialogResult confirm = MessageBox.Show(
                this,
                "会强制结束并重启 explorer.exe：任务栏和桌面会闪一下，未保存的资源管理器窗口可能关闭。\n\n" +
                "用于恢复从托盘展开区移除的图标；其余规则会在任务栏重建后自动重新应用。\n\n" +
                "确定现在重启吗？",
                "手动重启资源管理器",
                MessageBoxButtons.YesNo,
                MessageBoxIcon.Warning,
                MessageBoxDefaultButton.Button2);
            if (confirm != DialogResult.Yes)
                return;

            _restartExplorerButton.Enabled = false;
            _status.Text = "正在重启资源管理器，请稍候……";
            Application.DoEvents();

            System.Threading.Tasks.Task.Run(() =>
            {
                bool ok = NativeTray.RestartExplorer();
                if (IsHandleCreated && !IsDisposed)
                {
                    BeginInvoke(new Action(() =>
                    {
                        _restartExplorerButton.Enabled = true;
                        _status.Text = ok
                            ? "资源管理器已重启；如有规则，程序会自动重新应用。"
                            : "资源管理器重启可能未完成；请检查任务栏，必要时再点一次。";
                    }));
                }
            });
        }

        // [AUTO-EXIT] 勾选时先确认用户能找到程序，并知道如何恢复图标。
        private void OnExitAfterHideCheckedChanged(object? sender, EventArgs e)
        {
            if (_exitAfterHide.Checked && !_settings.ExitAfterHide && !ConfirmAutoExitOption())
            {
                _exitAfterHide.CheckedChanged -= OnExitAfterHideCheckedChanged;
                _exitAfterHide.Checked = false;
                _exitAfterHide.CheckedChanged += OnExitAfterHideCheckedChanged;
                return;
            }

            _settings.ExitAfterHide = _exitAfterHide.Checked;
            RuleStore.SaveSettings(_settings);
            _status.Text = _exitAfterHide.Checked
                ? "已启用完成隐藏后退出；自动退出时不会恢复图标或重启资源管理器。"
                : "已关闭完成隐藏后退出；程序会保持运行。";
        }

        private bool ConfirmAutoExitOption()
        {
            string startupInfo = StartupShortcutExists()
                ? $"开机自启快捷方式：{StartupShortcutPath}"
                : "当前未启用开机自启；可从下面的路径重新打开。";
            string message =
                "启用后，每完成一次成功隐藏/移除，本程序会自动退出，不会留在托盘。\n\n" +
                $"程序位置：\n{Application.ExecutablePath}\n{startupInfo}\n\n" +
                "需要恢复图标时：\n" +
                "1. 从上述位置重新打开本程序，点击“重启资源管理器”；\n" +
                "2. 或自行重启资源管理器/电脑。\n\n" +
                "确定启用吗？";
            return MessageBox.Show(
                this,
                message,
                "确认启用“完成隐藏后退出程序”",
                MessageBoxButtons.YesNo,
                MessageBoxIcon.Warning,
                MessageBoxDefaultButton.Button2) == DialogResult.Yes;
        }

        // [AUTO-EXIT] 成功隐藏后按设置退出；自动退出不能恢复图标或重启 explorer。
        private void MaybeExitAfterHide(int hidden, int deleted)
        {
            if (!_settings.ExitAfterHide || _autoExitPending || hidden + deleted <= 0)
                return;

            _autoExitPending = true;
            _status.Text += " 隐藏完成，程序即将退出。";
            BeginInvoke(new Action(() =>
            {
                if (IsDisposed || !IsHandleCreated)
                    return;
                _exitRequested = true;
                Close();
            }));
        }

        // [CHANGE] 恢复时可选择是否清除规则
        private void RestoreAll(bool clearRules)
        {
            RunUiAction(() =>
            {
                _timer.Enabled = false;
                _keepHidden.Checked = false;
                int restored = RestoreChangedButtons();
                _hiddenKeys.Clear();
                _transientHiddenKeys.Clear();
                _changedButtons.Clear();
                bool needManualRestart = HasPendingDeletedButtons();

                if (clearRules && _rules.Count > 0)
                {
                    _rules.Clear();
                    _hiddenKeys.Clear();
                    RuleStore.SaveRules(_rules);
                }

                _restoreButton.Enabled = false;
                _status.Text = needManualRestart
                    ? (clearRules
                        ? $"已恢复 {restored} 个按钮并清除全部规则；展开区图标请点击“重启资源管理器”恢复。"
                        : $"已恢复 {restored} 个按钮；展开区图标请点击“重启资源管理器”恢复。规则仍保留。")
                    : (clearRules
                        ? $"已请求恢复 {restored} 个按钮并清除全部规则。正在重新扫描。"
                        : $"已请求恢复 {restored} 个按钮；规则仍保留。正在重新扫描。");
                UpdateReapplyTimer();
                Populate(NativeTray.Enumerate());
            });
        }

        private int RestoreChangedButtons()
        {
            int restored = 0;
            foreach (TrayButton button in _changedButtons.AsEnumerable().Reverse())
            {
                try
                {
                    if (NativeTray.SetHidden(button, false))
                        restored++;
                }
                catch
                {
                    // Explorer 可能已重启，继续恢复其余快照
                }
            }
            return restored;
        }

        // ========== [CHANGE] 启动自动应用规则 + 定时重应用 ==========

        private void ApplyStartupRules()
        {
            try
            {
                if (_rules.Count == 0)
                {
                    _startupTimer.Stop();
                    return;
                }

                var buttons = NativeTray.Enumerate();
                var (hidden, deleted, deferred) = ApplyRulesToVisibleButtons(buttons);
                Populate(buttons);
                _startupTimer.Stop();
                _startupRetryCount = 0;
                _status.Text = $"启动自动应用完成：隐藏 {hidden} 个，从展开区移除 {deleted} 个。" +
                    (deferred > 0 ? $"另有 {deferred} 个待展开区关闭后生效。" : string.Empty) +
                    (HasPendingDeletedButtons() ? " 如需恢复展开区图标，请点击“重启资源管理器”。" : string.Empty);
                if (hidden + deleted > 0)
                {
                    Populate(NativeTray.Enumerate());
                    MaybeExitAfterHide(hidden, deleted);
                }
            }
            catch (Exception ex)
            {
                _startupRetryCount++;
                if (_startupRetryCount >= MaxStartupRetries)
                {
                    _startupTimer.Stop();
                    _status.Text = $"启动自动应用失败（已重试 {_startupRetryCount} 次）：{ex.Message}。请手动点击“扫描图标”。";
                }
                else
                {
                    _startupTimer.Interval = 5000;
                    _status.Text = $"任务栏尚未就绪，{_startupRetryCount}/{MaxStartupRetries} 次重试中：{ex.Message}";
                }
            }
        }

        // [DEL-FIX] 应用规则：任务栏按钮设隐藏位；展开区按钮删除。
        // 展开区打开时推迟删除，避免用户看到图标消失的过程（闪烁）。
        private (int Hidden, int Deleted, int Deferred) ApplyRulesToVisibleButtons(
            IReadOnlyList<TrayButton>? buttons = null)
        {
            int hidden = 0;
            int deleted = 0;
            int deferred = 0;
            buttons ??= NativeTray.Enumerate();
            bool overflowOpen = NativeTray.OverflowVisible();

            foreach (TrayButton button in buttons)
            {
                if (button.IsHidden || !_rules.Any(r =>
                        r.Matches(button.Area, button.Text, button.ProcessName)))
                    continue;

                if (NativeTray.IsOverflowButton(button))
                {
                    if (overflowOpen)
                    {
                        deferred++;
                        continue;
                    }
                    if (NativeTray.DeleteButton(button))
                    {
                        if (!_deletedButtons.Any(x => x.StableKey == button.StableKey))
                            _deletedButtons.Add(button);
                        RuleStore.MarkDeleted();
                        deleted++;
                    }
                    continue;
                }

                if (NativeTray.SetHidden(button, true))
                {
                    TrackHidden(button);
                    hidden++;
                }
            }
            _overflowPending = deferred > 0;
            return (hidden, deleted, deferred);
        }

        // [DEL-FIX] 展开区由打开变为关闭时，补做此前推迟的删除。
        private void OnOverflowTimerTick()
        {
            try
            {
                bool visible = NativeTray.OverflowVisible();
                if (_overflowWasVisible && !visible && _rules.Count > 0)
                {
                    var (hidden, deleted, _) = ApplyRulesToVisibleButtons();
                    if (deleted > 0)
                        _status.Text = $"展开区已关闭，按规则移除 {deleted} 个图标。";
                    Populate(NativeTray.Enumerate());
                    MaybeExitAfterHide(hidden, deleted);
                }
                _overflowWasVisible = visible;
            }
            catch { /* 任务栏暂时不可用，下一轮再试 */ }
        }

        // [DEL-FIX] Explorer 重建后的延时处理：托盘图标已在 WndProc 里恢复，
        // 这里等各程序重新注册完图标后再扫描并重新应用规则。
        private void OnTaskbarRebuilt()
        {
            _taskbarTimer.Stop();
            try
            {
                var buttons = NativeTray.Enumerate();
                var (hidden, deleted, deferred) = ApplyRulesToVisibleButtons(buttons);
                Populate(buttons);
                _status.Text = $"任务栏已重建：隐藏 {hidden} 个，从展开区移除 {deleted} 个。" +
                    (deferred > 0 ? $"另有 {deferred} 个待展开区关闭后生效。" : string.Empty);
                MaybeExitAfterHide(hidden, deleted);
            }
            catch (Exception ex)
            {
                _status.Text = $"任务栏重建后重新应用失败：{ex.Message}";
            }
        }

        private void ReapplyHiddenRules()
        {
            if (_rules.Count == 0 && _hiddenKeys.Count == 0)
                return;

            try
            {
                int hidden = 0;
                int deleted = 0;

                // [CHANGE] 合并持久规则与本次临时规则的键集合
                var keys = new HashSet<string>(_hiddenKeys, StringComparer.Ordinal);
                foreach (HideRule rule in _rules)
                    keys.Add(rule.StableKey);

                bool overflowOpen = NativeTray.OverflowVisible();
                foreach (TrayButton button in NativeTray.Enumerate())
                {
                    if (button.IsHidden ||
                        !(keys.Contains(button.StableKey) ||
                          _rules.Any(r => r.Matches(button.Area, button.Text, button.ProcessName))))
                        continue;

                    if (NativeTray.IsOverflowButton(button))
                    {
                        if (overflowOpen)
                        {
                            _overflowPending = true;
                            continue;
                        }
                        if (NativeTray.DeleteButton(button))
                        {
                            if (!_deletedButtons.Any(x => x.StableKey == button.StableKey))
                                _deletedButtons.Add(button);
                            RuleStore.MarkDeleted();
                            deleted++;
                        }
                        continue;
                    }

                    if (NativeTray.SetHidden(button, true))
                    {
                        TrackHidden(button);
                        hidden++;
                    }
                }
                MaybeExitAfterHide(hidden, deleted);
            }
            catch (Exception ex)
            {
                // [DEL-FIX] 持久规则不能被一次读取失败永久停掉，下一轮再试。
                _status.Text = $"自动检查本轮失败，下一轮重试：{ex.Message}";
            }
        }

        private void UpdateReapplyTimer()
        {
            // [DEL-FIX] 持久规则必须始终自动重应用：Argus 等程序会把托盘图标重新注册，
            // 只删一次会复活。复选框只额外控制"本次临时隐藏"是否自动重应用。
            _timer.Enabled = _rules.Count > 0 || _keepHidden.Checked;
        }

        // [FIX-X] 必须是 override，之前只是同名私有方法，从未被 WinForms 调用，
        // 导致点 X 真退出。现在 X 只隐藏到托盘，只有托盘菜单退出才真正结束。
        protected override void OnFormClosing(FormClosingEventArgs e)
        {
            if (!_exitRequested && e.CloseReason == CloseReason.UserClosing)
            {
                e.Cancel = true;
                Hide();
                return;
            }

            _timer.Enabled = false;
            _startupTimer.Enabled = false;
            _taskbarTimer.Enabled = false;
            _overflowTimer.Enabled = false;

            // [CHANGE] 按设置决定退出时是否恢复本次隐藏。
            // [AUTO-EXIT] 隐藏后自动退出属于例外：必须保持隐藏状态，不能恢复。
            if (_settings.RestoreOnExit && !_autoExitPending)
                RestoreChangedButtons();

            // [MANUAL-RESTART] 启动时永不自动重启。退出时只有显式勾选，
            // 且确实存在从展开区移除、需要靠 explorer 重建恢复的图标，才重启一次。
            // [AUTO-EXIT] 自动退出时也不能重启，否则刚隐藏的图标会被恢复/复活。
            if (_settings.RestartExplorerOnExit && !_autoExitPending && HasPendingDeletedButtons())
            {
                if (NativeTray.RestartExplorer())
                {
                    _deletedButtons.Clear();
                    RuleStore.ClearDeletedMarker();
                }
            }

            _notifyIcon.Visible = false;
            base.OnFormClosing(e);
        }

        private void RunUiAction(Action action)
        {
            try
            {
                UseWaitCursor = true;
                _scanButton.Enabled = false;
                _restoreButton.Enabled = false;
                action();
            }
            catch (Exception ex)
            {
                MessageBox.Show(this, ex.Message, "操作未完成", MessageBoxButtons.OK, MessageBoxIcon.Warning);
                _status.Text = "没有完成操作；未对目标进程进行任何处理。";
            }
            finally
            {
                UseWaitCursor = false;
                _scanButton.Enabled = true;
                _restoreButton.Enabled = _changedButtons.Count > 0 || _deletedButtons.Count > 0;
            }
        }

        protected override void Dispose(bool disposing)
        {
            if (disposing)
            {
                _notifyIcon.Visible = false;
                _notifyIcon.Dispose();
                _notifyMenu.Dispose();
                _toolTip.Dispose();
                _timer.Dispose();           // [CHANGE] 释放新增 Timer
                _startupTimer.Dispose();    // [CHANGE]
                _taskbarTimer.Dispose();    // [DEL-FIX]
                _overflowTimer.Dispose();   // [LAYOUT-FIX]
                ClearIconButtons();
            }
            base.Dispose(disposing);
        }

        #endregion
    }
}
