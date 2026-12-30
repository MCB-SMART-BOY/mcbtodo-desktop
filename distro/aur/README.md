# Arch Linux 桌面包

在 x86_64 或 aarch64 上，先按下表选一列，再核对 AUR 的实际依赖。只想试用时，可直接[下载两个归档](../../docs/install.md#linux-免安装)，不用 makepkg。其他发行版见 [Linux 系统包](../../docs/install.md#linux-系统包)。

| 组件 | 直接用发行程序 | 本机编译 |
| --- | --- | --- |
| 核心 0.12.4 | [mcbtodo-bin](https://aur.archlinux.org/packages/mcbtodo-bin) | [mcbtodo](https://aur.archlinux.org/packages/mcbtodo) |
| 桌面 0.17.0 | [mcbtodo-desktop-bin](https://aur.archlinux.org/packages/mcbtodo-desktop-bin) | [mcbtodo-desktop](https://aur.archlinux.org/packages/mcbtodo-desktop) |

**从 0.14.0 起**，`mcbtodo-desktop-bin` 要同时依赖 `mcbtodo-bin` 和匹配的工作区协议。要保留源码核心 `mcbtodo`，请选择源码桌面 `mcbtodo-desktop`。源码桌面仍按完整协议选核心，两种核心都能提供。已发 0.13.0-1 两款桌面只要求协议，旧混装升级请先看[配套升级](#配套升级)。

桌面源码包按发行锁从 crates.io 取 SDK，需要 Rust stable。两种桌面包都提供应用菜单、图标和离线说明，需要可用的 Vulkan 驱动。

## 先看配方是否配套

GitHub 发布和 AUR 更新分开进行。在一个空目录里用普通账户取得两份配方。以下选预编译版。要全套本机编译，去掉两个仓库名里的 `-bin`，保留最后的 `core` 和 `desktop` 目录名。

```sh
git clone https://aur.archlinux.org/mcbtodo-bin.git core
git clone https://aur.archlinux.org/mcbtodo-desktop-bin.git desktop
grep -E 'pkgver =|provides = mcbtodo-workspace-' core/.SRCINFO
grep -E 'pkgver =|pkgrel =|depends = mcbtodo' desktop/.SRCINFO
```

若桌面列出 `depends = mcbtodo-bin`，安装前用 `pacman -Q mcbtodo-bin` 核实包名，仅安装了 `mcbtodo` 不够。核心的 `provides` 和桌面的 `depends` 还应包含同一个完整名称。以核心 0.12.4 和桌面 0.17.0 为例，需同时看到

```text
mcbtodo-workspace-ipc-13-segments-v2.plan-set-v2.vault-v1.errors-v1
```

如果桌面仍是 0.12.0，它需要 IPC 12。请停在这里，等待配方更新，或改用上面的免安装路径。不要改写依赖或跳过检查。桌面仓库里的 `PKGBUILD.in` 是模板，实际 AUR 配方另含发行文件的校验值。

## 首次安装

以下假设系统有 Git、base-devel 和可用的 pacman 仓库。已装旧版的用户请先看[配套升级](#配套升级)。查看两个目录的 `PKGBUILD` 和相关文件，核对下载源、摘要和执行步骤，确认信任后再运行 makepkg。以下两步会请求管理员确认安装依赖和软件包。先装核心，成功后再装桌面。

```sh
(cd core && makepkg --syncdeps --install) &&
  (cd desktop && makepkg --syncdeps --install)
```

已装核心的包名和协议都满足桌面依赖，才可只执行第二个括号里的命令。安装后检查实际程序。

```sh
bin=/usr/bin
"$bin/mcbtodo" --build-info
"$bin/mcbtodo-desktop" --build-info
```

两端的 `workspace_ipc` 都应为 13，`workspace_contract` 都应为 `segments-v2.plan-set-v2.vault-v1.errors-v1`。核心包含用户服务单元。第一次试用请按[两个终端共用试用库](../README-linux.md#两个终端共用试用库)操作，两个窗口都选 `bin=/usr/bin`。离线时打开 `/usr/share/doc/mcbtodo-desktop/README.md`。已有工作区的用户可从应用菜单启动。

## 配套升级

旧机器如已混装 `mcbtodo` 和 `mcbtodo-desktop-bin`，先停写、退出桌面、停止旧服务，备份配置和工作区并保留原安装包。保留源码核心时换用源码桌面。继续用预编译桌面时，准备同一架构的 `mcbtodo-bin` 和 `mcbtodo-desktop-bin` 两份成品包，在同一次安装事务中核准替换源码核心。看到包名、移除清单或协议不符就取消，保留原配套。不要先卸核心、跳过依赖检查或强制降级。

已有桌面时，pacman 可能拒绝单换核心，也可能拒绝单换桌面。先按[升级和回退](https://github.com/MCB-SMART-BOY/mcbtodo/blob/v0.12.4/docs/release-0.12.4.md#升级和回退)停服并保存原程序、配置和数据。在独立构建环境准备好两份本机包，再按[核心与桌面一起升级](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/distro/aur/README.md#升级到-ipc-13)将两个成品包交给同一次 `pacman -U`。更新软件包不会自动转换工作区。

只卸载桌面时，根据已装包名选 `sudo pacman -R mcbtodo-desktop` 或 `sudo pacman -R mcbtodo-desktop-bin`，确认移除清单再继续。普通卸载保留核心、用户服务和工作区。

## 发行与构建

维护者请在桌面仓库的 Git 检出根目录运行以下命令，需要 Rust stable、Bash 和 makepkg。先用 `git rev-parse --verify refs/tags/v0.17.0^{commit}` 核对本地标签指向的完整提交号。解开的源码包没有 Git 标签，只能作为待验证的输入。从[该版桌面发行页](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.0)下载以下五个文件和各自的 `.sha256`，同名放进新的 `desktop-assets` 目录。两个架构的文件都要取。

- `mcbtodo-desktop-0.17.0-source.tar.gz`
- `mcbtodo-desktop-linux-{x86_64,aarch64}.tar.gz`
- `provenance-desktop-linux-{x86_64,aarch64}.json`

```sh
recipes=$(mktemp -d) &&
  cargo xtask aur "$PWD/desktop-assets" "$recipes/packages"
```

工具校验标签源码、SDK 依赖图、两架构来源清单、ELF、校验值与运行要求，输出目录 `packages` 必须尚不存在。成功后，`mcbtodo-desktop` 和 `mcbtodo-desktop-bin` 两个子目录各有 `PKGBUILD` 和 `.SRCINFO`。在安装好配套核心及配方依赖的独立 Arch 环境中构建。

```sh
(cd "$recipes/packages/mcbtodo-desktop" && makepkg --cleanbuild)
(cd "$recipes/packages/mcbtodo-desktop-bin" && makepkg --cleanbuild)
```

这里不安装软件或向 AUR 发布。共享 `SRCDEST` 时，缓存名包含桌面名称和版本，预编译归档还带架构，避免和核心归档混用。

## 回归验证

在桌面仓库根目录运行。第一组需要 Linux、Rust stable、desktop-file-utils 和 Bash。把本次构建和检查指向同一新目录，避免误检旧的 `target/debug` 程序。

```sh
build=$(mktemp -d) &&
  cargo build --locked --target-dir "$build" --bin mcbtodo-desktop &&
  cargo xtask aur-test "$build/debug/mcbtodo-desktop"
```

`aur-test` 核对两种配方的下载名、文件归属和完整协议，另检查预编译模板明确依赖 `mcbtodo-bin`，源码模板不限定核心包名。

第二组请在 Arch Linux 上用普通账户运行，无需 sudo。工具使用 fakeroot、pacman、本机运行库、临时根目录和独立包数据库。先把 `CORE`、`DESKTOP` 分别设为当前核心和桌面的**成品包绝对路径**。

新预编译桌面配源码核心应当拒绝。缺包名依赖的旧预编译桌面只作旧配套起点。若要测升级，`NEXT_DESKTOP`、`NEXT_CORE` 分别指向更高版本、同一工作区契约的桌面和核心成品包。每个组件的新旧包名必须相同，且按 `vercmp` 比较版本严格递增。源码包和预编译包各验一轮，不能在一次升级中从源码包换成 `-bin`。

升级测试还会比较两版 `/usr/bin/mcbtodo` 的 SHA-256。只提高核心配方的 `pkgrel`、沿用原程序会被拒绝。没有新版核心程序时，仅运行下面的 `aur-install`。

```sh
cargo xtask aur-install "$CORE" "$DESKTOP"
cargo xtask aur-upgrade "$CORE" "$DESKTOP" "$NEXT_DESKTOP" "$NEXT_CORE"
```

`aur-install` 验证依赖缺失、实际配套、服务、备份恢复和回执，检查卸载后工作区和偏好仍在。`aur-upgrade` 再检查独立替换、反向依赖和卸载。
