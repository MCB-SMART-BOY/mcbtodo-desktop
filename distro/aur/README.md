# Arch Linux 桌面包

`mcbtodo-desktop` 从桌面发行源码及锁定的 crates.io SDK 构建，`mcbtodo-desktop-bin` 使用预编译归档。两个包提供相同的桌面程序、菜单入口、图标、运行要求、文档和许可文件，二选一。图形库与界面字体随桌面依赖安装。

安装前先准备 [核心包](https://github.com/MCB-SMART-BOY/mcbtodo/tree/main/distro/aur)。桌面配方声明 `mcbtodo=<核心版本>`，可由 `mcbtodo` 或带版本声明的 `mcbtodo-bin` 满足。核心版本从已发布的 SDK 依赖图读取，独立于桌面版本和 SDK 自身版本。只有桌面使用的核心版本变化时，才需要连同核心一起升级。

## 发行与构建

在 Arch Linux 使用普通账户，准备 Git 标签、Rust、Bash、makepkg 和两个架构的桌面发行文件。将以下文件与每份同名的 `.sha256` 放入同一目录。架构分别为 `x86_64` 与 `aarch64`。

- `mcbtodo-desktop-<桌面版本>-source.tar.gz`
- `mcbtodo-desktop-linux-<架构>.tar.gz`
- `provenance-desktop-linux-<架构>.json`

```sh
cargo xtask aur /path/to/desktop-assets /tmp/desktop-recipes
(cd /tmp/desktop-recipes/mcbtodo-desktop && makepkg --cleanbuild)
(cd /tmp/desktop-recipes/mcbtodo-desktop-bin && makepkg --cleanbuild)
```

第一条命令需要新的输出目录。它检查标签源码、SDK 依赖图、两个架构的来源清单、ELF、校验值与运行要求，再为每个包生成 `PKGBUILD` 和 `.SRCINFO`。缓存名包含桌面名称、桌面版本和对应架构，以区分共享 `SRCDEST` 中的核心包。构建命令需要已安装匹配的核心和配方依赖。以上命令不安装软件，也不向 AUR 发布。

用 `pacman -U` 安装或升级选中的本地包，使用 `pacman -R mcbtodo-desktop` 或 `pacman -R mcbtodo-desktop-bin` 卸载已安装的桌面包。普通卸载保留核心、用户服务和工作区。桌面依赖当前核心时，pacman 会阻止单独删除核心或换成不匹配的版本。

## 回归验证

```sh
cargo build --locked --bin mcbtodo-desktop
cargo xtask aur-test target/debug/mcbtodo-desktop
cargo xtask aur-upgrade "$OLD_CORE" "$CORE" "$DESKTOP" "$NEXT_DESKTOP"
```

前两条可在有 desktop-file-utils 和 Bash 的 Linux 环境运行，检查两种配方的依赖、下载名、文件归属和错误运行要求。最后一条在 Arch Linux 上需要 fakeroot、pacman 和本机运行库，四个参数均为本地包路径。前两个是同名核心包的旧版和目标版，后两个是同名桌面包的两个递增版本，均依赖目标核心。升级测试在临时根目录和独立数据库中检验缺失或不匹配的核心、安装、升级、禁止破坏依赖的事务以及分别卸载。它不会修改宿主机的软件包或服务。
