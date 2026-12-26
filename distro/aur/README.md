# Arch Linux 桌面包

`mcbtodo-desktop` 从桌面发行源码及锁定的 crates.io SDK 构建，`mcbtodo-desktop-bin` 使用预编译归档。两个包提供相同的桌面程序、菜单入口、图标、运行要求、文档和许可文件，二选一。图形库与界面字体随桌面依赖安装。

两个核心提供者 `mcbtodo`、`mcbtodo-bin` 均可满足桌面要求的 `mcbtodo-workspace-ipc-12-segments-v2.plan-set-v1.vault-v1`。该能力取自桌面链接的 SDK。[核心包](https://github.com/MCB-SMART-BOY/mcbtodo/tree/main/distro/aur)只要继续提供这项能力即可单独升级。更换工作区协议时请同时更换桌面。

从旧版工作区协议升级时，先按[旧库升级说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/release-0.11.md)停服并保存原程序、配置和数据。单换一个包会导致依赖冲突。请在独立构建环境构建新版核心，安装到该环境后再构建新版桌面。在目标系统上把两个已构建的包一起交给同一次 `pacman -U`。不要跳过依赖检查。安装后再按向导转换副本。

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
cargo xtask aur-upgrade "$OLD_CORE" "$CORE" "$DESKTOP" "$NEXT_DESKTOP" "$NEXT_CORE"
```

前两条可在有 desktop-file-utils 和 Bash 的 Linux 环境运行，检查两种配方的依赖、下载名、文件归属和错误运行要求。最后一条在 Arch Linux 上需要 fakeroot、pacman 和本机运行库。五个参数依次指向不兼容核心、当前核心、当前桌面、更新桌面和同协议的更新核心。用临时根目录和独立数据库测试缺失和错误协议拒绝、仅升级核心、仅升级桌面、反向依赖和分别卸载。不会修改宿主机的软件包或服务。
