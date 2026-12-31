<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/logo-light.svg">
    <img src="assets/brand/logo-light.svg" alt="mcbtodo Desktop" width="521">
  </picture>
</h1>

**mcbtodo Desktop 是一款桌面工作台。** 在周历上留时间，在关系图里查一件事为什么还不能做。你可以独自使用，也可以把一部分工作分给人或 AI Agent，核对交付物后再决定是否完成。

[下载桌面和核心](docs/install.md#按平台下载) · [手机](#android) · [动手试一次](docs/first-work.md) · [操作与排错](docs/README.md) · [参与开发](CONTRIBUTING.md)

![日程内栏显示五个工作范围，周历用不同颜色标注排期、截止与待安排工作](docs/images/studio/week.png)

**Desktop 0.17.2**　[在日程勾选多个工作范围](docs/gui-daily.md#筛选日程里的工作范围) · [边写手账边看排版](docs/markdown-writing.md) · [多个 Agent 共用服务、分别选模型](docs/agents.md#让多个程序共用服务) · [工作台实拍](docs/gui-daily.md#工作台实拍)

**0.17 新功能**　在日程勾选上级范围，所有可见下级一起显示。到「我的一周」点日期跳到当天。用 `Ctrl+K` 查找资料正文，命中折叠章节也能打开。Linux 上的 Codex、OpenCode、Pi 和 OMP 可共用模型服务，在会话里输入 `/` [查找命令](docs/gui-daily.md#输入时找命令材料和写法)。

**常用操作**　按 `F9` 看[当前范围和所有子范围的工作依赖](docs/gui-daily.md#在关系图上对照集合)。在[会话里写 Markdown](docs/session-workspace.md#在会话里写-markdown)，给不同讨论保留各自的草稿，再把一项工作的[交接单](docs/session-workspace.md#从项目交接到下一项工作)带给下一位。

旧版手册　[0.17.1](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.17.1/docs/README.md) · [0.17.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.17.0/docs/README.md) · [0.16.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.16.0/docs/README.md) · [0.15.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.15.0/docs/README.md) · [0.14.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.14.0/docs/README.md) · [0.13.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/8f22d233dd0d127042ecbb4f9a5f90a5fadcd633/docs/README.md)

## 从第一项工作开始

影展排在下午试放，但字幕里还有一句漏译。把「核对字幕」排到上午，并不能保证它按时完成。告诉工作区「全片试放」要等它，试放就会标出正在等的工作。

[用两项工作试一次](docs/first-work.md)。在空目录里用配套的命令行程序建好依赖，回到窗口按 `F8` 选字幕，按 `t` 安排时间，按 `F9` 看关系图。把字幕标为完成，试放变成「可开始」。发现漏译时按一次 `Ctrl+Z` 撤销完成，试放重新等待，字幕的排期仍在。

0.14.0 练习截图　[完成前，试放等字幕](docs/images/film-festival/blocked.png) · [完成后，试放可开始](docs/images/film-festival/ready.png)

关系需要自己维护。若只记几条待办，直接在[周历里新建](docs/gui-daily.md#从桌面完成第一项工作)即可。想知道一项延期会影响哪些人、哪些后续工作还能继续时，再为关键步骤建立依赖。[时间、依赖和交付如何影响结果](docs/how-it-works.md)

### 把其中一步交给 Agent

可以先请 Agent 列出异常的字幕时间码和依据。Linux 本机所有者按 `Ctrl+L`，选可信的程序和项目，逐项看过本轮材料再发送。程序使用你的本机环境，能够接触当前用户可读的文件和配置。先核对工具请求，再对照原片验收。**收到回复不会自动完成字幕工作。** 不使用 Agent 也能做完整个练习。

[选择项目和批准单次操作](docs/agents.md) · [查看执行结果](docs/gui-daily.md#查看任务中心与-agent-历史) · [停止运行或撤权](docs/agents.md#停止核对结果和撤权)

## 下载与安装

[Desktop 0.17.2](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.2) 和 [mcbtodo 核心 0.12.6](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.6)，使用 IPC 13。Windows 的 [Desktop MSIX](distro/windows/README.md) 已含配套核心。[按平台和架构选包并核对版本](docs/install.md)。使用发行包无需安装 Rust。若对应平台的新附件还未列出，请保留现有组合。

Desktop 0.17.2 和核心 0.12.6 在 crates.io 上架后，可用 [Cargo 从源码安装](docs/install.md#用-cargo-安装)。核心和桌面分别安装，两个程序必须使用相同的工作区协议。

Arch 用户请看[配方与升级](distro/aur/README.md)。从 0.14.0 起，`mcbtodo-desktop-bin` 依赖 `mcbtodo-bin` 和配套协议。要保留源码核心，请选源码桌面。

| 系统 | 最短路径 | 先确认 |
| --- | --- | --- |
| Linux | [两份 tar.gz 解到同一目录](docs/install.md#linux-免安装)，也可用 [DEB、RPM 或 AUR](docs/install.md#linux-系统包) | 图形会话、Vulkan 和中文字体。[试用与系统服务共存](docs/install.md#linux-试用与系统服务) |
| Windows | [Desktop MSIX 自动选择架构](docs/install.md#windows)，自带核心。| 本机 NTFS 工作区。MSIX 使用自签名证书，请先[核对证书](distro/windows/README.md#先核对签名) |

官方桌面发行覆盖 Linux 和 Windows，各提供 x86_64 与 ARM64。旧版 Mac 用户可查阅 [0.13.0 的归档说明](docs/install.md#macos)。

### 如何升级

从核心 0.12.0、0.12.1、0.12.2、0.12.3 或 0.12.4 换到 0.12.6，先核对未决请求、备份、退出客户端并停旧服务。一起换掉两个程序，用原 SQLite 目录重新打开，重新审阅旧计划。这个版本组合无需转换格式。更早的工作区或要回退，请看[升级与恢复](docs/recovery.md#如何升级)。

## 工作区与平台差异

Linux 和 Windows 都能使用本地 SQLite 工作区。Linux 可通过服务与命令行共用同一库，还能[接入邮件资料](docs/vault-sources.md)、使用本地 Codex、OpenCode 或 Pi 或单独打开 [Markdown 工作台](docs/markdown.md)。Windows 的本地核心由桌面进程独占。同一进程可开多窗，换独立程序操作这个库前先关掉原窗口。

[已有工作区](docs/gui-daily.md#打开已有工作区) · [远程登录](docs/gui-daily.md#连接远程工作区) · [按范围协作](docs/gui-daily.md#协作工作台) · [快捷键与手册](docs/README.md)

### 写入与断线恢复

看到「正在核对」，保留原请求编号。回到同一身份、同一工作范围[查回执](docs/recovery.md)。写入有可能已经生效，先不要重复提交。看到「已保存，视图待更新」只需恢复连接并刷新。

## Android

[下载 Android 0.17.2 APK](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.2/mcbtodo-android-0.17.2.apk) · [校验清单与构建来源](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.2/SHA256SUMS.json) · [Desktop 发行页](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.2) · [用两项工作试一次](android/README.md#用两项工作试一次)

点发行页末尾的「SHA-256 校验清单」可查看文件摘要。APK 自带核心，支持 ARM64 和 x86_64，使用应用私有的本机工作区。手机与桌面共用 GPUI 工作台，手机在一个系统窗口中切换视图，不能启动 Linux 外部程序。同包升级请[保留旧工作区](android/README.md#保留旧工作区)，勿先卸载或清除数据。导出的[备份](android/README.md#备份与恢复正式版)未加密。

## 独立构建与启动

[从源码构建](CONTRIBUTING.md#只构建桌面)只需桌面仓库和注册表依赖。运行 SQLite 工作台还要配套核心。[本地 SDK 联调](docs/xtask.md#本地-sdk-联调)和 [Android 构建](android/BUILD.md)需要并排检出两个仓库。

## 集成测试与发行

[本地检查与反馈问题](CONTRIBUTING.md) · [窗口测试和发行工具](docs/xtask.md) · [Android 验收](android/TESTING.md) · [Apache-2.0](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.md)
