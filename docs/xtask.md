# 桌面测试与发行

从桌面仓库根目录运行 `cargo xtask --help`。入口定义在 [.cargo/config.toml](../.cargo/config.toml)。[xtask](../xtask/Cargo.toml) 是独立的 Cargo 工作区，单独锁定工具依赖，不加入桌面应用的依赖图。构建应用和工具均无需核心源码。核心作为独立软件包提供，图形测试默认使用 [CI 固定样本](../tests/core-release.json)，可用 `cargo xtask gui --runtime-dir DIR` 直接测试其他实现相同工作区契约的可信核心。样本的版本和摘要只校验下载来源。

## 脚本审计与命令对照

原 `scripts/` 目录的八个 Bash 文件和一个 jq 文件均已移除。下表也列出从 CI 迁出的逻辑。

| 原入口 | 当前入口 | 检查范围 |
| --- | --- | --- |
| `check-sdk.sh`、`sdk-graph.jq` | `cargo xtask check-sdk [--binary PATH]` | crates.io 来源、精确锁定、解析后的特性、第三方声明、链接的 SDK 版本、工作区契约 |
| `test-sdk.sh` | `cargo test --locked --manifest-path xtask/Cargo.toml` | 版本、来源、特性和依赖边界的正反例，以及发行工具回归 |
| `package.sh` | `cargo xtask package NEW_OUT` | 校验标签，从 Git 归档全新构建，生成桌面归档、系统包、来源记录和摘要 |
| `system-packages.sh` | `cargo xtask system-packages STAGE OUT` | 用已准备的桌面文件生成并解包检查 DEB、RPM，两个目录都须存在 |
| `test-upgrade.sh` | `cargo xtask test-upgrade CORE_DIR DESKTOP_DIR NEXT_BINARY NEXT_CORE_DIR` | 在用户命名空间内验证 DEB、RPM 安装和升级 |
| `aur.sh` | `cargo xtask aur ASSETS NEW_OUT` | 验证标签源码和两架构归档，生成两份 PKGBUILD 和 .SRCINFO |
| `aur-test.sh` | `cargo xtask aur-test target/debug/mcbtodo-desktop` | 比较源码与预编译配方的依赖和文件，拒绝错误的运行要求 |
| `aur-upgrade.sh` | `cargo xtask aur-upgrade OLD_CORE CORE DESKTOP NEXT_DESKTOP NEXT_CORE` | 用五个本地包验证临时 pacman 根目录内的真实事务 |
| CI 图形测试 | `cargo xtask gui [--core-archive PATH | --runtime-dir DIR] [--previous-core-archive PATH] [--archive PATH]` | 校验测试核心来源和工作区契约，在独立显示器运行窗口回归，包括使用[旧核心](../tests/previous-core.json)创建旧库、取消升级、核对副本、切换和重新授权 |
| CI 合并与发布 | `cargo xtask release BUILDS NEW_OUT` | 核对标签、来源记录、文件集合、摘要、ELF、Mach-O 和 PE 架构、SDK 和协议，合并六套产物 |

## 第三方声明

`cargo xtask check-sdk` 和打包流程会用桌面根目录的完整 `Cargo.lock` 核对 [第三方声明](../THIRD-PARTY-NOTICES.md)，包括仅在其他平台使用的依赖。每个列出的 Rust 包须有唯一的锁定版本和一条 `[包名 版本](https://crates.io/crates/包名/版本)` 链接。更新依赖时同步修改链接文字和地址。新增需要注明版本的 Rust 包时，将名称加入 [notices.rs](../xtask/src/notices.rs) 中的 `CRATES`。包移除或出现多版本时须重新核对归属和许可。图标等非 Rust 资源的版本仍需人工核对。

## 原生发行

在 Linux x86_64 或 aarch64 使用原生 GNU 工具链。除[编译依赖](../README.md#独立构建与启动)外，准备 Git、desktop-file-utils、dpkg-dev、binutils、rpm、rpm2cpio 和 cpio。打包前要求工作区干净，HEAD 与桌面版本对应的 `v<版本>` 标签一致。打包使用独立的编译目录，归档仅含桌面程序、启动项、图标、运行要求、文档及许可证。

macOS 和 Windows 各用 ARM64 与 x86_64 原生机器。先运行 `cargo build --release --locked --bin mcbtodo-desktop`，再运行 `cargo xtask portable target/dist`。工具校验可执行文件架构，检查解包后的桌面入口，按固定摘要下载配套核心，使用临时目录测试 SQLite 建库、跨窗口排期和重启。将输出放入 `BUILDS/desktop-<系统>-<架构>`，系统名为 `macos` 或 `windows`，架构为 `aarch64` 或 `x86_64`。

1. 在两台 Linux 原生构建机上分别运行 `cargo xtask package NEW_OUT`，将输出分别放在 `BUILDS/desktop-x86_64`、`BUILDS/desktop-aarch64`。
2. 在同一标签检出中运行 `cargo xtask release BUILDS NEW_OUT`。默认只在本地合并验证。只有原仓库推送对应标签的 CI 显式传入 `--publish` 才调用 GitHub CLI 发布。
3. [生成 Arch 配方](../distro/aur/README.md)只需源码、桌面归档、来源记录及对应摘要。生成器读取 ELF 头检查外来架构，不执行另一架构的程序。

DEB 和 RPM 升级回归需要允许用户命名空间的 Linux 和 util-linux。用普通账户运行以下命令，工具会用 `unshare` 单独为升级测试映射用户身份。前两个目录各放一对当前架构的 DEB 和 RPM，第三项是契约不变的更高版本桌面可执行文件，第四项是同契约的更新核心包目录。只使用可信的本地包。测试在临时根目录和私有包数据库中检查依赖拒绝、文件归属、核心与桌面的分别升级、卸载、重装和示例工作区数据。

```sh
cargo xtask test-upgrade CORE_DIR DESKTOP_DIR NEXT_BINARY NEXT_CORE_DIR
```

## 保留的原生接口

[Actions 工作流](../.github/workflows/ci.yml)保留原生运行器、依赖安装、Cargo 检查、构建产物传递和发布权限。[源码配方](../distro/aur/PKGBUILD.in)与[预编译配方](../distro/aur-bin/PKGBUILD.in)保留 makepkg 要求的 Bash 变量和函数。Rust 负责生成配方与验证规则，调用 Bash 执行实际配方测试。预编译包不需要 Rust。系统包格式和事务交给各发行版工具。工具不需要 jq。
