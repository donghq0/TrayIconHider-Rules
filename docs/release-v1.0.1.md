## v1.0.1 — Rust 版显示问题修复

本版只改 Rust 版，C# 版与 v1.0.0 完全一致。

### 修复

- **启动时闪一个黑色控制台窗口**：可执行文件改为 Windows GUI 子系统（`#![windows_subsystem = "windows"]`），启动过程不再出现控制台黑框。
- **托盘图标全部显示为白色空白**：原来自绘按钮走 `BS_OWNERDRAW`，`WM_DRAWITEM` 没有到达窗口过程，导致每格都是白块。现在改为在主窗口 `WM_PAINT` 里用 `DrawIconEx` 直接绘制网格，`WM_LBUTTONDOWN` 做坐标命中，图标可以正常辨认。
- **确认框三选逻辑**：是＝保存规则并隐藏，否＝仅本次隐藏，取消＝不处理。
- **开机自启**：改为手写 COM `IShellLinkW` 生成 `.lnk`（不再留下 `.cmd`）。

### 下载

| 文件 | 说明 |
| --- | --- |
| `TrayIconHider-Rules-Rust.exe` | 原生 Win32，单文件约 1 MB，无需安装任何运行时 |
| `TrayIconHider-Rules-CSharp.exe` | .NET 8 自包含单文件，体积较大但同样免安装 |

### 与 v1.0.0 标签的关系

`v1.0.0` 标签指向 `7a9e407`，落后于本版两个提交（黑框修复、图标修复），但当时 Release 里挂的 Rust 二进制已经重新上传过，所以标签与资产不完全对应。**请以本版 `v1.0.1` 为准。**

### 安全边界（未变）

- 不注入 DLL、不创建远程线程、不写其他进程的代码
- 只在 Explorer 托盘工具栏的临时缓冲区里读取按钮信息
- 不结束、不重启任何进程，不写注册表，不联网
- 隐藏只对 Explorer 的托盘按钮发 `TB_HIDEBUTTON`，不改系统服务
- 配置与规则只写在 `%APPDATA%\TrayIconHider\` 下

### 已知限制

- 系统图标、UWP 应用图标可能无法隐藏
- 以管理员权限运行的程序的托盘图标通常无法隐藏
- 强制结束进程（任务管理器 / `taskkill`）会跳过退出恢复逻辑，可能在通知区留下无主的托盘图标
- 第三方任务栏替代品（如自带托盘区的 dock 类软件）不在支持范围

### 署名与许可

- 上游项目：**TrayIconHider**，作者 **codeking**（GitHub [@ChisaJiang](https://github.com/ChisaJiang)），基线提交 `a0f6696`（2026-07-24）。
- 本仓库是**非官方二次开发分支**，与原作者无隶属或背书关系。
- 上游未附许可证，因此本仓库**不授予任何开源许可证**。个人学习与自用不受影响；商业分发或公开再发布前请先取得原作者许可。
- 详细版权归属、文件级来源与下架请求方式见仓库根目录 [NOTICE.md](https://github.com/donghq0/TrayIconHider-Rules/blob/main/NOTICE.md) 与 [ATTRIBUTION.md](https://github.com/donghq0/TrayIconHider-Rules/blob/main/ATTRIBUTION.md)。
