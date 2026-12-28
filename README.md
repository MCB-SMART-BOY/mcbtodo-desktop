<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/logo-light.svg">
    <img src="assets/brand/logo-light.svg" alt="mcbtodo Desktop" width="521">
  </picture>
</h1>

用 [mcbtodo](https://github.com/MCB-SMART-BOY/mcbtodo) 决定这周要做什么、哪些事可以交给 Agent、谁来验收。你可以从手账提取工作，在周历留出时间，交给人或程序执行，再根据实际结果决定是否完成。

[下载与安装](#下载与安装) · [从旧版升级](#如何升级) · [在项目中使用 Agent](docs/agents.md) · [操作手册](docs/gui-daily.md) · [手机](#android) · [开发](#独立构建与启动)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/desktop-0.13/week-dark.png">
  <img src="docs/images/desktop-0.13/week.png" alt="周历选中周一的「核对主海报」，右侧工作详情显示排期、状态和执行者">
</picture>

<sub>Desktop 0.13.0 · Linux · 「影展协作」合成示例　[浅色](docs/images/desktop-0.13/week.png) · [深色](docs/images/desktop-0.13/week-dark.png) · [收件箱与设置](docs/gui-daily.md#工作台实拍)</sub>

## 从第一项工作开始

Linux 读者想先试用时，请先看[在新目录试一次](distro/README-linux.md#在新目录试一次)。已有服务单元或不确定时，请用[两个终端](distro/README-linux.md#两个终端共用试用库)打开练习库。

要建立自己的工作区，首次启动时选择一个空目录，点「创建本地工作区」。已有数据时选择[打开已有工作区](docs/gui-daily.md#打开已有工作区)，也可以运行 `mcbtodo-desktop --choose` 重新选择。

在图中的影展日程里，周二已经安排了字幕校对。可以再给周三留两小时检查片序。

1. 按 `F6` 打开周历，点「新建工作」或按 `a`，输入「核对字幕与片序」并创建。
2. 把它从「待安排」拖到周三上午，松开鼠标即可保存。选中它按 `t`，将时段调为 09:30–11:30 并保存。
3. 做完后点工作标题，在右侧详情里点「标为完成」。周历会保留这项安排。误点可用 `Ctrl+Z` 撤销。

按 `F7` 查看月历，按 `F8` 筛选工作项，按 `Ctrl+K` 查找。要筛选当前工作列表，按 `/`。要一次核对多项排期变更，用 `Ctrl+P` [审阅共享计划](docs/gui-daily.md#一起审阅一份计划)。

### 把其中一步交给 Agent

假设你要在影展仓库核对字幕时间轴。先确定交付物，例如“一份列出影片、异常时间码和依据的报告”。在 Linux 按 `Ctrl+L` 打开会话，选择程序和项目，核对发送内容和接收方。先让 Agent 列出异常，确认后再决定是否让它改文件。回复到达后核对原片、文件差异和测试结果，最后由你决定是否完成这项工作。

- [选择项目、审批工具和停止运行](docs/agents.md) · [任务中心和交付复核](docs/gui-daily.md#查看任务中心与-agent-历史)
- [用手账、关系图和周历推进影展](docs/gui-daily.md#工作台实拍) · [跨项目查看截止日](docs/gui-daily.md#在我的一周里跨项目安排截止日)
- [连接远程工作区](docs/gui-daily.md#连接远程工作区) · [添加邮件等外部资料来源](docs/vault-sources.md#配置连接) · [保存私人摘录](docs/gui-daily.md#浏览来源和保留私人摘录)

## 下载与安装

[桌面 0.13.0][desktop] 配套[核心 0.12.0][core]。在 Windows MSI 中保留默认勾选的 **Private core** 即可装入配套核心。选择其他安装方式时，请同时下载对应架构的桌面和核心。运行两个程序的 `--build-info`，确认 `workspace_ipc` 都是 13，`workspace_contract` 都是 `segments-v2.plan-set-v2.vault-v1.errors-v1`。

Intel 和 AMD 电脑选 x64，Apple 芯片和 Windows on Arm 设备选 ARM64。

| 安装包 | x64 | ARM64 |
| --- | --- | --- |
| Windows | [安装 MSI][msi-x64] | [安装 MSI][msi-arm] |
| macOS | [桌面][macos-x64] · [核心][macos-x64-core] | [桌面][macos-arm] · [核心][macos-arm-core] |
| Linux DEB | [桌面][debian-x64] · [核心][debian-x64-core] | [桌面][debian-arm] · [核心][debian-arm-core] |
| Linux RPM | [桌面][fedora-x64] · [核心][fedora-x64-core] | [桌面][fedora-arm] · [核心][fedora-arm-core] |
| Linux tar.gz | [桌面][linux-x64] · [核心][linux-x64-core] | [桌面][linux-arm] · [核心][linux-arm-core] |
| Win ZIP | [桌面][windows-x64] · [核心][windows-x64-core] | [桌面][windows-arm] · [核心][windows-arm-core] |

安装前请在[桌面][desktop]和[核心][core]发行页核对同名的 `.sha256` 文件。MSI 使用独立的 [Windows 安装包校验清单](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/SHA256SUMS-windows-msi)。

- **Windows**　安装 MSI 需要管理员权限。安装后从开始菜单打开 **mcbtodo Desktop**。使用 ZIP 时，将 `mcbtodo.exe` 放在 `mcbtodo-desktop.exe` 旁。SQLite 工作区、冷备份和恢复副本都须放在本机 NTFS 卷上。程序和安装包未附发布者签名。[安装选项与 WinGet 本地清单](distro/windows/README.md)
- **macOS**　解压两个归档，将 `mcbtodo` 放在 `mcbtodo-desktop.app` 旁。应用采用临时签名，未经 Apple 公证。Gatekeeper 可能拒绝运行。请遵循设备的系统信任策略。
- **Linux**　Debian 和 Ubuntu 选 DEB，Fedora 选 RPM。使用 tar.gz 时，按[免安装说明](distro/README-linux.md#找到两个程序)校验并解压到同一新目录。运行需要图形会话、Vulkan 驱动和中文字体。Arch Linux 可选 AUR [预编译包](https://aur.archlinux.org/packages/mcbtodo-desktop-bin)或[源码包](https://aur.archlinux.org/packages/mcbtodo-desktop)。从旧版 IPC 升级时请[同时升级核心和桌面](distro/aur/README.md)。

<details>
<summary>Linux 安装命令与免安装试用</summary>

在下载目录运行适合自己系统的命令。以下系统包示例适用于 x64，ARM64 设备请把 `amd64` 换成 `arm64`、`x86_64` 换成 `aarch64`。

```sh
# Debian / Ubuntu
sudo apt install ./mcbtodo_0.12.0-1_amd64.deb ./mcbtodo-desktop_0.13.0-1_amd64.deb

# Fedora
sudo dnf install ./mcbtodo-0.12.0-1.x86_64.rpm ./mcbtodo-desktop-0.13.0-1.x86_64.rpm
```

**免安装试用**　把桌面和核心的两个 tar.gz 及各自的 `.sha256` 文件放进同一个空目录，按[Linux 离线说明](distro/README-linux.md#找到两个程序)校验、解压并核对配套。解压后也可直接读 `usr/share/doc/mcbtodo-desktop/README.md`，无需构建。系统已有 mcbtodo 服务单元或不确定时，按[两个终端共用试用库](distro/README-linux.md#两个终端共用试用库)操作。让第一个终端保持运行，服务若已退出就先停下。不要为了试用删除或修改已有服务。

打开已有工作区前，请先确认所用版本兼容。只卸载桌面时用 `sudo apt remove mcbtodo-desktop` 或 `sudo dnf remove mcbtodo-desktop`，确认卸载清单中保留核心。

</details>

### 如何升级

**核心 0.11.0 → 0.12.0** 的 SQLite 格式相同。先核对待定请求，备份工作区和设备上的会话记录，退出客户端，停止旧服务，再一起更换核心和桌面。用原目录打开即可，无需转换。重新打开计划查看内容、勾选和阻断原因，确认前重新审阅。

**只有向导明确提示旧格式时**，先核对未决请求和回执，退出客户端并停止旧服务和同步。保留完整原库、原程序、草稿和设备配置。打开原库，核对冷备份和新位置后选择「备份并转换」。核对根标识、世代、序号和管理员，再选择「切换并打开」。普通授权和旧会话将失效。请复核根管理授权和名册，补做备份后的撤权，再重新授权和签发票据。

**需要回退时**，只有新库尚无后续写入，才可停用新版程序和服务，用旧程序重新打开完整原库。若新库已有写入，请先停写，保全新旧两份完整工作区和回执，逐项核对新增事件和外部效果。重新授权和签发票据也算写入。不能直接用旧备份覆盖新库，也不要同时写入两份副本。[升级与回退说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/v0.12.0/docs/release-0.12.md#升级和回退)

## 工作区与平台差异

三个桌面平台都提供 SQLite 工作台、[旧库升级和备份恢复](docs/gui-daily.md#打开已有工作区)。**Linux** 上多个进程可以通过本地服务共用一个工作区，桌面可按需启动服务。目前只有 Linux 桌面支持[独立的 Markdown 工作台](docs/gui-daily.md#单独打开-markdown-工作台)。

**macOS 和 Windows** 使用桌面进程私有的核心。同一进程可以打开多个窗口。另一个桌面进程或独立 CLI 要访问同一工作区，需等原进程释放写锁。

### 写入与断线恢复

| 窗口提示 | 怎么处理 |
| --- | --- |
| 已保存，视图待更新 | 写入已保存。恢复连接后等待窗口刷新。 |
| 正在核对 | 保留原请求 ID。重启后用原身份回到同一范围，让桌面查找回执。 |
| 计划结果待核对 | 重新打开原计划核对已选内容和实际状态，勿重复确认或撤回。 |
| 连接中断 | 按 `F5` 重连，保留原请求并查回执。已发出的提问或写入可能已经生效。 |

[工作区选择与恢复](docs/gui-daily.md#打开已有工作区) · [窗口与操作历史](docs/gui-daily.md#看过的位置和做过的修改) · [桌面设置](docs/gui-daily.md#打开桌面设置)

## Android

**[下载 Android GPUI 工作台 0.13.0](https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/android-v0.13.0/mcbtodo-android-0.13.0.apk)** · [发行说明与校验值](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/android-v0.13.0)

手机版与桌面端共用 GPUI 工作台。包名为 `io.github.mcbsmartboy.mcbtodo`，同一 APK 支持 ARM64 和 x86_64。已用同包 GPUI 时直接覆盖更新，请勿降级、卸载或清除数据。旧原生版也可直接升级，在 GPUI 中核对旧库和未决请求。只有独立的 `.preview` 和 `.desktop.lab` 需要迁出工具。升级前请按[应用身份选择路径](android/README.md#保留旧工作区)。

本机工作区所有者可在工作台右上角选择「… → 备份本机工作区…」。**备份文件未加密**，请保存到可信的本地位置。看到「已回读并核对备份」后，另存摘要。全新安装时选择「导入工作区」，[核对并恢复副本](android/README.md#备份与恢复正式版)。已有工作区不能覆盖或合并。

手机在同一个系统窗口内切换独立视图，使用应用私有工作区。当前不支持 Linux 外部程序执行、任意外部工作区和多系统窗口。Linux 开发时并排检出核心与桌面，用 `cargo xtask check-shared-desktop --sdk ../mcbtodo/crates/client` 核对工作台源码、默认功能和 SDK 依赖，用 `cargo xtask android --help` 查看 Android 构建与验收命令。

## 独立构建与启动

桌面使用 Rust stable 和 GPUI。[Linux 编译依赖](.github/workflows/ci.yml)包括图形、窗口和字体开发库。在桌面仓库根目录运行以下命令。构建桌面程序只需要已发布的客户端 SDK，启动 SQLite 工作台还要有配套核心。

```sh
cargo metadata --locked --format-version 1 > /dev/null
cargo build --locked --bin mcbtodo-desktop
target/debug/mcbtodo-desktop --build-info
```

Linux 上运行 `cargo xtask check-sdk` 核实注册表依赖。请先按[隔离目录试用](docs/gui-daily.md#在隔离目录试用)核对核心路径和启动方式。确认配套后，可用 `target/debug/mcbtodo-desktop --choose` 选择已有工作区。已有工作区可用 `--week` 打开周历，用 `--review` 进入待处理工作，`--date` 和 `--timezone` 指定日期和时区。

## 集成测试与发行

```sh
cargo fmt --all --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --manifest-path xtask/Cargo.toml
cargo xtask gui --runtime-dir "$MCB_RUNTIME_DIR"
```

[开发与发行手册](docs/xtask.md)包含 SDK 联调、Linux 真窗口验收、Android 配对和六套原生发行构建。读代码可从[启动入口](src/main.rs)、[工作台](src/desk.rs)、[工作区请求](src/workspace_client.rs)和[窗口管理](src/windows.rs)开始。

[Apache-2.0](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.md)

[desktop]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.13.0
[core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.0
[msi-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-windows-x86_64.msi
[msi-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-windows-aarch64.msi
[macos-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-macos-x86_64.tar.gz
[macos-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-cli-macos-x86_64.tar.gz
[macos-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-macos-aarch64.tar.gz
[macos-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-cli-macos-aarch64.tar.gz
[debian-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop_0.13.0-1_amd64.deb
[debian-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo_0.12.0-1_amd64.deb
[debian-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop_0.13.0-1_arm64.deb
[debian-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo_0.12.0-1_arm64.deb
[fedora-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-0.13.0-1.x86_64.rpm
[fedora-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-0.12.0-1.x86_64.rpm
[fedora-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-0.13.0-1.aarch64.rpm
[fedora-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-0.12.0-1.aarch64.rpm
[linux-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-linux-x86_64.tar.gz
[linux-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-linux-x86_64.tar.gz
[linux-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-linux-aarch64.tar.gz
[linux-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-linux-aarch64.tar.gz
[windows-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-windows-x86_64.zip
[windows-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-cli-windows-x86_64.zip
[windows-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-windows-aarch64.zip
[windows-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-cli-windows-aarch64.zip
