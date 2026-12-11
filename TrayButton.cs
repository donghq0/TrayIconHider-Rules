using System;

namespace TrayIconHider
{
    /// <summary>
    /// Snapshot of one Explorer toolbar button. The snapshot is intentionally
    /// short-lived because Explorer can rebuild the toolbar at any time.
    /// </summary>
    internal sealed class TrayButton
    {
        public TrayButton(
            IntPtr toolbar,
            int commandId,
            int imageIndex,
            IntPtr dataPointer,
            string area,
            string text,
            bool isHidden)
            : this(toolbar, commandId, imageIndex, dataPointer, area, text, isHidden, string.Empty)
        {
        }

        // [CHANGE][规则持久化] 新增带进程名的构造重载。进程名只是规则备注，不参与匹配。
        public TrayButton(
            IntPtr toolbar,
            int commandId,
            int imageIndex,
            IntPtr dataPointer,
            string area,
            string text,
            bool isHidden,
            string processName)
        {
            Toolbar = toolbar;
            CommandId = commandId;
            ImageIndex = imageIndex;
            DataPointer = dataPointer;
            Area = area;
            Text = text;
            IsHidden = isHidden;
            ProcessName = processName ?? string.Empty;
        }

        public IntPtr Toolbar { get; private set; }
        public int CommandId { get; private set; }
        public int ImageIndex { get; private set; }
        public IntPtr DataPointer { get; private set; }
        public string Area { get; private set; }
        public string Text { get; private set; }
        public bool IsHidden { get; private set; }

        // [CHANGE][规则持久化] 拥有者进程名（可能为空）。仅做备注，不参与规则匹配。
        public string ProcessName { get; private set; }

        public string DisplayText
        {
            get
            {
                return string.IsNullOrWhiteSpace(Text)
                    ? string.Format("(未提供名称，按钮 ID {0})", CommandId)
                    : Text;
            }
        }

        // [CHANGE][规则持久化] 稳定键仍是"区域 + 提示文字"，现已用于持久化规则；
        // 它只是可读的匹配键，永远不作为进程标识使用。
        public string StableKey { get { return Area + "|" + Text; } }
    }
}
