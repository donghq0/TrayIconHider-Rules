using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Diagnostics; // [RULE-GRID] 规则项按进程名兜底取图标
using System.Drawing;
using System.IO; // [CHANGE][规则持久化] 用于从进程路径中提取文件名作为规则备注
using System.Linq;
using System.Runtime.InteropServices;
using System.Text;

namespace TrayIconHider
{
/// <summary>
/// Reads and changes the legacy Windows notification-area toolbars.
///
/// Windows 10 does not expose a public API for hiding another process's
/// notification icon. The implementation therefore uses the toolbar messages
/// that Explorer already supports, while keeping the operation limited to the
/// notification-area windows.
/// </summary>
internal static class NativeTray
{
    private const uint PROCESS_VM_OPERATION = 0x0008;
    private const uint PROCESS_VM_READ = 0x0010;
    private const uint PROCESS_VM_WRITE = 0x0020;
    private const uint PROCESS_QUERY_LIMITED_INFORMATION = 0x1000;
    private const uint MEM_COMMIT = 0x1000;
    private const uint MEM_RESERVE = 0x2000;
    private const uint MEM_RELEASE = 0x8000;
    private const uint PAGE_READWRITE = 0x04;
    private const int TrayDataBytes64 = 128;

    private const uint TB_BUTTONCOUNT = 0x0418;
    private const uint TB_GETBUTTON = 0x0417;
    private const uint TB_GETBUTTONTEXTW = 0x044B;
    private const uint TB_HIDEBUTTON = 0x0404;
    private const uint TB_DELETEBUTTON = 0x0416;
    private const uint TB_AUTOSIZE = 0x0421;
    private const uint TB_GETIMAGELIST = 0x0431;
    private const byte TBSTATE_HIDDEN = 0x08;
    private const uint ILD_NORMAL = 0x00000000;
    private const int TextCharacters = 512;

    [StructLayout(LayoutKind.Sequential)]
    private struct Rect
    {
        public int Left;
        public int Top;
        public int Right;
        public int Bottom;

        public int Width { get { return Right - Left; } }
        public int Height { get { return Bottom - Top; } }
    }

    [StructLayout(LayoutKind.Sequential)]
    private struct TBBUTTON64
    {
        public int iBitmap;
        public int idCommand;
        public byte fsState;
        public byte fsStyle;
        public byte bReserved0;
        public byte bReserved1;
        public byte bReserved2;
        public byte bReserved3;
        public IntPtr dwData;
        public IntPtr iString;
    }

    public static IReadOnlyList<TrayButton> Enumerate()
    {
        EnsureSupportedArchitecture();
        var result = new List<TrayButton>();

        IntPtr taskbar = FindWindow("Shell_TrayWnd", null);
        if (taskbar == IntPtr.Zero)
            throw new InvalidOperationException("找不到 Windows 任务栏。请确认 explorer.exe 正在运行。");

        // Scope the search to TrayNotifyWnd. Searching the whole taskbar could
        // accidentally find the toolbar that owns normal taskbar app buttons.
        IntPtr trayNotify = FindDescendant(taskbar, "TrayNotifyWnd");
        IntPtr mainToolbar = trayNotify == IntPtr.Zero
            ? IntPtr.Zero
            : FindDescendant(trayNotify, "ToolbarWindow32");
        if (mainToolbar != IntPtr.Zero)
            result.AddRange(ReadToolbar(mainToolbar, "任务栏"));

        // The overflow window is the area opened by the taskbar's ^ button.
        // It is a separate Explorer window, so it must be scanned independently.
        IntPtr overflow = FindWindow("NotifyIconOverflowWindow", null);
        if (overflow != IntPtr.Zero)
        {
            IntPtr overflowToolbar = FindDescendant(overflow, "ToolbarWindow32");
            if (overflowToolbar != IntPtr.Zero && overflowToolbar != mainToolbar)
                result.AddRange(ReadToolbar(overflowToolbar, "^ 展开区"));
        }

        if (mainToolbar == IntPtr.Zero && result.Count == 0)
        {
            throw new InvalidOperationException(
                "没有找到 Windows 10 通知区域工具栏。工具已停止，没有执行隐藏操作。");
        }

        return result;
    }

