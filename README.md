# TrayIconHider-Rules

一个面向 64 位 Windows 10 的托盘图标隐藏器（C# / Rust 双实现）。它只隐藏 Explorer 通知区域中的指定按钮，不结束 Steam、火绒、NVIDIA 等图标所属进程。

> **非官方二次开发分支**：本项目基于 [ChisaJiang/TrayIconHider](https://github.com/ChisaJiang/TrayIconHider)（作者 codeking）修改而来，与原作者没有隶属或背书关系。上游未附许可证，因此本仓库同样**不授予任何开源许可证**；版权归属与授权限制见 [NOTICE.md](NOTICE.md)，改动清单见 [ATTRIBUTION.md](ATTRIBUTION.md)。

## 下载可执行文件

👉 **GitHub Releases（推荐）**：https://github.com/donghq0/TrayIconHider-Rules/releases/latest

| 文件 | 说明 |
|---|---|
| `TrayIconHider-Launcher.exe` | **智能启动器（推荐）**，约 0.5 MB，原生程序无需 .NET。双击后检测本机是否已装 .NET 8 桌面运行时：已装则自动启动内嵌的轻量 C# 版（约 212 KB），未装则弹窗引导安装运行时或下载其他版本 |
| `TrayIconHider-Rules-CSharp.exe` | C# .NET 8 自包含单文件，约 154 MB，双击即用，无需安装 .NET；功能最完整（真实图标预览、规则管理界面） |
| `TrayIconHider-Rules-Rust.exe` | Rust 原生版，约 1 MB，Windows 10 x64；体积小巧，功能已对齐 C# 版（真实图标网格 + tooltip、三选确认、规则管理对话框、.lnk 自启） |
| `README-zh.md` | 中文使用说明 |

三个版本共用配置：`%APPDATA%\TrayIconHider\rules.json` 与 `settings.json`。

### 智能启动器说明

`TrayIconHider-Launcher.exe` 是一个不依赖 .NET 的原生启动器，用来兼顾"体积小"和"免安装"：

- **已装 .NET 8 桌面运行时**：把内嵌的轻量 C# 版释放到 `%APPDATA%\TrayIconHider\fw\`（约 212 KB）并启动，功能与完整版一致，不必下载 154 MB。
- **未装运行时**：弹出对话框，三个选项——安装 .NET 8 桌面运行时（推荐）、下载 Rust 版（约 1 MB）、下载 C# 完整版（约 154 MB）；另附 Releases 页面入口，应对下载链接打不开的情况。

轻量版文件放在 `%APPDATA%\TrayIconHider\fw\`，更新启动器后会自动覆盖为内嵌的新版本。

## 功能

- 扫描 Windows 10 主托盘区和 `^` 展开区。
- 读取 Explorer 提供的托盘提示文字、所在区域、按钮 ID 和当前状态，并以图标呈现。
- 以图标网格显示项目；选中表示当前可见，取消选中并确认即可临时隐藏。
- 鼠标悬停在图标上时显示 Explorer 提供的完整名称。
- 可选地检测图标重建，并按“区域 + 提示文字”再次隐藏。
- [CHANGE] **规则持久化**：确认隐藏时选择“保存为规则”，规则写入 `%APPDATA%\TrayIconHider\rules.json`，支持新增、单条删除、清空。
- [CHANGE] **启动自动应用**：启动后约 3 秒读取规则并应用；Explorer 托盘未就绪时按 5 秒间隔重试（最多 10 次）。
- [CHANGE] **持久规则同样支持重建自动重应用**：有规则时默认开启定时轮询。
- 提供“恢复本次隐藏”（保留规则）；[CHANGE] 托盘菜单新增“恢复全部并清除规则”。
- 关闭窗口会缩到本工具自己的托盘图标，进程继续运行。
- 托盘菜单提供打开窗口、恢复和真正退出程序；[CHANGE] 退出时是否恢复可在 `settings.json` 中配置。
- [CHANGE] **开机自启开关**（默认关闭）：勾选后在“当前用户启动文件夹”放一个快捷方式，不写注册表、无需管理员。
- 不联网，不收集数据。

## 为什么有些图标不能隐藏

这个工具依赖 Windows 10 传统 `ToolbarWindow32` 的按钮状态。以下情况可能导致图标只能显示、不能隐藏，或隐藏后立即回来：

- 软件没有向 Explorer 提供稳定的提示文字或按钮命令；
- 软件使用打包应用、所有者绘制或自定义托盘实现；
- 软件会在收到状态变化后立刻重新创建托盘按钮；
- 安全软件或权限不同的进程拒绝 Explorer 工具栏消息。

OneCommander 的托盘按钮在部分版本中属于这类不稳定实现，因此工具会保守地保留它，不通过 DLL 注入、强制删除图标或结束进程来“硬隐藏”。如果软件自身提供“显示托盘图标”选项，应优先使用软件设置。

## 使用方法

1. 从源码构建，或运行 `publish\TrayIconHider-Rules.exe`（自包含单文件，双击即用）。
2. 使用普通权限启动，不需要管理员权限。
3. 点击“扫描图标”，确认列表内容属于通知区域。
4. 悬停图标确认名称（有持久规则的图标边框呈淡红色）；保持选中表示可见，点击一次取消选中：
   - **是** = 隐藏并保存为规则（重启后自动隐藏）；
   - **否** = 本次临时隐藏（不写入规则）；
   - **取消** = 不隐藏。
5. 需要自动处理重建的图标时，勾选“图标重新出现时再次隐藏”；有持久化规则时它默认已勾选。
6. [CHANGE] 点击“管理规则”可查看、单条删除或清空全部规则；配置文件在 `%APPDATA%\TrayIconHider\rules.json`。
7. [CHANGE] 想开机自动运行，勾选“开机自动启动（当前用户）”；取消勾选即移除启动文件夹快捷方式。
8. 需要临时恢复时点击“恢复本次隐藏”（规则保留）；要连规则一起清除，用本工具托盘菜单的“恢复全部并清除规则”。
9. 点击窗口右上角关闭按钮只会缩到托盘；结束进程请在托盘图标右键“退出程序”。退出时是否恢复隐藏由 `%APPDATA%\TrayIconHider\settings.json` 的 `restoreOnExit` 决定（默认 true）。

首次测试建议使用 Steam++、ToDesk 等普通应用，不要先隐藏 GHelper 或安全软件图标。隐藏它们的托盘按钮不会关闭防护，但会降低状态可见性。

## 安全边界

程序的目标是改变 Explorer 工具栏按钮的隐藏状态，而不是删除通知图标或控制目标进程。它不会：

- 结束、暂停或重启任何进程；
- 注入 DLL、创建远程线程或写入可执行代码；
- 修改注册表、安装驱动、创建服务或计划任务；
- 联网、收集数据；
- 扫描普通任务栏程序按钮。

[CHANGE] 本版本新增两类**本地文件写入**，均在原有安全边界内：
- 在 `%APPDATA%\TrayIconHider\` 写入 `rules.json` / `settings.json`，只保存你手动确认的隐藏规则与开关设置，不采集任何数据。
- 仅在**当前用户启动文件夹**放置/删除一个指向本程序的 `.lnk` 快捷方式来实现可选的开机自启；不写注册表、不创建服务或计划任务、不需要管理员权限。

Windows 10 的传统通知区域没有公开的“隐藏其他程序图标”接口。读取按钮信息时，工具会在 `explorer.exe` 中申请一个固定大小的临时缓冲区，让 `ToolbarWindow32` 写入按钮结构和提示文字，然后立即读回并释放。该缓冲区只用于查询，不用于注入或执行代码。详细说明见 [`docs/安全说明.md`](docs/安全说明.md)。

## 自定义图标

仓库根目录的 [`TrayIconHider.ico`](TrayIconHider.ico) 同时用于 EXE 文件、主窗口和本工具自己的托盘图标。可以直接用图标编辑器替换它，保留文件名后重新运行构建脚本即可。建议至少包含 16、32、48 和 256 像素尺寸，并保留透明背景。

## 构建

项目文件面向 .NET 8 Windows Forms，目标架构为 x64：

```powershell
dotnet build -c Release
```

产出可直接双击运行的**自包含单文件** exe（本机实测环境：无 SDK、无 VS，已在用户目录临时安装 .NET 8 SDK 8.0.428 编译）：

```powershell
dotnet publish -c Release -r win-x64 --self-contained true -p:PublishSingleFile=true -p:IncludeNativeLibrariesForSelfExtract=true -o publish
```

如果机器没有 .NET SDK，可使用仓库中的本地 C# 编译脚本。脚本依赖本机 Visual Studio 的 Roslyn 编译器和 .NET Framework 4.x 引用程序集：

```powershell
.\build-local.ps1
```

输出为 `build\TrayIconHider-Rules.exe`。构建脚本只编译，不启动程序，并会把 `TrayIconHider.ico` 嵌入 EXE。`build/`、`bin/`、`obj/`、`publish/` 和 `launcher/target/` 已加入 `.gitignore`，不应提交生成物。

### 构建智能启动器

启动器用 Rust 编译，会内嵌上面 `dotnet build -c Release` 生成的 4 个框架依赖版文件（exe / dll / deps.json / runtimeconfig.json），所以**必须先执行 `dotnet build -c Release` 再编译启动器**：

```powershell
cd launcher
cargo build --release
```

产出 `launcher\target\release\TrayIconHider-Launcher.exe`（约 0.5 MB）。更新 C# 代码后重新 `dotnet build` 并重新编译启动器，内嵌的轻量版会自动更新。

如果旧版本仍在运行导致 EXE 被占用，可先生成临时文件验证：

```powershell
.\build-local.ps1 -OutputName TrayIconHider-next.exe
```

## 限制与恢复

- 仅支持 64 位 Windows；实现针对 Windows 10 传统任务栏。
- 如果 Windows 任务栏停靠在屏幕左侧或右侧，系统会把通知区域展开区按竖向排列；这是任务栏方向决定的布局，工具不会强行改动系统任务栏位置。
- Windows 更新、第三方任务栏替代程序或 Explorer 重启可能导致句柄失效。
- 隐藏后只会请求 Explorer 重新计算托盘按钮；通知区域展开弹窗的横竖排列由 Explorer 自己决定，工具不强行修改系统弹窗布局。
- 没有提供提示文字的按钮会被安全地跳过。
- Explorer 或目标软件重建图标后，旧按钮句柄不能继续使用；启用自动重应用时，工具会重新扫描并匹配新按钮。
- 如果 Explorer 已重启，使用本工具托盘菜单的“恢复本次隐藏”，再关闭目标软件并重新启动，或在任务管理器中重新启动“Windows 资源管理器”，即可恢复正常任务栏状态。

## 来源、署名与许可

- 上游项目：**TrayIconHider**，作者 **codeking**（GitHub [@ChisaJiang](https://github.com/ChisaJiang)），仓库 https://github.com/ChisaJiang/TrayIconHider
- 基线提交：`a0f6696a197387f358d5a0e3e98ca990d268c472`（2026-07-24，"改进托盘图标隐藏器界面与兼容性"）
- 上游许可证：**未附许可证**（无 `LICENSE` 文件，README 无许可声明），按默认版权规则保留所有权利
- 本仓库：非官方二次开发分支，不授予任何开源许可证；`MainForm.cs` / `NativeTray.cs` / `Program.cs` / `TrayButton.cs` / `TrayIconHider.ico` / `build-local.ps1` / `docs/安全说明.md` 的原始版本版权归原作者
- 新增部分：`RuleStore.cs`（规则持久化）与 `rust/` 下全部代码为本分支新增，按 `// [CHANGE]`、`//!` 注释与上游代码区分
- 完整条款：[NOTICE.md](NOTICE.md)；改动清单：[ATTRIBUTION.md](ATTRIBUTION.md)

## 贡献与反馈

提交问题时请注明 Windows 版本、是否为 64 位系统、目标图标的完整提示文字，以及问题发生在主托盘区还是 `^` 展开区。不要上传包含个人信息的截图或进程转储。

本项目目前是面向个人使用的安全预览版。修改跨进程读取逻辑时，请先阅读 [`docs/安全说明.md`](docs/安全说明.md)，并在不执行隐藏操作的情况下完成扫描测试。
