# TrayIconHider-Rules — Rust 版

基于 ChisaJiang/TrayIconHider 的 Rust 重写，与仓库根目录的 C# .NET 8 版并存于 `rust/` 子目录。**安全边界与 C# 版完全一致**：不注入 DLL、不创建远程线程、不写可执行代码、不修改注册表、不联网；唯一会结束并重启的进程是用户主动点击“重启资源管理器”或显式勾选“退出时重启资源管理器”时的 explorer.exe。

## 构建

```bash
# 需要 Rust 工具链；本机实测使用 x86_64-pc-windows-gnu（MinGW-w64）
cargo build --release
# 产物：target/release/TrayIconHider-Rules.exe（约 1 MB，GNU 工具链静态链接大部分运行时）
# 交付副本：rust/bin/TrayIconHider-Rules.exe
```

国内镜像可在 `.cargo/config.toml` 中配置 rsproxy（仓库已附带）。

## 与 C# 版的差异

| 项目 | C# 版（根目录） | Rust 版（本目录） |
|---|---|---|
| UI 框架 | WinForms | 原生 Win32 手写窗口 + `WM_PAINT` 自绘 |
| 图标网格 | 图标在上、名称在下 | **已对齐** 图标在上、名称在下；GHelper 这类动态长文本显示进程名；规则项淡红底；悬停 tooltip |
| 隐藏确认 | 是/否/取消三选（是=存规则，否=临时隐藏） | **已对齐** 是/否/取消三选 |
| 规则管理 UI | 删除选中/清空对话框 | **已对齐** ListBox 对话框，按规则键删除（不受排序影响），支持清空全部 |
| 开机自启 | 启动文件夹 `.lnk`（WScript.Shell COM） | **已对齐** 启动文件夹 `.lnk`（手写 IShellLinkW COM，无黑窗）；自动清理旧版 `.cmd` |
| 重启资源管理器 | 手动按钮 + 退出时可选 | **已对齐** 手动按钮（后台线程，确认弹窗）+ `restartExplorerOnExit`，启动/恢复/删规则均不自动重启 |
| 完成隐藏后退出 | 勾选项 + 确认弹窗 | **已对齐** `exitAfterHide`，成功隐藏/移除后退出，不还原图标、不重启 explorer |
| 临时隐藏重应用 | “图标重新出现时再次隐藏”复选框 | **已对齐** 有持久规则时默认勾选，只额外控制临时隐藏 |
| 配置文件 | `%APPDATA%\TrayIconHider\rules.json` / `settings.json` | **完全相同**，两版可共用（含 `restoreOnExit`、`exitAfterHide`、`restartExplorerOnExit`、`clearRulesOnRestore`） |
| exe 体积 | 约 154 MB（旧自包含单文件） | 约 1 MB（GNU 工具链） |

> 说明：Rust 版已同步 C# 版的用户可见功能。差异只在实现层面（无 WinForms 依赖、原生自绘、手写 COM），并已处理 DPI 缩放，使控件与网格比例一致。

## 保持一致的部分

- 托盘按钮读取：`FindWindow(Shell_TrayWnd) → TrayNotifyWnd → ToolbarWindow32` 与 `NotifyIconOverflowWindow`，在 explorer.exe 中申请固定大小临时缓冲区（128 字节 TRAYDATA + 512 字符文本），`ReadProcessMemory` 读回后立即 `VirtualFreeEx` 释放。
- 保守策略：跳过既无提示文字又查不到进程的按钮；不隐藏本工具自己的托盘图标。
- 任务栏图标用 `TB_HIDEBUTTON` 改状态位；展开区图标用 `TB_DELETEBUTTON` 删除，让 Explorer 按剩余数量自然排版，无空白、无闪烁。
- 启动延时 3 秒应用规则，失败每 5 秒重试、最多 10 次；有规则或勾选“图标重新出现时再次隐藏”时每 2.5 秒重应用。
- 托盘菜单：打开窗口、恢复本次隐藏、恢复全部并清除规则、退出。
- 退出行为：`restoreOnExit` 控制是否还原本次隐藏；`restartExplorerOnExit` 仅在有展开区删除项时于退出重启一次；`exitAfterHide` 完成隐藏后直接退出且不还原/不重启。过期删除标记只提示，不再启动时自动重启 explorer。

## 模块

- `win32.rs`：手写 Win32 FFI 声明（user32/kernel32/gdi32/comctl32/shell32/ole32）。
- `native.rs`：托盘枚举与隐藏、图标提取降级链（`get_icon`，对应 `NativeTray.cs` 的 `TryGetIcon`）。
- `rules.rs`：规则/设置读写（对应 `RuleStore.cs`）。
- `autostart.rs`：开机自启（启动文件夹 `.lnk`，手写 IShellLinkW COM）。
- `ui.rs`：Win32 窗口、按钮行、自绘图标网格 + tooltip、规则管理对话框、托盘菜单、定时器。
- `main.rs`：入口。

## 图标提取的安全边界

`get_icon` 的图标获取与 C# 版完全一致：先从 explorer 只读地读回 128 字节 TRAYDATA，尝试用拥有者进程的 exe 图标或 `CopyIcon` 复制句柄；失败时通过 `TB_GETIMAGELIST` 从 Explorer 共享 image list 用 `ImageList_GetIcon` 取副本。全程只读/复制，不写任何其他进程内存，不注入、不结束进程。所有复制出的 HICON 在网格重建与程序退出时由 `DestroyIcon` 配对释放。