    public static bool IsVerticalTaskbar()
    {
        IntPtr taskbar = FindWindow("Shell_TrayWnd", null);
        if (taskbar == IntPtr.Zero || !GetWindowRect(taskbar, out Rect rect))
            return false;

        // A side-docked taskbar is tall and narrow. Windows intentionally lays
        // out its notification overflow vertically in that orientation.
        return rect.Height > rect.Width;
    }

    public static bool SetHidden(TrayButton button, bool hidden)
    {
        // TB_HIDEBUTTON changes only the toolbar button state. It does not send
        // a close/terminate request to the process that owns the icon.
        if (!IsWindow(button.Toolbar))
            return false;

        IntPtr result = SendMessage(
            button.Toolbar,
            TB_HIDEBUTTON,
            new IntPtr(button.CommandId),
            hidden ? new IntPtr(1) : IntPtr.Zero);
        if (result == IntPtr.Zero)
            return false;

        // [DEL-FIX] 展开区打开后网格已由 Explorer 算好；额外 TB_AUTOSIZE 属于多余
        // 的重新布局请求，保持原网格即可。任务栏区仍需要重算。
        if (!IsOverflowButton(button))
            SendMessage(button.Toolbar, TB_AUTOSIZE, IntPtr.Zero, IntPtr.Zero);
        InvalidateRect(button.Toolbar, IntPtr.Zero, true);
        UpdateWindow(button.Toolbar);
        return true;
    }

    // [DEL-FIX] 展开区按钮必须从工具栏删除，而不是只设置隐藏位。
    // 原因：隐藏位会让 Explorer 下次打开展开区时按“可见数量”重新计算网格，
    // 实测 9 个隐藏 5 个会变成 4 行 × 1 列；删除后 Explorer 按剩余数量计算，
    // 排版与自然状态一致且不留空白。
    public static bool DeleteButton(TrayButton button)
    {
        if (!IsWindow(button.Toolbar))
            return false;

        int index = FindButtonIndex(button.Toolbar, button.CommandId);
        if (index < 0)
            return false;

        // 每次删除前重新按 command_id 定位，避免 Explorer 重建工具栏导致索引错位误删。
        return SendMessage(button.Toolbar, TB_DELETEBUTTON, new IntPtr(index), IntPtr.Zero) != IntPtr.Zero;
    }

