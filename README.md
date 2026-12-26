<h1 align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="assets/brand/logo-light.svg">
    <img src="assets/brand/logo-light.svg" alt="mcbtodo Desktop" width="521">
  </picture>
</h1>

> **本地预览版**　核心 `0.11.0-rc.3` 配套 SDK 和桌面 `0.12.0-rc.3`，工作区 IPC 11。配对时还需核对两端 `--build-info` 的 `workspace_contract` 同为 `segments-v2.plan-set-v1`。IPC 9 和两条 IPC 10 预览不能与本版混用。下方公开下载链接对应已发行版本。试用请用独立启动器或新建测试库。旧版无法读取写入新格式的库，回退请恢复升级前的完整备份。

[mcbtodo](https://github.com/MCB-SMART-BOY/mcbtodo) 的原生桌面客户端，支持 **Linux、macOS 和 Windows**。默认使用本机工作区。本地候选版还可[连接远程工作区](docs/gui-daily.md#连接远程工作区)。Linux 用户可打开[私人摘录](docs/gui-daily.md#浏览来源和保留私人摘录)，先核对原文再决定是否创建工作。

从手账里提取一项工作，拖进周历安排时间，再到关系图里看它会影响哪些后续工作。三个视图共用同一份数据。

[下载][desktop] · [安装](#下载与安装) · [上手](#从第一项工作开始) · [使用指南](docs/gui-daily.md) · [开发](#独立构建与启动)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/01-week.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/01-week.png">
  <img alt="「微光 · 校园影展」周历按工作范围分色，展示从周一选片到周日剪辑花絮的 18 项工作" src="docs/images/film-festival/light/01-week.png">
</picture>

<sub>微光 · 校园影展的一周　[浅色原图](docs/images/film-festival/light/01-week.png) · [深色原图](docs/images/film-festival/dark/01-week.png)</sub>

> 本分支另有 [Linux 资料来源与跨库引用预览](docs/vault-sources.md)。用 `cargo xtask sources` 配套构建 IPC 11。常规构建和下文的发行包仍使用已发布的 SDK。

## 下载与安装

[桌面 0.11.4][desktop] 配套[核心 0.10.1][core]。**Windows 用户通常只需安装 MSI**，保留默认勾选的 **Private core**。表中其他安装方式请同时下载对应架构的桌面和核心。两端必须使用工作区 IPC 9。已有核心 0.10.0 的用户需升级到 0.10.1 才能在桌面确认团队换人。

Intel 和 AMD 电脑选 x64，Apple 芯片和 Windows on Arm 设备选 ARM64。

| 安装包 | x64 | ARM64 |
| --- | --- | --- |
| Windows | [安装 MSI][msi-x64] | [安装 MSI][msi-arm] |
| macOS | [桌面][macos-x64] · [核心][macos-x64-core] | [桌面][macos-arm] · [核心][macos-arm-core] |
| Linux DEB | [桌面][debian-x64] · [核心][debian-x64-core] | [桌面][debian-arm] · [核心][debian-arm-core] |
| Linux RPM | [桌面][fedora-x64] · [核心][fedora-x64-core] | [桌面][fedora-arm] · [核心][fedora-arm-core] |
| Linux tar.gz | [桌面][linux-x64] · [核心][linux-x64-core] | [桌面][linux-arm] · [核心][linux-arm-core] |
| Win ZIP | [桌面][windows-x64] · [核心][windows-x64-core] | [桌面][windows-arm] · [核心][windows-arm-core] |

安装前请在[桌面][desktop]和[核心][core]发行页核对同名的 `.sha256` 文件。Windows MSI 的校验值也列在发行说明中。

- **Windows**　安装 MSI 需要管理员权限。安装后从开始菜单打开 **mcbtodo Desktop**。使用 ZIP 时，将 `mcbtodo.exe` 放在 `mcbtodo-desktop.exe` 旁。工作区须放在本机 NTFS 卷上。程序和安装包未附发布者签名。[安装选项与 WinGet 本地清单](distro/windows/README.md)
- **macOS**　解压两个归档，将 `mcbtodo` 放在 `mcbtodo-desktop.app` 旁，再打开应用。应用采用临时签名，未经 Apple 公证。
- **Linux**　Debian 和 Ubuntu 选 DEB，Fedora 选 RPM。使用 tar.gz 时，把两个归档解压到同一目录。运行需要图形会话、Vulkan 驱动和中文字体。Arch Linux 可选 AUR [预编译包](https://aur.archlinux.org/packages/mcbtodo-desktop-bin)或[源码包](https://aur.archlinux.org/packages/mcbtodo-desktop)。从 IPC 5 升级时请[同时升级核心和桌面](distro/aur/README.md)。

<details>
<summary>Linux 安装命令与免安装试用</summary>

在下载目录运行适合自己系统的命令。以下系统包示例适用于 x64，ARM64 设备请把 `amd64` 换成 `arm64`、`x86_64` 换成 `aarch64`。

```sh
# Debian / Ubuntu
sudo apt install ./mcbtodo_0.10.1-1_amd64.deb ./mcbtodo-desktop_0.11.4-1_amd64.deb

# Fedora
sudo dnf install ./mcbtodo-0.10.1-1.x86_64.rpm ./mcbtodo-desktop-0.11.4-1.x86_64.rpm
```

只想试用时，把两个 Linux 归档和对应的 `.sha256` 文件放进同一个空目录，进入该目录后运行以下命令。

```sh
for package in mcbtodo mcbtodo-desktop; do
  archive="$package-linux-$(uname -m).tar.gz"
  sha256sum -c "$archive.sha256" && tar -xzf "$archive" || exit 1
done
./usr/bin/mcbtodo-desktop --setup
```

试用已有工作区前，请先确认所用版本兼容。也可以[在隔离目录试用](docs/gui-daily.md#在隔离目录试用)。只卸载桌面时用 `sudo apt remove mcbtodo-desktop` 或 `sudo dnf remove mcbtodo-desktop`，确认卸载清单中保留核心。

</details>

**从 0.9.1 核心及更早的 SQLite 工作区升级时**，先核对待确认的写入、退出客户端并停止旧服务，保留原程序和完整工作区。Linux 桌面会先备份并转换副本。核对管理身份、根标识、世代和序号之后，再确认切换。普通授权和旧会话将失效。先复核根管理授权、名册并补做备份后的撤权，再重新授权和签发票据。已用 0.10.0 核心升级的工作区可直接打开。[升级与回退说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/release-0.10.1.md)

## 从第一项工作开始

> 部分插图仍为 0.10.1。新版的[工作台导航](docs/gui-daily.md#从工作台找到当前范围的内容)已调整，收件、日程、手账和关系图从左栏打开，顶栏可[查找当前范围](docs/gui-daily.md#查找工作和整理收件)或[核对活动与写入回执](docs/gui-daily.md#查看活动与核对回执)。

首次启动时选择一个空目录，点「创建本地工作区」。已有数据时选择[打开已有工作区](docs/gui-daily.md#打开已有工作区)，也可以运行 `mcbtodo-desktop --choose` 重新选择。

以「微光 · 校园影展」为例，先给周三的字幕检查留出两小时。

1. 按 `F6` 打开周历，点「新建工作」或按 `a`，输入「核对字幕与片序」并创建。
2. 把它从「待安排」拖到周三上午，松开鼠标即可保存。选中它按 `t`，将时段调为 09:30–11:30 并保存。
3. 做完后点工作旁的圆圈。周历会保留完成记录，左栏会更新剩余时长。误点可用 `Ctrl+Z` 撤销。

按 `F7` 查看月历，按 `F8` 筛选工作项，按 `Ctrl+K` 查找。要筛选当前工作列表，按 `/`。要一次核对多项排期变更，用 `Ctrl+P` [审阅共享计划](docs/gui-daily.md#一起审阅一份计划)。

### 关系图

字幕还没核对完，可以先布置签到台吗？选中一项工作，按 `F9` 沿箭头查看前置和后续。图中「全片试放」要等字幕核对完成，「布置签到台」则取决于入口导视牌。四项前置工作都完成后，放映会才能开始。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/04-graph.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/04-graph.png">
  <img alt="蓝色箭头从四项前置工作汇入放映会，再指向两项后续工作。节点标明已完成、可开始或受阻" src="docs/images/film-festival/light/04-graph.png">
</picture>

<sub>工作关系图　[浅色原图](docs/images/film-festival/light/04-graph.png) · [深色原图](docs/images/film-festival/dark/04-graph.png)</sub>

在 Linux 上，桌面和命令行可以共用同一个 SQLite 工作区。如果已建好「全片试放」和「核对字幕与片序」，且两个标题各自唯一，可以这样设置前置关系。

```sh
mcbtodo depend "全片试放" "核对字幕与片序"
```

## 从手账开始

在当前范围打开「手账」，按 `i` 写一篇记录，按 `Ctrl+Enter` 保存。同一天可以写多篇。点某篇记录的「提取工作」，核对标题后确认，新工作会关联整篇原文。每次确认都会新建一项工作，目前不能一次撤销创建和关联这两个操作。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/02-day.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/02-day.png">
  <img alt="日手账展示海报设计和入场路线的两篇记录、当天计划、回顾及三项工作" src="docs/images/film-festival/light/02-day.png">
</picture>

<sub>日手账　[浅色原图](docs/images/film-festival/light/02-day.png) · [深色原图](docs/images/film-festival/dark/02-day.png)</sub>

按 `4`、`5`、`6`、`7` 切换日、周、月、年。周、月、年各有一篇本期记录。按 `p` 写计划、`r` 写回顾，在「回看手账」里打开某一天的记录。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/03-journal.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/03-journal.png">
  <img alt="周手账展示影展计划、海报修改回顾和按日期排列的每日记录入口" src="docs/images/film-festival/light/03-journal.png">
</picture>

<sub>周手账　[浅色原图](docs/images/film-festival/light/03-journal.png) · [深色原图](docs/images/film-festival/dark/03-journal.png)</sub>

手账以 Markdown 资源保存在当前范围。写下计划不会自动排期，也不会自动把正文分享给 Agent。[手账与工作关联](docs/gui-daily.md#把想法带到下周)

## 协作工作台

影展的选片、宣传和接待各有自己的工作范围。**工作只归属一个范围，也能被其他范围收录。** 例如，把宣传组的海报任务收录到影展范围，在两处看到的都是同一项工作。周历颜色仍表示它的归属。

按 `Ctrl+Shift+S` 切换范围，按 `Ctrl+S` 打开[目录与集合](docs/gui-daily.md#管理收录与集合)。子范围的工作不会自动出现在父范围，收录也不会扩大权限。

点周历左上角的「展开」，按执行者查看每天的安排。图中的四个人名是演示标签。指派姓名不会邀请用户或授予权限。在「执行与复核」中通过复核后，仍需标记工作完成，后续工作才会解锁。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/05-team.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/05-team.png">
  <img alt="周历展开执行者明细，按天列出四位影展成员的工作量和完成进度" src="docs/images/film-festival/light/05-team.png">
</picture>

<sub>执行者明细　[浅色原图](docs/images/film-festival/light/05-team.png) · [深色原图](docs/images/film-festival/dark/05-team.png)</sub>

### Linux 上的账号与 Agent

- [切换账号](docs/gui-daily.md#从右上角切换账号)只影响当前窗口。共用同一系统账号的人仍可选择本机库主。
- 按 `Ctrl+L` 打开[独立会话](docs/gui-daily.md#在独立会话里继续工作)。选择「本机记录」可以只在本机记事。发送给 Codex、OpenCode、Pi 等外部程序前，请核对接收方、附带的工作和[技能内容](docs/gui-daily.md#本次只附上选中的技能)。
- [后台运行](docs/gui-daily.md#在后台运行-agent)需要单独启动。点左栏「任务中心」或头像旁的时钟，打开[任务中心与 Agent 历史](docs/gui-daily.md#查看任务中心与-agent-历史)，查看进度、复核结果或退回工作。交付内容对有权查看该工作的人可见。

## 工作区与平台差异

三个平台都提供 SQLite 工作台。**Linux** 上多个进程可以通过本地服务共用一个工作区，桌面可按需启动服务。目前只有 Linux 桌面支持[独立的 Markdown 工作台](docs/gui-daily.md#单独打开-markdown-工作台)、旧库升级和备份恢复。

**macOS 和 Windows** 使用桌面进程私有的核心。同一进程可以打开多个窗口。另一个桌面进程或独立 CLI 要访问同一工作区，需等原进程释放写锁。

### 写入与断线恢复

| 窗口提示 | 怎么处理 |
| --- | --- |
| 已保存，视图待更新 | 写入已保存。恢复连接后等待窗口刷新。 |
| 正在核对 | 保留原请求 ID。重启后用原身份回到同一范围，让桌面查找回执。 |
| 连接中断 | 按 `F5` 重连。核对实际工作和计划，再决定是否重试。 |

[工作区选择与恢复](docs/gui-daily.md#打开已有工作区) · [窗口与操作历史](docs/gui-daily.md#看过的位置和做过的修改) · [桌面设置](docs/gui-daily.md#打开桌面设置)

## 独立构建与启动

桌面基于 Rust 和 GPUI。这个分支使用未公开的 `mcbtodo-client 0.12.0-rc.3`。将配套 SDK 源码包解压到本机，或使用配套核心源码树里的 `crates/client`。下面的补丁只影响本次 Cargo 命令。

使用 Rust 1.100 或更新的稳定版和系统编译工具链。Linux 所需开发库见 [Ubuntu CI 配置](.github/workflows/ci.yml)。在桌面仓库根目录运行，替换示例里的两个绝对路径。

```sh
sdk=/absolute/path/to/sdk/crates/client
core=/absolute/path/to/usr/lib/mcbtodo-p3/mcbtodo
patch="patch.crates-io.mcbtodo-client.path=\"$sdk\""
cargo --config "$patch" build --locked
desktop="${CARGO_TARGET_DIR:-target}/debug/mcbtodo-desktop"
cargo xtask check-pair "$sdk" "$desktop" "$core"
```

使用配套预览包时，运行 `mcbtodo-desktop-p3` 打开独立的测试工作室。直接运行自行编译的桌面时，请指定新的测试目录，并把 `MCB_RUNTIME_DIR` 设为配套核心所在的绝对目录。显式指定后只检查该目录。两端 `workspace_ipc` 应当都是 11。现有系统服务可能绑定到旧版核心，请保留原服务，使用隔离的测试环境。

已有 SQLite 测试工作区时，`--week` 打开周历，`--review` 打开待处理工作，`--date` 和 `--timezone` 指定日期和显示时区。可用 `--appearance light` 或 `--appearance dark` 临时切换外观。

## 集成测试与发行

沿用上面的环境变量。Linux 窗口回归需要 Xvfb 及[测试依赖](docs/gui-daily.md#linux-窗口复测)。

```sh
cargo fmt --check
cargo --config "$patch" test --locked
cargo clippy --config "$patch" --locked --all-targets -- -D warnings
MCB_RUNTIME_DIR="$(dirname "$core")" MCB_TEST_DESKTOP_BINARY="$desktop" \
  cargo --config "$patch" test --locked --test gui -- --ignored --test-threads=1
```

`cargo xtask check-sdk` 仅供已发布的 registry SDK 使用。当前候选版使用 `check-pair` 复核源码依赖和二进制配套关系。不要把 IPC 9 的正式版核心或测试固件当作 IPC 11 运行时。

[发行指南](docs/xtask.md)涵盖 Linux、macOS、Windows 的 x64 和 ARM64 六套原生构建、打包和校验。开发可从[启动入口](src/main.rs)、[工作台](src/desk.rs)、[工作区请求](src/workspace_client.rs)和[窗口管理](src/windows.rs)读起。

[Apache-2.0](LICENSE) · [第三方许可](THIRD-PARTY-NOTICES.md)

[desktop]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.11.4
[core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.10.1
[msi-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-windows-x86_64.msi
[msi-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-windows-aarch64.msi
[macos-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-macos-x86_64.tar.gz
[macos-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-cli-macos-x86_64.tar.gz
[macos-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-macos-aarch64.tar.gz
[macos-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-cli-macos-aarch64.tar.gz
[debian-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop_0.11.4-1_amd64.deb
[debian-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo_0.10.1-1_amd64.deb
[debian-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop_0.11.4-1_arm64.deb
[debian-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo_0.10.1-1_arm64.deb
[fedora-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-0.11.4-1.x86_64.rpm
[fedora-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-0.10.1-1.x86_64.rpm
[fedora-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-0.11.4-1.aarch64.rpm
[fedora-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-0.10.1-1.aarch64.rpm
[linux-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-linux-x86_64.tar.gz
[linux-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-linux-x86_64.tar.gz
[linux-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-linux-aarch64.tar.gz
[linux-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-linux-aarch64.tar.gz
[windows-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-windows-x86_64.zip
[windows-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-cli-windows-x86_64.zip
[windows-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.11.4/mcbtodo-desktop-windows-aarch64.zip
[windows-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.10.1/mcbtodo-cli-windows-aarch64.zip
