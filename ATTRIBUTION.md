# 来源与改动说明

本项目 **TrayIconHider-Rules** 基于开源项目 [ChisaJiang/TrayIconHider](https://github.com/ChisaJiang/TrayIconHider) 二次开发，遵循其原有安全边界。

## 上游项目与署名

| 项目 | 内容 |
| --- | --- |
| 名称 | TrayIconHider |
| 作者 | codeking（GitHub：[@ChisaJiang](https://github.com/ChisaJiang)） |
| 仓库 | https://github.com/ChisaJiang/TrayIconHider |
| 基线提交 | `a0f6696a197387f358d5a0e3e98ca990d268c472`（2026-07-24，"改进托盘图标隐藏器界面与兼容性"） |
| 许可证 | **上游未附许可证**（无 `LICENSE` 文件，README 无许可声明） |

本仓库是**非官方分支**，与原作者无隶属或背书关系。版权归属、授权限制与下架请求方式见 [NOTICE.md](NOTICE.md)。

## 原项目能力（保留）

- 通过 Win32 工具栏消息读取 Windows 10 通知区域的托盘按钮（提示文字、区域、按钮 ID、状态）。
- 图标网格显示、勾选隐藏、悬停名称、保守跳过无提示文字按钮。
- 不注入 DLL、不改注册表、不结束/重启进程、不联网。
- 在 explorer.exe 中申请临时缓冲区读回按钮数据，不做越界写入。

## 本分支新增能力

1. 规则持久化：`%APPDATA%\TrayIconHider\rules.json`，支持新增/删除/清空。
2. 启动自动应用：延时 3 秒 + 重试（5 秒间隔，最多 10 次）。
3. 图标重建自动重应用：持久化规则同样纳入定时轮询。
4. 恢复增强：托盘菜单“恢复全部并清除规则”；退出是否恢复可配置。
5. 可选开机自启：当前用户启动文件夹 .lnk，默认关闭。
6. 更名：程序集名/exe/窗口标题改为 TrayIconHider-Rules。
7. Rust 重写版（`rust/` 子目录）：相同安全边界与配置格式，原生 Win32 GUI；与 C# 版共用 rules.json/settings.json。差异见 `rust/README.md`。

C# 版所有改动以 `// [CHANGE]` 注释标明；Rust 版以 `//!`/`// [RUST]` 注释标明。

## 许可提示

上游未随代码附许可证，因此本仓库**不授予任何开源许可证**，也未对上游代码主张任何权利。个人学习与自用不受影响；商业分发或公开再发布前请先取得原作者许可。完整说明见 [NOTICE.md](NOTICE.md)。