    private static int FindButtonIndex(IntPtr toolbar, int commandId)
    {
        GetWindowThreadProcessId(toolbar, out uint processId);
        if (processId == 0)
            return -1;

        IntPtr process = OpenProcess(
            PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE |
            PROCESS_QUERY_LIMITED_INFORMATION,
            false, processId);
        if (process == IntPtr.Zero)
            return -1;

        int buttonSize = Marshal.SizeOf<TBBUTTON64>();
        IntPtr remote = VirtualAllocEx(
            process, IntPtr.Zero, new UIntPtr((uint)buttonSize),
            MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
        if (remote == IntPtr.Zero)
        {
            CloseHandle(process);
            return -1;
        }

        int found = -1;
        try
        {
            int count = SendMessage(toolbar, TB_BUTTONCOUNT, IntPtr.Zero, IntPtr.Zero).ToInt32();
            count = Math.Max(0, Math.Min(count, 512));
            byte[] bytes = new byte[buttonSize];
            for (int index = 0; index < count; index++)
            {
                if (SendMessage(toolbar, TB_GETBUTTON, new IntPtr(index), remote) == IntPtr.Zero)
                    continue;
                if (!ReadProcessMemory(process, remote, bytes, bytes.Length, out _))
                    continue;
                TBBUTTON64 nativeButton = BytesToStructure<TBBUTTON64>(bytes);
                if (nativeButton.idCommand == commandId)
                {
                    found = index;
                    break;
                }
            }
        }
        finally
        {
            VirtualFreeEx(process, remote, UIntPtr.Zero, MEM_RELEASE);
            CloseHandle(process);
        }
        return found;
    }

    // [DEL-FIX] 重启 explorer.exe；只结束系统外壳，不结束其他程序。
    // 必须强制结束：优雅结束时 Explorer 会保存“按钮已移除”状态，重启后图标回不来。
    public static bool RestartExplorer()
    {
        try
        {
            using var kill = Process.Start(new ProcessStartInfo("taskkill.exe", "/F /IM explorer.exe")
            {
                UseShellExecute = false,
                CreateNoWindow = true
            });
            kill?.WaitForExit(10000);
        }
        catch
        {
            // taskkill 失败也继续尝试等待/兜底启动。
        }

        System.Threading.Thread.Sleep(1500);
        if (FindWindow("Shell_TrayWnd", null) == IntPtr.Zero)
        {
            try { Process.Start(new ProcessStartInfo("explorer.exe") { UseShellExecute = true }); }
            catch { /* 系统通常会自动拉起 explorer */ }
        }

        for (int i = 0; i < 60; i++)
        {
            System.Threading.Thread.Sleep(250);
            if (FindWindow("Shell_TrayWnd", null) != IntPtr.Zero)
            {
                // 窗口回来了，但各程序重新注册托盘图标还需要几秒。
                System.Threading.Thread.Sleep(4000);
                return true;
            }
        }
        return false;
    }

    // [DEL-FIX] 展开区（NotifyIconOverflowWindow）是否当前可见。
    public static bool OverflowVisible()
    {
        IntPtr overflow = FindWindow("NotifyIconOverflowWindow", null);
        return overflow != IntPtr.Zero && IsWindowVisible(overflow);
    }

    public static bool IsOverflowButton(TrayButton button)
    {
        return button.Area.StartsWith("^", StringComparison.Ordinal);
    }

    public static Icon TryGetIcon(TrayButton button)
    {
        if (!IsWindow(button.Toolbar))
            return null;

        // The tray data record is the authoritative source for the icon that
        // the owning application registered. Prefer it over Explorer's shared
        // toolbar image list, whose entries are often placeholders.
        var trayDataIcon = TryGetTrayDataIcon(button);
        if (trayDataIcon != null)
            return trayDataIcon;

        if (button.ImageIndex < 0)
            return null;

        // Toolbar image lists are shared by Explorer. ImageList_GetIcon gives
        // us a copy of the button image without reading the target process.
        IntPtr imageList = SendMessage(
            button.Toolbar,
            TB_GETIMAGELIST,
            IntPtr.Zero,
            IntPtr.Zero);
        if (imageList == IntPtr.Zero)
            return TryGetTrayDataIcon(button);

        IntPtr iconHandle = ImageList_GetIcon(imageList, button.ImageIndex, ILD_NORMAL);
        if (iconHandle == IntPtr.Zero)
            return TryGetTrayDataIcon(button);

        try
        {
            using (var nativeIcon = Icon.FromHandle(iconHandle))
            {
                return (Icon)nativeIcon.Clone();
            }
        }
        catch (ExternalException)
        {
            // Some Explorer image-list entries are placeholders rather than
            // real icons. Fall back to the UI's default image for those rows.
            return null;
        }
        catch (ArgumentException)
        {
            return null;
        }
        finally
        {
            DestroyIcon(iconHandle);
        }
    }

    // [RULE-GRID] 规则图标兜底：按钮已经不在托盘时，按规则保存的进程名
    // （或规则文字首词，如 NVIDIA）从当前进程列表里找可执行文件图标。
    public static Icon? TryGetIconByProcessHint(string hint)
    {
        if (string.IsNullOrWhiteSpace(hint))
            return null;

        string wanted = Path.GetFileNameWithoutExtension(hint.Trim());
        if (string.IsNullOrEmpty(wanted))
            return null;

        foreach (Process process in Process.GetProcesses())
        {
            using (process)
            {
                try
                {
                    string name = process.ProcessName ?? string.Empty;
                    if (!name.Equals(wanted, StringComparison.OrdinalIgnoreCase) &&
                        !name.StartsWith(wanted, StringComparison.OrdinalIgnoreCase))
                        continue;

                    string? path = process.MainModule?.FileName;
                    if (string.IsNullOrEmpty(path))
                        continue;

                    Icon? icon = Icon.ExtractAssociatedIcon(path);
                    if (icon != null)
                        return icon;
                }
                catch
                {
                    // 受保护进程可能拒绝读取，继续找下一个候选。
                }
            }
        }
        return null;
    }

    private static Icon TryGetTrayDataIcon(TrayButton button)
    {
        if (button.DataPointer == IntPtr.Zero)
            return null;

        GetWindowThreadProcessId(button.Toolbar, out uint processId);
        if (processId == 0)
            return null;

        IntPtr process = OpenProcess(
            PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            processId);
        if (process == IntPtr.Zero)
            return null;

        try
        {
            // The legacy TRAYDATA layout has changed between Explorer builds.
            // Read only a small fixed prefix and validate each pointer-sized
            // candidate with CopyIcon instead of trusting one hard-coded offset.
            byte[] trayData = new byte[TrayDataBytes64];
            if (!ReadProcessMemory(
                    process,
                    button.DataPointer,
                    trayData,
                    trayData.Length,
                    out _))
            {
                return null;
            }

            // The executable icon is stable even when the application changes
            // its runtime tray bitmap. Prefer it for a recognizable grid item.
            var processIcon = TryGetOwnerProcessIcon(trayData);
            if (processIcon != null)
                return processIcon;

            for (int offset = 0; offset + IntPtr.Size <= trayData.Length; offset += IntPtr.Size)
            {
                long iconValue = BitConverter.ToInt64(trayData, offset);
                Icon icon = TryCloneIconHandle(new IntPtr(iconValue));
                if (icon != null)
                {
                    return icon;
                }
            }

            return null;
        }
        finally
        {
            CloseHandle(process);
        }
    }

    // [CHANGE][规则持久化] 从 TRAYDATA 固定前缀中只读地解析拥有者进程名。
    // 复用与图标提取完全相同的偏移范围和 QueryFullProcessImageName 调用，
    // 不写入任何进程内存，也不读取超过 TrayDataBytes64 的字节。
    private static string TryGetOwnerProcessName(IntPtr dataPointer)
    {
        if (dataPointer == IntPtr.Zero)
            return string.Empty;

        IntPtr taskbar = FindWindow("Shell_TrayWnd", null);
        if (taskbar == IntPtr.Zero)
            return string.Empty;
        GetWindowThreadProcessId(taskbar, out uint explorerId);
        if (explorerId == 0)
            return string.Empty;

        IntPtr explorer = OpenProcess(
            PROCESS_VM_READ | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            explorerId);
        if (explorer == IntPtr.Zero)
            return string.Empty;

        try
        {
            byte[] trayData = new byte[TrayDataBytes64];
            if (!ReadProcessMemory(explorer, dataPointer, trayData, trayData.Length, out _))
                return string.Empty;

            for (int offset = 0; offset + IntPtr.Size <= 32; offset += IntPtr.Size)
            {
                IntPtr ownerWindow = new IntPtr(BitConverter.ToInt64(trayData, offset));
                if (ownerWindow == IntPtr.Zero)
                    continue;

                GetWindowThreadProcessId(ownerWindow, out uint processId);
                if (processId == 0)
                    continue;

                IntPtr process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, processId);
                if (process == IntPtr.Zero)
                    continue;

                try
                {
                    var path = new StringBuilder(1024);
                    uint length = (uint)path.Capacity;
                    if (!QueryFullProcessImageName(process, 0, path, ref length))
                        continue;

                    return Path.GetFileName(path.ToString());
                }
                finally
                {
                    CloseHandle(process);
                }
            }

            return string.Empty;
        }
        finally
        {
            CloseHandle(explorer);
        }
    }

