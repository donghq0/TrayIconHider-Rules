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
        private readonly CheckBox _keepHidden = new();
        private readonly Label _status = new();
        private readonly ToolTip _toolTip = new();
        // [CHANGE] 显式限定为 WinForms Timer（.NET 8 隐式 using 引入 System.Threading.Timer 导致歧义）
        private readonly System.Windows.Forms.Timer _timer = new() { Interval = 2500 };
        private readonly HashSet<string> _hiddenKeys = new(StringComparer.Ordinal);
        private readonly List<TrayButton> _changedButtons = new();
        private readonly List<Image> _ownedImages = new();
        private readonly NotifyIcon _notifyIcon;
        private readonly ContextMenuStrip _notifyMenu;
        private bool _suspendIconEvents;
        private bool _exitRequested;

        // ===== [CHANGE] 规则持久化相关字段 =====
        private readonly List<HideRule> _rules;                 // 内存中的持久化规则
        private readonly HashSet<string> _transientHiddenKeys = new(StringComparer.Ordinal); // 本次临时隐藏（不保存）
        private AppSettings _settings;                          // 程序设置
        private readonly System.Windows.Forms.Timer _startupTimer = new() { Interval = 3000 }; // [CHANGE] 启动后延时应用，失败重试
        private int _startupRetryCount;                         // 启动重试次数（防止无限轮询）
        private const int MaxStartupRetries = 10;               // 最多重试 10 次（约 50 秒）

        // ===== [CHANGE] 新增 UI 控件 =====
        private readonly Button _manageRulesButton = new();
        private readonly CheckBox _runAtStartup = new();
        private ToolStripMenuItem _restoreAllMenu = null!;      // [CHANGE] 托盘菜单"恢复全部并清除规则"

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
            secondRow.Controls.AddRange(new Control[] { _manageRulesButton, _runAtStartup });

            top.Controls.AddRange(new Control[] { _scanButton, _restoreButton, _keepHidden });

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
                Populate(NativeTray.Enumerate());
                if (_rules.Count > 0)
                {
                    int applied = ApplyRulesToVisibleButtons();
                    _status.Text = applied > 0
                        ? $"扫描完成，已按 {_rules.Count} 条规则重新隐藏 {applied} 个图标。"
                        : $"扫描完成，共 {_rules.Count} 条规则；当前无需重新应用。";
                }
                else
                {
                    _status.Text = NativeTray.IsVerticalTaskbar()
                        ? $"扫描完成，发现 {_iconPanel.Controls.Count} 个按钮。检测到任务栏停靠在屏幕侧边，Windows 会将托盘展开区竖向排列。"
                        : $"扫描完成，发现 {_iconPanel.Controls.Count} 个按钮。悬停查看名称。";
                }
            });
        }

        private void Populate(IReadOnlyList<TrayButton> buttons)
        {
            _suspendIconEvents = true;
            try
            {
                ClearIconButtons();
                foreach (TrayButton button in buttons.OrderBy(x => x.Area).ThenBy(x => x.DisplayText))
                {
                    Icon? icon = NativeTray.TryGetIcon(button);
                    Image image = icon == null
                        ? SystemIcons.Application.ToBitmap()
                        : CreateIconImage(icon);
                    if (icon != null)
                        icon.Dispose();
                    _ownedImages.Add(image);

                    bool isRuleHidden = _rules.Any(r => r.StableKey == button.StableKey);
                    bool isSelf = string.Equals(button.Text, _notifyIcon.Text, StringComparison.Ordinal);
                    var item = new CheckBox
                    {
                        Appearance = Appearance.Button,
                        AutoSize = false,
                        BackColor = Color.White,
                        Checked = !button.IsHidden,
                        Enabled = !string.IsNullOrWhiteSpace(button.Text) && !isSelf,
                        FlatStyle = FlatStyle.Flat,
                        Image = image,
                        ImageAlign = ContentAlignment.MiddleCenter,
                        Margin = new Padding(6),
                        Size = new Size(64, 64),
                        TabStop = false,
                        Tag = button,
                        Text = string.Empty,
                        UseVisualStyleBackColor = false
                    };
                    item.FlatAppearance.BorderColor = Color.FromArgb(190, 200, 215);
                    item.FlatAppearance.BorderSize = 1;
                    item.FlatAppearance.CheckedBackColor = isRuleHidden
                        ? Color.FromArgb(255, 224, 224)   // [CHANGE] 有持久规则的图标用淡红边框提示
                        : Color.FromArgb(218, 235, 255);
                    item.FlatAppearance.MouseDownBackColor = Color.FromArgb(190, 220, 250);
                    item.FlatAppearance.MouseOverBackColor = Color.FromArgb(238, 246, 255);
                    string tooltip = string.IsNullOrWhiteSpace(button.ProcessName)
                        ? button.DisplayText
                        : $"{button.DisplayText}\n进程：{button.ProcessName}";
                    _toolTip.SetToolTip(item, tooltip);
                    item.CheckedChanged += OnIconCheckedChanged;
                    _iconPanel.Controls.Add(item);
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
        }

        private void OnIconCheckedChanged(object sender, EventArgs e)
        {
            if (_suspendIconEvents || sender is not CheckBox item || item.Tag is not TrayButton button)
                return;

            bool hide = !item.Checked;
            if (hide && string.IsNullOrWhiteSpace(button.Text))
            {
                SetItemChecked(item, true);
                _status.Text = "这个按钮没有可匹配的名称，已安全跳过。";
                return;
            }

            if (hide)
            {
                // [CHANGE] 隐藏前确认，并询问是否保存为持久规则。
                DialogResult choice = MessageBox.Show(
                    this,
                    "只会隐藏这个托盘按钮，不会结束所属进程。\n\n" +
                    "是   = 隐藏并保存为规则（重启后自动隐藏）\n" +
                    "否   = 本次临时隐藏（退出程序后不保留）\n" +
                    "取消 = 不隐藏",
                    "确认隐藏",
                    MessageBoxButtons.YesNoCancel,
                    MessageBoxIcon.Information,
                    MessageBoxDefaultButton.Button3);
                if (choice == DialogResult.Cancel)
                {
                    SetItemChecked(item, true);
                    return;
                }
                // [CHANGE] 记录用户是否选择"保存为规则"
                _lastHideChoice = choice;
            }

            try
            {
                if (!NativeTray.SetHidden(button, hide))
                {
                    SetItemChecked(item, !hide);
                    _status.Text = "Explorer 没有接受这次状态更改。目标图标保持原状。";
                    return;
                }

                if (hide)
                {
                    TrackHidden(button);
                    // [CHANGE] 选择"是"时把规则写入配置并加入内存集合。
                    bool saveRule = false;
                    // 注意：choice 在 hide==false 分支中未定义，这里用局部标记传递。
                    // 由 MessageBox 的 result 赋值到字段而非局部变量，见 _lastHideChoice。
                    saveRule = _lastHideChoice == DialogResult.Yes;
                    if (saveRule)
                    {
                        var rule = new HideRule
                        {
                            Area = button.Area,
                            Text = button.Text,
                            ProcessName = button.ProcessName
                        };
                        if (!_rules.Any(r => r.StableKey == rule.StableKey))
                            _rules.Add(rule);
                        _hiddenKeys.Add(rule.StableKey);
                        if (!RuleStore.SaveRules(_rules))
                            _status.Text = "警告：规则文件保存失败，本次隐藏仍有效但重启后不会恢复。";
                    }
                    UpdateReapplyTimer();
                    if (_status.Text.IndexOf("警告", StringComparison.Ordinal) < 0)
                        _status.Text = saveRule
                            ? $"已隐藏并保存规则（共 {_rules.Count} 条）；所属进程仍在运行。"
                            : $"已临时隐藏 {ActiveHiddenCount} 个图标；所属进程仍在运行。";
                }
                else
                {
                    UntrackHidden(button);
                    _status.Text = $"已恢复；当前仍隐藏 {ActiveHiddenCount} 个图标。";
                }

                _restoreButton.Enabled = _changedButtons.Count > 0;
            }
            catch (Exception ex)
            {
                SetItemChecked(item, !hide);
                _status.Text = ex.Message;
            }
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

                if (clearRules && _rules.Count > 0)
                {
                    _rules.Clear();
                    _hiddenKeys.Clear();
                    RuleStore.SaveRules(_rules);
                }

                _restoreButton.Enabled = false;
                _status.Text = clearRules
                    ? $"已请求恢复 {restored} 个按钮并清除全部规则。正在重新扫描。"
                    : $"已请求恢复 {restored} 个按钮；规则仍保留。正在重新扫描。";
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

                ApplyRulesToVisibleButtons();
                _startupTimer.Stop();
                _startupRetryCount = 0;
                _status.Text = $"启动自动应用完成：已检查 {_rules.Count} 条规则。";
                if (_iconPanel.Controls.Count > 0)
                    Populate(NativeTray.Enumerate());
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

        private int ApplyRulesToVisibleButtons()
        {
            int applied = 0;
            foreach (TrayButton button in NativeTray.Enumerate())
            {
                if (!button.IsHidden && _rules.Any(r => r.StableKey == button.StableKey))
                {
                    if (NativeTray.SetHidden(button, true))
                    {
                        TrackHidden(button);
                        applied++;
                    }
                }
            }
            return applied;
        }

        private void ReapplyHiddenRules()
        {
            if (_rules.Count == 0 && _hiddenKeys.Count == 0)
                return;

            try
            {
                // [CHANGE] 合并持久规则与本次临时规则的键集合
                var keys = new HashSet<string>(_hiddenKeys, StringComparer.Ordinal);
                foreach (HideRule rule in _rules)
                    keys.Add(rule.StableKey);

                foreach (TrayButton button in NativeTray.Enumerate())
                {
                    if (!button.IsHidden && keys.Contains(button.StableKey))
                    {
                        if (NativeTray.SetHidden(button, true))
                            TrackHidden(button);
                    }
                }
            }
            catch (Exception ex)
            {
                _timer.Enabled = false;
                _keepHidden.Checked = false;
                _status.Text = $"自动检查已停止：{ex.Message}";
            }
        }

        private void UpdateReapplyTimer()
        {
            // [CHANGE] 保留原有"勾选即启用"语义；ReapplyHiddenRules 内部会跳过空规则。
            _timer.Enabled = _keepHidden.Checked;
        }

        private void OnFormClosing(object sender, FormClosingEventArgs e)
        {
            if (!_exitRequested && e.CloseReason == CloseReason.UserClosing)
            {
                e.Cancel = true;
                Hide();
                return;
            }

            _timer.Enabled = false;
            _startupTimer.Enabled = false;

            // [CHANGE] 按设置决定退出时是否恢复本次隐藏
            if (_settings.RestoreOnExit)
                RestoreChangedButtons();

            _notifyIcon.Visible = false;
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
                _restoreButton.Enabled = _changedButtons.Count > 0;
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
                ClearIconButtons();
            }
            base.Dispose(disposing);
        }

        #endregion
    }
}
