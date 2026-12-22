# mcbtodo-desktop

在 mcbtodo-desktop 的 SQLite 工作台里，你可以安排日程、写手账、查看工作之间的依赖关系，也可以审阅计划、管理权限和使用 Agent 会话。Markdown 工作台可单独打开。

[下载与安装](#下载与安装) · [协作工作台](#协作工作台) · [关系图](#关系图) · [手账](#从手账开始) · [桌面使用指南](docs/gui-daily.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/01-week.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/01-week.png">
  <img alt="「微光 · 校园影展」周历按工作范围分色，展示从周一选片到周日剪辑花絮的 18 项工作" src="docs/images/film-festival/light/01-week.png">
</picture>

桌面程序 `mcbtodo-desktop` 有独立的 Cargo 工作区、锁文件和 CI。桌面只直接依赖一个业务包 `mcbtodo-client`，通过它访问工作区、刷新视图、管理会话和提交操作。

按钮、快捷键、拖放排期和计划审阅通过 SDK 的类型化操作执行。输入框仍接受原有斜杠命令。界面状态由各窗口独立维护，设备偏好按读取时的内容保存，遇到其他窗口先行修改时请重新读取再决定。助手在等待工具确认时仍可取消，结束本轮后可以切换对话或范围。

## 协作工作台

Desktop 0.10.1 默认启用协作和收件箱。首次切换到工作区 IPC 5 时，请同时更新核心和桌面，并在写入执行记录前保留备份。旧版本无法读取新记录。

周历的执行者明细默认收起。点「展开」对照一周的计划与实际，或点「执行者」搜索姓名、账号或 Agent。进工作详情的「执行与复核」可指派、计时、核对产出。参阅[协作流程](docs/gui-daily.md#按执行者查看一周)。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/05-team.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/05-team.png">
  <img alt="周历展开执行者明细，按天列出四位影展成员的工作量和完成进度" src="docs/images/film-festival/light/05-team.png">
</picture>

以下功能适用于 **Linux 桌面的 SQLite 工作台**。

- [右上角头像](docs/gui-daily.md#从右上角切换账号)可编辑本机资料、在当前窗口切换账号，或按库开启「启动时选择账号」。这个开关默认关闭。共用系统账号时，任何人都可以选择本机库主，离开时请锁屏。
- [新建会话](docs/gui-daily.md#在独立会话里继续工作)后，点输入区的「Agent」或接收方菜单，选择本机配置的可用程序，包括 Codex、OpenCode、Pi 和符合 `text` 或 `json` 协议的程序。本机库主可点[「技能」](docs/gui-daily.md#本次只附上选中的技能)核对全文并随本次问题发送。
- [后台运行](docs/gui-daily.md#在后台运行-agent)前逐项核对接收方和共享内容。点头像旁的时钟打开 [Agent 任务中心](docs/gui-daily.md#查看-agent-任务中心)，按项目、执行状态和 Agent 查找工作。

## 下载与安装

**Windows 推荐使用 [Desktop MSI](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/latest)。** 在发行说明中选择 x64 或 ARM64，保留默认的 Private core 选项，安装后从开始菜单启动。已有独立核心时可取消该组件，详见[安装选项与 WinGet 清单](distro/windows/README.md)。下表列出便携包。

[Desktop 0.10.1](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.10.1) 使用 [SDK 0.10.1](https://crates.io/crates/mcbtodo-client/0.10.1)，要求工作区 IPC 5。[核心 0.9.1](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.9.1) 与本次桌面补丁配套。核心 0.9.0 已支持 IPC 5，可单独升级。两份程序选择同一系统和架构，下载后分别核对同名 `.sha256`。三个系统使用同一套 GPUI 窗口和 SQLite 工作区。

**首次切换到 IPC 5** 请先核对未决请求，备份并关闭同时使用该工作区的程序和服务。更新两端后重启。用 `mcbtodo --build-info` 和 `mcbtodo-desktop --build-info` 核对两边的 `workspace_ipc`。若协议不符，换用实现同一契约的程序。旧库缺少的执行记录默认为空。添加执行记录后，旧版无法读取新数据。请保留升级前的备份。

| 平台 | ARM64 | x86_64 |
| --- | --- | --- |
| Linux | `mcbtodo-desktop-linux-aarch64.tar.gz` | `mcbtodo-desktop-linux-x86_64.tar.gz` |
| macOS | `mcbtodo-desktop-macos-aarch64.tar.gz` | `mcbtodo-desktop-macos-x86_64.tar.gz` |
| Windows | `mcbtodo-desktop-windows-aarch64.zip` | `mcbtodo-desktop-windows-x86_64.zip` |

### macOS 和 Windows 便携版

1. 下载桌面包和配套的 `mcbtodo-cli-<系统>-<架构>` 核心包并分别解压。
2. macOS 将 `mcbtodo` 放在 `mcbtodo-desktop.app` 旁边，Windows 将 `mcbtodo.exe` 放在 `mcbtodo-desktop.exe` 旁边。也可将 `MCB_RUNTIME_DIR` 设为核心所在目录的绝对路径。
3. 打开应用，按首次启动提示创建工作区，或选择当前格式的 SQLite 工作区。请先备份重要数据，避免在同步目录中同时打开工作区。

桌面通过进程私有管道连接配套核心。同一进程内的窗口共用工作区。其他进程需要等写锁释放。Windows 的 SQLite 工作区需要放在本机 NTFS 卷上。常驻服务、Markdown 服务、外部 Agent 调用及桌面旧库升级和恢复仅在 Linux 提供。macOS 应用采用临时签名，未经 Apple 公证。Windows 应用未签发布者证书。系统可能显示安全提示。

### Linux

在[桌面发行页](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases)选择 `mcbtodo-desktop-linux-<arch>.tar.gz` 和同名 `.sha256`，支持 `x86_64` 和 `aarch64`。归档内的 `usr/share/doc/mcbtodo-desktop/requires.json` 记录所需的工作区协议。SDK 在编译桌面时链接，无需单独安装。

### 通过包管理器安装

桌面包拥有程序、菜单入口、图标和自己的文档。核心包拥有命令行、后台服务和服务单元，可以单独安装。DEB、RPM 和 Arch 依赖核心提供的 `mcbtodo-workspace-ipc-5`。以下是[核心系统包](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/distro/README.md)和桌面包的安装示例。

| 操作 | Debian / Ubuntu | Fedora |
| --- | --- | --- |
| 只安装核心 | `sudo apt install ./mcbtodo_0.9.1-1_amd64.deb` | `sudo dnf install ./mcbtodo-0.9.1-1.x86_64.rpm` |
| 添加桌面 | `sudo apt install ./mcbtodo-desktop_0.10.1-1_amd64.deb` | `sudo dnf install ./mcbtodo-desktop-0.10.1-1.x86_64.rpm` |
| 只卸载桌面 | `sudo apt remove mcbtodo-desktop` | `sudo dnf remove mcbtodo-desktop` |

AArch64 的包名分别用 `arm64` 和 `aarch64`。保持 IPC 5 时可单独升级核心或桌面。若需切换工作区契约，把匹配的一对包交给包管理器同时升级。请核对事务清单。卸载核心前先退出桌面，移除桌面包并停止正在使用的用户服务。卸载不会删除用户目录下的工作区。Arch 源码与预编译配方分别在 [aur](distro/aur/PKGBUILD.in) 和 [aur-bin](distro/aur-bin/PKGBUILD.in)，只要求核心提供相同协议。

### 直接解压试用

在空目录下载同架构的桌面、核心归档和校验文件后，可解压到同一目录试用。系统菜单入口适用于安装到 `/usr` 的布局。

```sh
for package in mcbtodo mcbtodo-desktop; do
  archive="$package-linux-$(uname -m).tar.gz"
  sha256sum -c "$archive.sha256" && tar xzf "$archive" || exit 1
done
./usr/bin/mcbtodo-desktop --setup
```

## 独立构建与启动

三个平台均可在本目录运行 `cargo build --release --locked`。以下是 Linux 的安装与图形验证步骤。

在本目录使用 stable Rust 1.100 或更新版本、C 编译工具链及 Linux 桌面开发库。Ubuntu 的依赖列表见[桌面 CI](.github/workflows/ci.yml)。运行需要可用的图形会话、Vulkan 驱动和中文字体，推荐 Noto Sans CJK SC。

```sh
git clone https://github.com/MCB-SMART-BOY/mcbtodo-desktop.git
cd mcbtodo-desktop
cargo build --locked
cargo test --locked
cargo tree --locked -e normal --depth 1
./target/debug/mcbtodo-desktop --help
```

也可以解压桌面发行页上的源码包，在源码根目录运行上述 Cargo 命令。构建和单元测试只需要本仓库和 crates.io 依赖。

**Linux 连接服务。** 已有工作区和符合 SDK 运行时要求的服务时，直接启动 `./target/debug/mcbtodo-desktop`，无需在桌面旁另放核心程序。受限用户可通过 `MCB_SESSION` 指定私有会话票据。服务离线时，具名会话不会代替设备所有者启动服务。桌面不直接打开工作区数据库。

**首次建库或启动服务。** 准备符合 SDK 运行时要求的核心可执行文件 `mcbtodo`，可以放在桌面程序旁边。分目录安装时，把下面的示例目录换成实际的绝对路径。

```sh
MCB_RUNTIME_DIR=/opt/mcbtodo/bin ./target/debug/mcbtodo-desktop --setup
```

选择位置并确认后才会建库。创建、升级、从备份恢复或按需启动服务前，桌面会运行所选核心的 `--build-info`。身份或协议不符时会在写入目标前停止。请核对提示中的程序路径和版本后重试。设置 `MCB_RUNTIME_DIR` 后只检查该目录，桌面不会改用旁边或 PATH 中的另一份程序。无需安装独立的 Daemon 或 Worker 程序。

**日程与待处理工作。** 新设备上使用 `--agenda`、`--review`、`--date` 或 `--timezone` 也会先进入首次启动页。确认后会保留指定的视图、日期与时区。在 macOS 和 Windows 上，未指定时区时优先使用配置文件和 `TZ`，再读取设备时区。在 Linux 上，已有初始化完成的默认 Markdown 工作区时，这些快捷入口可以继续打开它。使用 `--markdown` 可明确选择默认 Markdown 工作区并初始化缺失配置。

在 SQLite 工作台上，`--week` 或 `--agenda` 进入周历，`--review` 打开「工作项」里的「待处理」。审阅共享计划请用 `Ctrl+P`。

## 写入与断线恢复

显示「已保存，视图待更新」时只需恢复连接，程序会重新读取。显示「正在核对」时保留原请求 ID，窗口会查找该请求的回执。关闭后用原身份、原会话和原范围重新打开可以继续核对。查不到回执时，先检查工作区中的实际结果，再决定是否手动停止核对。停止核对不会取消原请求。

从 SDK 0.9.0 起，待核对记录包含操作来源。切换版本前请用原客户端核对所有未决请求。新版会拒绝旧格式的非空记录并阻止后续提交，不会删除或重放记录。计划与授权变更要重新读取对应的计划详情或权限列表。

## 集成测试与发行

在仓库根目录运行 `cargo xtask --help` 查看[测试与发行命令](docs/xtask.md)。工具有独立的 Cargo 工作区和锁文件。桌面构建只通过 crates.io 使用 SDK，无需检出核心仓库。

```sh
cargo xtask check-sdk
cargo test --locked --manifest-path xtask/Cargo.toml
cargo xtask aur-test target/debug/mcbtodo-desktop
cargo xtask gui
```

`check-sdk` 构建调试版，校验锁定的依赖、实际启用的特性和链接版本，再输出 JSON。配方测试需要 Bash 和 desktop-file-utils。图形测试需要 curl、Xvfb、xdotool、xclip、ImageMagick、X11 工具、中文字体和 Vulkan 驱动。它在临时目录校验并解出固定的测试核心，使用隔离的用户目录和显示器。已有对应发行归档时可用 `cargo xtask gui --core-archive 文件路径` 跳过下载。测试另一份本地核心可指定 `--runtime-dir 核心所在目录`。测试已打包的桌面可加 `--archive 桌面归档路径`。

[图形回归](tests/gui.rs)包括首次使用、分开安装、跨窗口同步、拖放、手账、表单、会话、审批、断线恢复、撤销和 Markdown 工作台。Linux CI 在每个 PR 和主分支执行全部 14 个确定性场景，标签构建再对解包后的桌面重复执行。直接运行 `cargo test --locked --test gui` 的忽略用例时，可用 `MCB_RUNTIME_DIR` 指向已安装核心的目录，设置 `MCB_TEST_DESKTOP_BINARY` 指向桌面程序的绝对路径。另有两项按需检查。用 `cargo test --locked --test gui -- --ignored --exact native_models --nocapture` 在安装了 Codex 和 OpenCode 的机器上测试真实程序与本地模型应答。把 `native_models` 换成 `measure_frames` 可测量窗口响应。用 `MCB_FRAME_SAMPLES` 指定采样次数，设置 `MCB_COMPARE_DIR` 指向包含另一对核心和桌面程序的目录，可交替采样。

桌面和 `mcbtodo-client` 共享主版本和中版本，补丁独立。升级 SDK 时更新精确版本和锁文件。`mcbtodo-desktop --build-info` 报告桌面、链接的 SDK 和所需 IPC，契约取自 SDK。CI 在 [tests/core-release.json](tests/core-release.json) 记录测试核心及六份归档的 SHA-256，确保构建机使用可复现的样本。固定的测试输入不进入运行要求或系统包依赖。推送 `v<桌面版本>` 标签后，GitHub Actions 在 Linux、macOS 和 Windows 的 ARM64 与 x86_64 原生机器上分别构建并测试。发布前统一核对六份桌面归档的架构、工作区契约、来源记录和 SHA-256，并核对两台 Linux 构建机生成的源码归档完全一致。Linux 另提供 DEB 和 RPM。

在干净的对应标签检出中，Linux 可执行 `cargo xtask package /tmp/desktop-dist` 复现本机架构打包。macOS 和 Windows 在完成 release 构建后执行 `cargo xtask portable target/dist`。输出目录须尚不存在。[发行指南](docs/xtask.md)列出系统打包工具、六种构建的合并校验和隔离升级步骤。[Arch 配方说明](distro/aur/README.md)介绍如何生成源码包与预编译包。

## 从第一项工作开始

以下操作对应当前源码的单根 SQLite 工作台。首次打开时，核对位置后点「创建本地工作区」。已有数据可选「打开已有工作区」（Linux 上为「打开已有工作区或备份」），也可以用 `mcbtodo-desktop --choose` 重新选择。分步操作、隔离试用和独立的 Markdown 工作台见[桌面使用指南](docs/gui-daily.md)。

**顶栏有「日程」「手账」「关系图」三个入口。** 点左上角的 mcbtodo 标志打开根范围的今日手账。点范围名或按 `Ctrl+Shift+S` 切换范围。管理工作、文档和集合时，从「…」打开「目录与集合」，或按 `Ctrl+S`。

1. 在「日程」的「周」页（`F6`）点「新建工作」或按 `a`，写下标题并创建。把下方「待安排」里的工作拖到周历，松开前核对日期和时间。普通排期松开即保存。同一时间可以并行安排多项工作，无需进入审阅。想先编辑，选中工作按 `t`。
2. 点周历日期或月历（`F7`）的日期格看「当日安排」。点工作标题看详情，点圆圈完成。按 `Ctrl+Z` 撤销，`Ctrl+Shift+Z` 重做。编辑文字时快捷键由输入框处理。
3. 打开「日程」里的「工作项」（`F8`）筛选状态、批量排期。按 `Ctrl+K` 搜索标题或 UUID。右击工作行或点「…」可改名、设截止日或查看依赖。
4. 选中工作按 `F9` 打开「关系图」，沿箭头从前置追到后续。点「显示集合」在原图上对照收录和当日待办。「试排当日」只预览集合变化。要写入时间，回到日程排期。
5. 点「审阅」或按 `Ctrl+P` 核对共享计划。点「会话」或按 `Ctrl+L` 打开当前范围的会话，`Ctrl+N` 新建会话。在输入区选择「本机记录」或可用的 Agent。支持切换模型的连接可按 `Ctrl+Shift+M` 选择模型，在「原始记录」复查命令和回执。

### 关系图

在校园影展示例中，选中「微光短片放映会」，就能看到放映前还要完成的四项工作，以及放映后可以开始的「整理观众留言」和「剪辑影展花絮」。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/04-graph.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/04-graph.png">
  <img alt="蓝色箭头从四项前置工作汇入放映会，再指向两项后续工作。节点标明已完成、可开始或受阻" src="docs/images/film-festival/light/04-graph.png">
</picture>

## 从手账开始

点「手账」阅读当前范围。按 `4`、`5`、`6`、`7` 切换日、周、月、年。日手账中点「新建记录」或按 `i` 另写一篇，按 `e` 编辑最新一篇。旧版单篇日记录保留为「原有记录」，可单独编辑。周、月、年仍各有一篇记录。按 `p` 写计划、`r` 写回顾，`Ctrl+Enter` 保存。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/02-day.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/02-day.png">
  <img alt="日手账展示海报设计和入场路线的两篇记录、当天计划、回顾及三项工作" src="docs/images/film-festival/light/02-day.png">
</picture>

从当天某篇记录创建工作时，点那篇记录的「提取工作」。也可以点「从手账提取」选择已保存的计划或回顾。核对来源和标题后确认。新工作关联整篇原文，这个操作尚不支持整笔撤销。工作行可以直接安排时间或勾选完成。点「全部文档与资源」打开当前范围的目录。

切换到周手账，可以对照本周计划和回顾，从「回看手账」打开某一天的记录。

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/film-festival/dark/03-journal.png">
  <source media="(prefers-color-scheme: light)" srcset="docs/images/film-festival/light/03-journal.png">
  <img alt="周手账展示影展计划、海报修改回顾和按日期排列的每日记录入口" src="docs/images/film-festival/light/03-journal.png">
</picture>

手账是工作区的 Markdown 资源。手写计划不会直接变成待提交的变更，手账也不会自动作为范围说明分享给会话。

## 桌面设置

按 `Ctrl+,` 打开，`Ctrl+F` 搜索功能、快捷键、服务与模型。Esc 返回原处。

- 「日程」可调整周历一屏显示的时长，默认为约 8 小时。点周历工具栏的「8 小时」也能切换为 6、7、8、10 或 12 小时。「偏好排期时段」用于建议空档，范围外也能保存。
- 「外观」是本机主题。「会话」逐项解析设备、用户、工作区世代、父子范围和当前对话的偏好。覆盖可单独清除。
- 「模型与连接」检测已有配置，管理具名本机服务。保存、设为默认、切换会话连接和发送分别执行。
- 「能力与权限」区分本机限制和工作区授权。工作区所有者在核对成员、范围和权限后另行确认变更。终端沿用同一套授权规则。

## 窗口、历史与外观

| 操作 | 影响范围 |
| --- | --- |
| `Ctrl+Shift+N` 新建窗口 | 从当前范围、日期和工作位置打开。新窗口沿用打开时的账号和工作区服务。之后切换账号只影响操作所在的窗口。新窗口不继承多选、草稿、待确认操作或正在进行的 Agent 请求 |
| `Ctrl+W` 关闭当前窗口 | 若本窗口正在接收回复，先请求停止。其他窗口继续使用服务。最后一个窗口关闭后桌面退出，桌面临时拉起的服务随最后一个持有者退出，系统管理的后台服务继续运行 |
| `Alt+←` / `Alt+→` 后退与前进 | 只恢复本窗口的浏览位置，不会重发命令。`Ctrl+H` 查看本窗口在当前范围的操作历史。已提交的工作和计划保存在工作区，已保存的对话可在本机重新打开 |
| `Ctrl+Shift+T` 切换外观 | 顶栏「…」里可选「跟随系统」「浅色」「深色」。同一桌面进程的窗口一起切换。首次启动默认跟随系统。后续启动沿用保存的外观，可用 `--appearance system`、`--appearance light` 或 `--appearance dark` 指定本次外观 |

按 `Ctrl+Shift+P` 搜索命令，`F1` 查看指南。若连接中断，按 `F5` 尝试重连，检查工作状态后再决定是否重试。

新增、改名、日期、排期、完成、重开、撤销和资源管理通过 SDK 的统一写入流程执行。结构化标题按实际内容限制为 4096 字节。如果显示「已保存」，只需等待视图更新。若显示「正在核对」，桌面会用原请求标识查询回执。退出重开后，同一身份进入原范围可继续核对。待核对记录仅保存在设备私有目录，不含会话密钥、工作正文或可重新提交的动作。

## 开发入口

- [窗口请求](src/workspace_client.rs)绑定选择、会话和所见版本。[后台调度](src/desk/session.rs)区分写入、刷新和断线核对。
- [窗口](src/windows.rs)管理事件循环和窗口生命周期。[外观](src/appearance.rs)和[组件](src/components.rs)统一颜色、排版和控件。
- [工作台](src/desk.rs)协调界面和客户端请求。[窗口布局](src/desk/ui/shell.rs)负责范围树和面板开关，[顶栏](src/desk/ui/chrome.rs)负责视图切换。[导航](src/desk/navigation.rs)记录选区和视图，[浏览记录](src/desk/travel.rs)负责位置恢复。[设置](src/desk/ui/settings.rs)管理窗口内的设置页。[会话](src/desk/ui/chat.rs)与[计划审阅](src/desk/ui/plans.rs)通过 `mcbtodo-client` 访问业务能力。
- [启动页](src/setup.rs)处理工作区选择。[Markdown 工作区](src/markdown.rs)通过 `--markdown` 独立打开，使用自己的视图和快捷键。

提交前运行 `cargo fmt --check`、`cargo test --locked` 和 `cargo clippy --locked --all-targets -- -D warnings`。