    private static Icon TryGetOwnerProcessIcon(byte[] trayData)
    {
        for (int offset = 0; offset + IntPtr.Size <= 32; offset += IntPtr.Size)
        {
            IntPtr ownerWindow = new IntPtr(BitConverter.ToInt64(trayData, offset));
            if (ownerWindow == IntPtr.Zero)
                continue;

            GetWindowThreadProcessId(ownerWindow, out uint processId);
            if (processId == 0)
                continue;

            IntPtr process = OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION,
                false,
                processId);
            if (process == IntPtr.Zero)
                continue;

            try
            {
                var path = new StringBuilder(1024);
                uint length = (uint)path.Capacity;
                if (!QueryFullProcessImageName(process, 0, path, ref length))
                    continue;

                try
                {
                    return Icon.ExtractAssociatedIcon(path.ToString());
                }
                catch (ArgumentException)
                {
                    // Some packaged or protected processes do not expose a
                    // normal executable icon; keep trying other candidates.
                }
            }
            finally
            {
                CloseHandle(process);
            }
        }

        return null;
    }

    private static Icon TryCloneIconHandle(IntPtr sourceIcon)
    {
        if (sourceIcon == IntPtr.Zero)
            return null;

        IntPtr copiedIcon = CopyIcon(sourceIcon);
        if (copiedIcon == IntPtr.Zero)
            return null;

        try
        {
            using (var nativeIcon = Icon.FromHandle(copiedIcon))
            {
                return (Icon)nativeIcon.Clone();
            }
        }
        catch (ExternalException)
        {
            return null;
        }
        catch (ArgumentException)
        {
            return null;
        }
        finally
        {
            DestroyIcon(copiedIcon);
        }
    }

