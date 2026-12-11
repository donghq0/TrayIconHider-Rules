# TrayIconHider-Rules — Rust 版

基于 ChisaJiang/TrayIconHider 的 Rust 重写，与仓库根目录的 C# .NET 8 版并存于 `rust/` 子目录。**安全边界与 C# 版完全一致**：不注入 DLL、不创建远程线程、不写可执行代码、不结束/重启任何进程、不修改注册表、不联网。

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
| UI 框架 | WinForms | 原生 Win32 手写窗口（`BS_OWNERDRAW` 自绘按钮） |
| 图标网格 | WinForms PictureBox 显示真实图标 | **自绘真实图标**：TRAYDATA/进程 exe 图标 → Explorer 共享 image list 降级链，悬停 tooltip 显示完整名称 |
| 隐藏确认 | 是/否/取消三选（是=存规则，否=临时隐藏） | **已对齐** 是/否/取消三选 |
| 规则管理 UI | 删除选中/清空对话框 | **已对齐** ListBox 对话框，支持单条删除、清空全部 |
| 开机自启 | 启动文件夹 `.lnk`（WScript.Shell COM） | **已对齐** 启动文件夹 `.lnk`（手写 IShellLinkW COM，无黑窗）；自动清理旧版 `.cmd` |
| 配置文件 | `%APPDATA%\TrayIconHider\rules.json` / `settings.json` | **完全相同**，两版可共用 |
| exe 体积 | 约 154 MB（自包含单文件） | 约 1 MB（GNU 工具链） |

> 说明：Rust 版已补齐此前与 C# 版的功能差距。差异主要在实现层面（无 WinForms 依赖、原生自绘、手写 COM），用户可见功能已基本对齐。

## 保持一致的部分

- 托盘按钮读取：`FindWindow(Shell_TrayWnd) → TrayNotifyWnd → ToolbarWindow32` 与 `NotifyIconOverflowWindow`，在 explorer.exe 中申请固定大小临时缓冲区（128 字节 TRAYDATA + 512 字符文本），`ReadProcessMemory` 读回后立即 `VirtualFreeEx` 释放。
- 保守策略：跳过无提示文字的按钮；不隐藏本工具自己的托盘图标。
- 隐藏操作只发送 `TB_HIDEBUTTON` 改变按钮状态位。
- 启动延时 3 秒应用规则，失败每 5 秒重试、最多 10 次；每 2.5 秒定时重应用覆盖图标重建。
- 托盘菜单：打开窗口、恢复本次隐藏、恢复全部并清除规则、退出。
- 退出时是否恢复由 `settings.json` 的 `restoreOnExit` 决定（默认 true）。

## 模块

- `win32.rs`：手写 Win32 FFI 声明（user32/kernel32/gdi32/comctl32/shell32/ole32）。
- `native.rs`：托盘枚举与隐藏、图标提取降级链（`get_icon`，对应 `NativeTray.cs` 的 `TryGetIcon`）。
- `rules.rs`：规则/设置读写（对应 `RuleStore.cs`）。
- `autostart.rs`：开机自启（启动文件夹 `.lnk`，手写 IShellLinkW COM）。
- `ui.rs`：Win32 窗口、按钮行、自绘图标网格 + tooltip、规则管理对话框、托盘菜单、定时器。
- `main.rs`：入口。

## 图标提取的安全边界

`get_icon` 的图标获取与 C# 版完全一致：先从 explorer 只读地读回 128 字节 TRAYDATA，尝试用拥有者进程的 exe 图标或 `CopyIcon` 复制句柄；失败时通过 `TB_GETIMAGELIST` 从 Explorer 共享 image list 用 `ImageList_GetIcon` 取副本。全程只读/复制，不写任何其他进程内存，不注入、不结束进程。所有复制出的 HICON 在网格重建与程序退出时由 `DestroyIcon` 配对释放。
