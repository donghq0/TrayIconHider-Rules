# NOTICE — 版权、署名与许可

本文件说明 **TrayIconHider-Rules** 与上游项目的关系、代码版权归属，以及本仓库的许可状况。请在使用、复制或再分发前阅读。

## 1. 上游项目

| 项目 | 内容 |
| --- | --- |
| 名称 | TrayIconHider |
| 作者 | codeking（GitHub：[@ChisaJiang](https://github.com/ChisaJiang)） |
| 仓库 | https://github.com/ChisaJiang/TrayIconHider |
| 基线提交 | `a0f6696a197387f358d5a0e3e98ca990d268c472`（2026-07-24） |
| 上游许可证 | **无**。上游根目录没有 `LICENSE` 文件，README 也没有任何许可声明 |

上游没有附许可证，意味着按默认版权规则「保留所有权利」：原作者未授予复制、修改、再分发的许可。

## 2. 本仓库性质

- 这是**非官方二次开发分支**，与原作者 codeking 没有隶属、合作或背书关系。
- 目的：在个人使用与学习的前提下，为上游增加规则持久化、启动自动应用、可选开机自启，并提供一个 Rust 原生实现。
- 本仓库不声称对上游代码拥有任何权利；上游的作者署名、项目链接、原始结构均予以保留。

## 3. 版权归属

| 文件 | 来源 | 版权 |
| --- | --- | --- |
| `MainForm.cs`、`NativeTray.cs`、`Program.cs`、`TrayButton.cs`、`TrayIconHider.csproj`、`build-local.ps1`、`TrayIconHider.ico`、`docs/安全说明.md` | 从上游取得后修改 | 原始版本版权归原作者 codeking；本仓库的修改部分不构成可单独授权的独立作品 |
| `RuleStore.cs` | 本仓库新增 | 因与上游代码共同构成衍生作品，同样不单独授权 |
| `rust/` 下全部代码 | 本仓库新增（Rust 原生实现） | 同上，不单独授权 |

C# 版所有改动以 `// [CHANGE]` 注释标明，Rust 版以 `//!` / `// [RUST]` 注释标明，便于区分原有与新增部分。

## 4. 授权状况

- **本仓库不授予任何开源许可证。** 在未取得原作者许可前，请勿将本仓库或其 Releases 中的二进制用于商业分发或公开再发布。
- 个人学习、审阅、在本机自用不受影响。
- 如果你需要明确的再分发许可，请先联系原作者 codeking。

## 5. 分发物

- Releases 中的 `TrayIconHider-Rules-CSharp.exe` 与 `TrayIconHider-Rules-Rust.exe` 均由本仓库源码构建，同样受第 4 条限制。
- 二进制中未移除上游的图标资源与作者信息。

## 6. 权利人的下架请求

如果你是原作者，或代表权利人，认为本分支侵犯了你的权利，请在本仓库提交 issue 说明。我会在确认后立即停止分发、删除 Release 资产，并按你的要求处理仓库内容。