    private static IEnumerable<TrayButton> ReadToolbar(IntPtr toolbar, string area)
    {
        GetWindowThreadProcessId(toolbar, out uint processId);
        if (processId == 0)
            yield break;

        IntPtr process = OpenProcess(
            PROCESS_VM_OPERATION | PROCESS_VM_READ | PROCESS_VM_WRITE |
            PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            processId);
        if (process == IntPtr.Zero)
            throw new Win32Exception(Marshal.GetLastWin32Error(),
                "无法读取 Explorer 托盘。请尝试以管理员身份运行本工具。");

        // TB_GETBUTTON writes a TBBUTTON into Explorer's address space. The
        // same temporary buffer is reused for the button structure and text.
        int buttonSize = Marshal.SizeOf<TBBUTTON64>();
        int bufferSize = Math.Max(buttonSize, TextCharacters * sizeof(char));
        IntPtr remoteBuffer = VirtualAllocEx(
            process,
            IntPtr.Zero,
            new UIntPtr((uint)bufferSize),
            MEM_COMMIT | MEM_RESERVE,
            PAGE_READWRITE);

        if (remoteBuffer == IntPtr.Zero)
        {
            CloseHandle(process);
            throw new Win32Exception(Marshal.GetLastWin32Error(), "无法申请临时读取缓冲区。");
        }

        try
        {
            int count = SendMessage(toolbar, TB_BUTTONCOUNT, IntPtr.Zero, IntPtr.Zero).ToInt32();
            // A corrupt or unexpected toolbar must not cause an unbounded read.
            count = Math.Max(0, Math.Min(count, 512));
            byte[] buttonBytes = new byte[buttonSize];

            for (int index = 0; index < count; index++)
            {
                IntPtr ok = SendMessage(toolbar, TB_GETBUTTON, new IntPtr(index), remoteBuffer);
                if (ok == IntPtr.Zero)
                    continue;

                if (!ReadProcessMemory(process, remoteBuffer, buttonBytes, buttonBytes.Length, out _))
                    continue;

                TBBUTTON64 nativeButton = BytesToStructure<TBBUTTON64>(buttonBytes);
                string text = ReadButtonText(toolbar, process, remoteBuffer, nativeButton.idCommand);
                bool hidden = (nativeButton.fsState & TBSTATE_HIDDEN) != 0;

                // [CHANGE][规则持久化] 读取拥有者进程名作为规则备注。读取失败时保持为空，
                // 不影响按钮枚举和隐藏操作，也不扩大原有的 128 字节读取范围。
                string processName = TryGetOwnerProcessName(nativeButton.dwData);

                yield return new TrayButton(
                    toolbar,
                    nativeButton.idCommand,
                    nativeButton.iBitmap,
                    nativeButton.dwData,
                    area,
                    text,
                    hidden,
                    processName);
            }
        }
        finally
        {
            VirtualFreeEx(process, remoteBuffer, UIntPtr.Zero, MEM_RELEASE);
            CloseHandle(process);
        }
    }

