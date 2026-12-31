# 桌面测试与发行

[从源码构建](../CONTRIBUTING.md) · [两仓联调](#本地-sdk-联调) · [真实窗口](#linux-窗口复测) · [安装验收](#公开安装包验收) · [原生发行](#原生发行)

应用与工具都沿用根目录的 [Rust stable 配置](../rust-toolchain.toml) 和 Cargo 命令别名。请使用最新 stable，升级工具链可运行 `rustup update stable`。从桌面仓库根目录运行 `cargo xtask --help`。入口定义在 [.cargo/config.toml](../.cargo/config.toml)。[xtask](../xtask/Cargo.toml) 是独立的 Cargo 工作区，单独锁定工具依赖，不加入桌面应用的依赖图。这样即使下一版 SDK 尚未上架，也能先构建工具，核对本地 SDK 和归档。两个工作区均使用 Rust 2024、Cargo resolver 3 和独立的依赖锁。工具可独立编译。构建桌面应用使用已发布 SDK。只有本地 SDK 联调与 Android 构建需要同级核心源码。发行验收使用 [CI 固定样本](../tests/core-release.json)，开发联调请用 `cargo xtask gui --runtime-dir DIR` 直接测试其他实现相同工作区契约的可信核心。样本的版本和摘要只校验下载来源。

## 本地 SDK 联调

普通 `cargo build --locked` 使用 crates.io 的 SDK 0.17.1。`check-sdk` 还核对 SDK 清单中 `package.metadata.mcbtodo` 下的 `conversation-api = 1` 和 `native-adapters = 1`，本地联调与发行包共用同一套会话功能。Linux 的[手选程序入口](agents.md#找不到终端里能运行的程序)也使用这份 SDK。改动 SDK 本身时再用下方命令联调源码。

请把 mcbtodo 和 mcbtodo-desktop 检出到同一个父目录，确保 SDK 0.17.1、核心 0.12.5、IPC 13 和 meros-dag 0.2.0 配套。请先在核心仓库构建 `cargo build --locked -p mcbtodo`。以下 Linux 示例从 Desktop 根目录运行，假设核心和桌面均使用默认输出目录。

```sh
cargo xtask local-sdk ../mcbtodo/crates/client --test
cargo xtask check-pair ../mcbtodo/crates/client \
  target/local-sdk/debug/mcbtodo-desktop ../mcbtodo/target/debug/mcbtodo
```

`local-sdk` 复制必要的桌面源码与锁，在临时副本中替换 SDK，解析后按 `--locked` 构建。原仓清单和锁保持不变。它核对解析后的 SDK 及同库依赖来源、特性、第三方声明和实际编译的 Cargo 包标识，再检查桌面程序报告的版本与契约。`meros-dag` 在原始和临时锁中须使用相同的 crates.io 版本与校验和。升级时请一并复核第三方声明和 Android 两个入口各自的锁文件。可用 `--release` 优化构建，`--test` 运行常规测试。设置 `CARGO_TARGET_DIR` 时，请使用命令最后输出的路径。

`check-pair` 用相同的锁定解析流程核对已构建的桌面和核心。两端的 `workspace_ipc`、`workspace_contract` 都必须一致。桌面的要求来自链接的 SDK。这个命令不验证二进制的出处，请只检查可信的本机构建。正式发行仍需运行 `cargo xtask check-sdk`，它只接受来自 crates.io 的稳定版 SDK，并且使用 `--locked`。

### 检查 Linux 测试沙箱

运行 `cargo xtask check-sandbox` 可单独检查受限连接的运行环境。本机项目保持你自己的工作目录和程序权限。它用 SDK 的文件挂载、网络和权限设置在 Bubblewrap 中执行空操作，报告耗时与失败原因。`cargo xtask gui`（含归档模式）以及实际运行窗口的 `sources --test` 会先做同样的检查。缺少隔离能力会直接失败。请勿关闭宿主机的用户命名空间限制。

CI 安装 Bubblewrap 后在一次性 GitHub 托管运行器执行 `cargo xtask setup-runner`。只有探针失败且 AppArmor 启用了用户命名空间限制，才按核心仓库的做法为 `/usr/bin/bwrap` 加载专用配置并复验。本地检查不会改动系统设置。

### 验证本机项目和受限连接

`cargo xtask gui --runtime-dir /绝对路径/核心程序所在目录` 使用本地配套的 `mcbtodo`，桌面仍按根锁核对注册表 SDK。省略该选项时，工具按 `tests/core-release.json` 获取配套正式核心。

常规 `cargo xtask gui` 会用独立 Xvfb、临时项目和模拟协议程序，检查选择项目、附工作、换接收方、单次工具审批和停止。另有可选的真实程序验收，只在装有 Codex 和 OpenCode、没有私人配置且仅可使用回环网络的专用环境运行。把 `MCB_RUNTIME_DIR` 指向配套测试核心所在的绝对目录。

```sh
cargo test --locked --test gui -- --ignored --exact native_models --nocapture --test-threads=1
```

这条命令使用临时 HOME、模拟登录和回环服务。检查受限连接和新建会话，再换成本机项目。回环服务只在请求中包含合成项目的专用标记时返回匹配答案。验收环境的外层隔离由测试方提供。

### 在窗口中测试 Vault

Linux 的 `sources` 接受核心仓库根目录。它沿用同一套锁定的源码构建逻辑，输出目录依次采用 `MCB_SOURCES_TARGET_DIR`、`CARGO_TARGET_DIR`、`target/sources`。给出绝对运行时目录并加上 `--test` 时，工具还会在检查核心契约后运行本库的 Xvfb 用例。

```sh
MCB_RUNTIME_DIR="$(cd ../mcbtodo/target/debug && pwd)" cargo xtask sources ../mcbtodo --test
```

常规 `cargo xtask gui` 也会测试本库来源。需要外部票据的跨库用例只由显式设置 `MCB_VAULT_TICKET` 的 `sources --test` 运行。请使用[合成测试资料和测试票据](vault-sources.md#真实窗口验收)。

### 核对 Android 共用的工作台

从仓库根目录用 `cargo xtask android --help` 查看 Android 工程命令。例如 `cargo xtask android build --check` 检查工具和源码。该入口在 `android/` 工作区运行对应的 `cargo xtask`，命令中的相对路径以该目录为基准。

在 Linux 开发环境运行 `cargo xtask check-shared-desktop --sdk ../mcbtodo/crates/client`，核对 `android/shell` 和 `android/gpui-test` 在 ARM64、x86_64 两个目标上的 Cargo 依赖。两个项目都必须直接依赖本次检出的 Desktop，保留默认的团队、收件箱、资料来源功能，并解析到相同 SDK 版本和特性。开发检查核对根目录的注册表 SDK、本地 SDK 的完整 Cargo 包标识、两入口的特性和 DAG 校验和。不带 `--sdk` 时要求两入口已全部使用同一份注册表 SDK，常规开发检出的 Android 工程仍连着源码，会被拒绝。此命令只检查共享工作台的依赖关系，不能证明 Android 正式包已切换至注册表。正式发行需另行运行 `cargo xtask android registry-release --check <新的暂存目录>`，对照正式构建时的暂存锁。安装和运行测试见 [Android 构建指南](../android/BUILD.md)。

### 更新 CI 核心样本

下载两个架构的核心 Linux tar.gz、两个架构的 CLI 单包 MSIX 和核心 `SHA256SUMS.json`。把 `CORE_DIST` 设为这些文件所在目录的绝对路径，`CORE_COMMIT` 设为已核实的核心 `v0.12.5` 标签指向的完整提交号。以下命令在同一临时目录构建桌面、输出 JSON，再与仓库里的样本比较。

```sh
build=$(mktemp -d) &&
  cargo build --locked --target-dir "$build" --bin mcbtodo-desktop &&
  cargo xtask core-fixture "$CORE_DIST" --version 0.12.5 --commit "$CORE_COMMIT" \
    --binary "$build/debug/mcbtodo-desktop" > "$build/core-release.json" &&
  diff -u tests/core-release.json "$build/core-release.json"
```

同一发行组合应无差异。更换配套版本时同步调整版本号和标签，`diff` 退出 1 表示样本有差异。逐项核准四份摘要和来源后，才在同一终端执行 `cp "$build/core-release.json" tests/core-release.json` 更新样本。若构建或校验失败，请保留仓库原件并重新核对下载。

### Windows MSIX

[MSIX 工作流](../.github/workflows/windows-installer.yml) 以两份正式标签为输入。在干净的 Windows 原生环境执行 `cargo xtask msix-prepare --arch x86_64 --desktop-tag v0.17.1 --core-tag v0.12.5`，ARM64 改用 `--arch aarch64`。只在发行前演练时指定 `--desktop-run-id`。每台主机检查下载来源、归档、程序摘要、PE 架构和 SDK 契约，写入 `target/msix/stage`。

`pack.ps1` 汇总两台主机的输出，使用 Windows SDK 打包并签名。`verify.ps1` 在两个一次性 Windows 环境安装通用包和单架构包，检查内置核心和独立 CLI，并在卸载桌面后用 CLI 重开包外工作区。构建不自动修改发行页。详见[签名与安装](../distro/windows/README.md)。

公开安装检查的 `msix_run_id` 指向同一主分支提交生成的成功签名任务。[安装工作流](../.github/workflows/release-install.yml) 核准来源、两端版本与构建产物的完整摘要，将其中的证明摘要传给两台原生 Windows 主机。检查公开下载时不会以发行页自身的证明作为信任起点。仅原核心 0.12.4 与桌面 0.17.0 的组合可以省略此参数，沿用已审核的固定摘要。

### 旧版 Windows MSI

在 Windows x64 或 ARM64 原生构建机运行 `cargo xtask windows-build --arch x86_64 --desktop-tag v0.17.0 --core-tag v0.12.4`。ARM64 使用 `--arch aarch64`。可选的 `--desktop-run-id` 接收 Desktop 标签对应的 CI 运行编号。工具先校验来源、摘要、PE 架构和两端工作区契约，再用 WiX 构建两份安装包。必须从无 `target/msi` 的干净检出开始。

[旧版安装器工作流](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.17.0/.github/workflows/windows-installer.yml)在一次性 GitHub 托管的 Windows 主机执行 `cargo xtask windows-test --arch x86_64`，验证安装、修复、升级、选装和卸载。分别使用私有核心和独立核心执行所选标签的原生工作区测试，包括目录冲突与核对恢复。最后执行 `cargo xtask winget target/msi/dist` 生成本地清单和摘要，不会提交 WinGet。详见[安装指南](../distro/windows/README.md)。

## Linux 窗口复测

请先在[源码根目录](../CONTRIBUTING.md#运行检查)通过常规单测。需要独立 Xvfb、可用的 Vulkan 驱动、中文字体、xdotool、xclip、X11 键盘与显示工具。检查项目和受限连接前请核对[宿主条件](#检查-linux-测试沙箱)。

从配套核心的发行归档解压 `usr/bin/mcbtodo`，把 `MCB_RUNTIME_DIR` 指向其所在目录。也可用 `cargo xtask gui` 下载并校验当前配套核心。同版恢复演练覆盖取消与重试、回执查询、普通授权失效、重新授权和再次打开。默认使用 Cargo 在本仓库构建的桌面程序。验收发行件时可指定解包后的程序。下例从桌面仓库运行，假设两个 tar 包都已解压到同级的 runtime 目录。

```sh
export MCB_RUNTIME_DIR="$(cd ../runtime/usr/bin && pwd)"
export MCB_TEST_DESKTOP_BINARY="$MCB_RUNTIME_DIR/mcbtodo-desktop"
cargo test --locked --test gui -- --ignored --nocapture --test-threads=1 --skip native_models --skip measure_frames --skip linked_source_via_service
```

[远程窗口演练](../tests/journeys/window/remote.rs) 还需要 OpenSSL 3 和可用的回环网络。用 `cargo test --locked --test gui -- --ignored remote_desktop --nocapture` 可单独复测。测试新建两组证书、临时工作区和私有会话，覆盖证书与范围不匹配、无本机库启动、并行窗口、断线、文件被替换、服务重启、远端完成工作及授权归因、撤权遮盖，并检查接收者本机库的序号始终不变。默认团队构建还需 Bubblewrap 和可用的用户命名空间。测试用隔离的 `/usr/bin/cat` 回显本次合成输入，检查凭证缺失时不会登记执行，确认派发后独立后台进程只向已核对的远程工作区提交一份结果。

[窗口驱动](../tests/journeys/window.rs)启动独立 X 服务、临时 HOME 和 Daemon，操作真实窗口。[双窗口演练](../tests/journeys/window/windows.rs)验证 CLI 草案、两窗同时追赶、单窗确认和关闭后继续工作。[桌面演练](../tests/journeys/window/desktop.rs)回读每次保存的工作，覆盖范围切换与后退、四视图选区、审阅中定位、跨日、选择顺序、取消改期、重叠复核、整批提交与撤回、服务退出和恢复。[安装演练](../tests/journeys/window/install.rs)覆盖同目录、分目录、仅有服务、缺核心、受限身份、协议不匹配以及完成后另一窗口和 CLI 的可见性。[拖放演练](../tests/journeys/window/drag.rs)复查预览、取消和重叠。[连接演练](../tests/journeys/window/connect.rs)需安装 OpenCode 和 Codex，使用临时配置和本机回放的模型响应，验证从空日程连接到首条回复。[查找与收件](../tests/journeys/window/inbox.rs)验证同名收件按原编号整理。[任务中心和计时](../tests/journeys/window/center.rs)验证重复执行编号、确认时机、共享结果与下一条草稿。[手账演练](../tests/journeys/window/journal.rs)核对修订和提取的工作。窗口演练不覆盖原生 Wayland、真实输入法和连续多日使用。旧版逐项鼠标和截图记录见[原演练](https://github.com/MCB-SMART-BOY/mcbtodo/tree/a839eff68a6ab2be8ecad1d21e32675549d347a5/gui)。

## 脚本审计与命令对照

原 `scripts/` 目录的八个 Bash 文件和一个 jq 文件均已移除。下表也列出从 CI 迁出的逻辑。

| 原入口 | 当前入口 | 检查范围 |
| --- | --- | --- |
| `check-sdk.sh`、`sdk-graph.jq` | `cargo xtask check-sdk [--binary PATH]` | crates.io 来源、精确锁定、解析后的特性、第三方声明、链接的 SDK 版本、工作区契约 |
| `test-sdk.sh` | `cargo test --locked --manifest-path xtask/Cargo.toml` | 版本、来源、特性和依赖边界的正反例，以及发行工具回归 |
| `package.sh` | `cargo xtask package NEW_OUT` | 校验标签，从 Git 归档全新构建，生成桌面归档、系统包、来源记录和摘要 |
| `system-packages.sh` | `cargo xtask system-packages STAGE OUT` | 用已准备的桌面文件生成并解包检查 DEB、RPM，两个目录都须存在 |
| `test-upgrade.sh` | `cargo xtask test-upgrade CORE_DIR DESKTOP_DIR NEXT_BINARY NEXT_CORE_DIR` | 核心套件以这四个参数验证同契约的 DEB、RPM 测试补丁 |
| `aur.sh` | `cargo xtask aur ASSETS NEW_OUT` | 验证标签源码和两架构归档，生成两份 PKGBUILD 和 .SRCINFO |
| `aur-test.sh` | [`cargo xtask aur-test BINARY`](../distro/aur/README.md#回归验证) | 检查模板与包文件。两种桌面都要求完整协议，下一版预编译桌面另要求 `mcbtodo-bin` |
| `aur-upgrade.sh` | `cargo xtask aur-upgrade CORE DESKTOP NEXT_DESKTOP NEXT_CORE` | 用同名、同契约的新旧包验证独立更新和卸载保护。预编译桌面的新包须配预编译核心，旧混装迁移见[配套升级](../distro/aur/README.md#配套升级) |
| CI 图形测试 | `cargo xtask gui [--core-archive PATH] [--archive PATH]` 或 `cargo xtask gui --runtime-dir DIR [--archive PATH]` | 校验测试核心来源和工作区契约，在独立显示器运行窗口回归，包括同版本备份恢复、取消、重试、切换和重新授权 |
| CI 合并与发布 | `cargo xtask release BUILDS NEW_OUT` | 核对标签、来源记录、文件集合、摘要、ELF 和 PE 架构、SDK 和协议，合并四套产物 |

## 公开安装包验收

0.x 主线允许破坏性变更，只验证当前工作区契约。桌面、SDK 和核心须按当前发行要求配套，IPC 号和完整契约必须一致。历史版本的验收材料随当时的标签保留。核心仓库的套件工作流仍调用四参数 `test-upgrade`，在当前契约内验证独立替换，不要求下载历史核心。

两仓发行附件齐备后，手动运行[公开安装验收](../.github/workflows/release-install.yml)，输入一对版本号。Windows 默认检查 `msix`，可选 `msi` 验收旧版，或选 `both` 同时复核两种安装方式。工作流只读，分别解析两个标签，在 Linux 和 Windows 的 x64、ARM64 上核对来源、摘要、平台、实际安装字节、SDK 和运行契约。在本机复验时，从两个可信标签取得完整提交号并运行下列命令。

```sh
cargo xtask release-install archive \
  --core-version 0.12.5 --core-commit "$CORE_COMMIT" \
  --desktop-version 0.17.1 --desktop-commit "$DESKTOP_COMMIT"
```

公开归档和传统安装器的检查用实际安装的核心创建临时工作区，写入任务，验证备份并恢复到新目录。新进程须能重读两次写入的完整回执和任务。卸载后逐项核对源库、备份、副本、选择与偏好。

- `archive` 在 Linux 上解压 tar.gz，检查服务套接字和进程映像。在 Windows 上从已核准的 MSIX 提取程序，核对两端构建摘要，另记 EXE 的 Authenticode 状态。
- Linux 使用 `packages` 在 Bubblewrap 内验证 DEB、RPM 的依赖拒绝、安装与卸载。需要 dpkg、RPM 构建工具、desktop-file-utils 和可用的用户命名空间。外部库与字体使用测试包提供。Arch 的本机验收见[配方说明](../distro/aur/README.md)。
- Windows 的 `msix` 仅在 GitHub 托管的一次性 Windows 主机执行。先从独立构建记录取得 `provenance-windows-msix.json` 的 SHA-256，核准来源和证书，在 `msix_run_id` 填入成功的构建号。只有已核准的 0.12.4 与 0.17.0 组合可用[内置摘要](../xtask/src/release_install/msix.rs)。请勿用待验收下载页自行声明的摘要替代。`cargo xtask release-install msix` 使用与 `archive` 相同的四个版本和提交参数，交叉核对两仓的校验清单、证书、来源、私有核心与独立 CLI。通用包与单架构包按不同顺序安装卸载，检查执行别名和包外工作区。
- Windows 的 `msi` 限一次性原生 GitHub 托管运行器。检查私有核心来源、注册表、快捷方式、修复、选装和卸载。x64 运行器必须用 WinGet 验证两份公开清单，ARM64 有工具时也校验两份。各机只安装本机架构的 MSI。

## 第三方声明

`cargo xtask check-sdk` 和打包流程会用桌面根目录的完整 `Cargo.lock` 核对 [第三方声明](../THIRD-PARTY-NOTICES.md)，包括仅在其他平台使用的依赖。每个列出的 Rust 包须有唯一的锁定版本。开发和正式构建均核对 meros-dag 的注册表校验和。已发布依赖需有一条 `[包名 版本](https://crates.io/crates/包名/版本)` 链接。更新依赖时同步修改链接文字和地址。新增需要注明版本的 Rust 包时，将名称加入 [notices.rs](../xtask/src/notices.rs) 中的 `CRATES`。包移除或出现多版本时须重新核对归属和许可。图标等非 Rust 资源的版本仍需人工核对。

Linux 的[窗口与渲染后端](../vendor/mcbtodo-gpui-linux/README.md)将上游 Linux 平台与桌面的两次模糊绘制放在同一包。源码、AUR 和 GitHub 构建使用 `vendor/mcbtodo-gpui-linux`。Cargo 打包时将同一依赖规范化为精确的注册表版本。Linux 解析图只允许一套后端。升级时核对上游来源、许可证和锁文件，再检查弹窗背景与关闭后的重绘。

## 发布 Cargo 包

先核对公开 SDK 0.17.1 和配套核心 0.12.5，运行 `cargo xtask check-sdk`。Linux 需要 `mcbtodo-gpui-linux 0.14.1`。从干净的桌面检出先发布该后端，核对注册表归档与本地源码，再发布桌面包。后端的[单元测试](../vendor/mcbtodo-gpui-linux/README.md#backend-tests)使用固定版本字体，打包和安装不使用这些测试字体。

从干净的桌面提交运行 `cargo package --locked` 和 `cargo publish --locked --dry-run`，核对规范化清单、二进制资源、许可证和 Git 来源。核准后仅发布桌面主包，在空目录按 [Cargo 安装](install.md#用-cargo-安装)复核版本、共享模型绑定、启动、模糊和关闭。以后若修改 Linux 后端，先在单独提交更新其版本、核对来源、测试并发布，通过注册表下载校验后再打包桌面主包。不要在用户的 Cargo 配置中设置补丁。

## 原生发行

同时发布核心、桌面与 Android 时，在核心仓库运行 [`cargo xtask ship`](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/ship.md)。先用 `plan` 核对两个主分支的提交和版本。正式执行会在核心公开后核对四个归档及 SDK，必要时只更新 `tests/core-release.json` 与五处锁文件。工具生成的注释标签以 `mcbtodo ship v` 开头。此类标签的 [CI](../.github/workflows/ci.yml) 核对四个平台后交付 `desktop-distribution`，由核心仓库统一创建发行页。普通标签继续沿用下方的独立发布流程。

`android/` 中的 `cargo xtask production-id` 与生产 APK 读取相同的应用 ID、版本和版本代码。输出以制表符分隔，无需签名密钥。改版时应与核心的验收程序一起更新。


在 Linux x86_64 或 aarch64 使用原生 GNU 工具链。除[编译依赖](../README.md#独立构建与启动)外，准备 Git、desktop-file-utils、dpkg-dev、binutils、rpm、rpm2cpio 和 cpio。打包前要求工作区干净，HEAD 与桌面版本对应的 `v<版本>` 标签一致。打包使用独立的编译目录，归档仅含桌面程序、启动项、图标、运行要求、文档及许可证。

Windows 使用 x86_64 和 ARM64 原生机器。在每台机器上先运行 `cargo build --release --locked --bin mcbtodo-desktop`，再运行 `cargo xtask portable target/dist`。工具按固定摘要下载配套核心，在临时目录验证解包、SQLite 建库、跨窗口排期和重启。

将两份 Windows 输出分别放入 `BUILDS/desktop-windows-x86_64` 和 `BUILDS/desktop-windows-aarch64`。加上下面两套 Linux 输出，`BUILDS` 下须恰好有四个目录。复核历史版本时按原标签的来源证明和校验表取件，不把历史附件放进新发行目录。

1. 在两台 Linux 原生构建机上分别运行 `cargo xtask package NEW_OUT`，将输出分别放在 `BUILDS/desktop-x86_64`、`BUILDS/desktop-aarch64`。
2. 在同一标签检出中运行 `cargo xtask release BUILDS NEW_OUT`。此命令只校验并汇集四个平台的内部产物。桌面 CI 提供 `desktop-distribution`，由[核心仓库的发布流程](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/ship.md)统一生成发行说明和下载清单。
3. [生成 Arch 配方](../distro/aur/README.md)只需源码、桌面归档、来源记录及对应摘要。生成器读取 ELF 头检查外来架构，不执行另一架构的程序。

DEB 和 RPM 升级回归需要允许用户命名空间的 Linux 和 util-linux。用普通账户运行以下命令，工具会用 `unshare` 单独为升级测试映射用户身份。前两个目录各放一对当前架构的 DEB 和 RPM，第三项是契约不变的更高版本桌面可执行文件，第四项是同契约的更新核心包目录。只使用可信的本地包。测试在临时根目录和私有包数据库中检查依赖拒绝、文件归属、核心与桌面的分别升级、卸载、重装和示例工作区数据。

```sh
cargo xtask test-upgrade CORE_DIR DESKTOP_DIR NEXT_BINARY NEXT_CORE_DIR
```

## 保留的原生接口

[Actions 工作流](../.github/workflows/ci.yml)保留原生运行器、依赖安装、Cargo 检查、构建产物传递和发布权限。[源码配方](../distro/aur/PKGBUILD.in)与[预编译配方](../distro/aur-bin/PKGBUILD.in)保留 makepkg 要求的 Bash 变量和函数。Rust 负责生成配方与验证规则，调用 Bash 执行实际配方测试。预编译包不需要 Rust。系统包格式和事务交给各发行版工具。工具不需要 jq。