    private static string ReadButtonText(
        IntPtr toolbar,
        IntPtr process,
        IntPtr remoteBuffer,
        int commandId)
    {
        // Empty text is deliberately treated as an unsafe match by the UI.
        IntPtr lengthResult = SendMessage(
            toolbar,
            TB_GETBUTTONTEXTW,
            new IntPtr(commandId),
            remoteBuffer);
        int length = lengthResult.ToInt32();
        if (length <= 0 || length >= TextCharacters)
            return string.Empty;

        byte[] textBytes = new byte[(length + 1) * sizeof(char)];
        if (!ReadProcessMemory(process, remoteBuffer, textBytes, textBytes.Length, out _))
            return string.Empty;

        return Encoding.Unicode.GetString(textBytes).TrimEnd('\0').Trim();
    }

    private static void EnsureSupportedArchitecture()
    {
        if (!Environment.Is64BitProcess || !Environment.Is64BitOperatingSystem)
        {
            throw new PlatformNotSupportedException(
                "这个安全版本只支持 64 位 Windows 10/11，避免跨架构读取造成错误。");
        }
    }

    private static IntPtr FindDescendant(IntPtr root, string className)
    {
        // EnumChildWindows is used instead of a broad recursive taskbar search
        // so normal taskbar application buttons remain out of scope.
        IntPtr found = IntPtr.Zero;
        EnumChildWindows(root, (window, _) =>
        {
            var name = new StringBuilder(128);
            GetClassName(window, name, name.Capacity);
            if (string.Equals(name.ToString(), className, StringComparison.Ordinal))
            {
                found = window;
                return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    private static T BytesToStructure<T>(byte[] bytes) where T : struct
    {
        GCHandle handle = GCHandle.Alloc(bytes, GCHandleType.Pinned);
        try
        {
            return Marshal.PtrToStructure<T>(handle.AddrOfPinnedObject());
        }
        finally
        {
            handle.Free();
        }
    }

    private delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern IntPtr FindWindow(string lpClassName, string lpWindowName);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool EnumChildWindows(
        IntPtr hWndParent,
        EnumWindowsProc lpEnumFunc,
        IntPtr lParam);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr hWnd, StringBuilder lpClassName, int nMaxCount);

    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint lpdwProcessId);

    [DllImport("user32.dll")]
    private static extern bool IsWindow(IntPtr hWnd);

    [DllImport("user32.dll")]
    private static extern bool IsWindowVisible(IntPtr hWnd);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool InvalidateRect(
        IntPtr hWnd,
        IntPtr lpRect,
        bool erase);

    [DllImport("user32.dll")]
    private static extern bool UpdateWindow(IntPtr hWnd);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool GetWindowRect(IntPtr hWnd, out Rect rect);

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr SendMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr OpenProcess(uint access, bool inheritHandle, uint processId);

    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, SetLastError = true)]
    private static extern bool QueryFullProcessImageName(
        IntPtr process,
        uint flags,
        StringBuilder fileName,
        ref uint size);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern IntPtr VirtualAllocEx(
        IntPtr process,
        IntPtr address,
        UIntPtr size,
        uint allocationType,
        uint protect);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool VirtualFreeEx(
        IntPtr process,
        IntPtr address,
        UIntPtr size,
        uint freeType);

    [DllImport("kernel32.dll", SetLastError = true)]
    private static extern bool ReadProcessMemory(
        IntPtr process,
        IntPtr address,
        [Out] byte[] buffer,
        int size,
        out UIntPtr bytesRead);

    [DllImport("kernel32.dll")]
    private static extern bool CloseHandle(IntPtr handle);

    [DllImport("comctl32.dll", SetLastError = true)]
    private static extern IntPtr ImageList_GetIcon(
        IntPtr imageList,
        int imageIndex,
        uint flags);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool DestroyIcon(IntPtr icon);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern IntPtr CopyIcon(IntPtr icon);
}
}
