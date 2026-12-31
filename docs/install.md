# 下载、核验和启动

桌面程序显示工作和接收输入。核心负责写入、权限和回执。已有库先看[升级和回退](recovery.md#如何升级)。手机只装[Android 版](../android/README.md)。

本页对应 Desktop 0.17.0，带有三栏布局、全局搜索和[系统托盘](gui-daily.md#从系统托盘找回窗口)。如下载项尚未列在发行页，请保留现有安装。使用 0.13.0 时可查阅[发布版操作手册](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/8f22d233dd0d127042ecbb4f9a5f90a5fadcd633/docs/gui-daily.md)。

## 用 Cargo 安装

以下命令适用于 Desktop 0.17.0、核心 0.12.4 都已发布到 crates.io 的环境。使用最新 Rust stable 和[原生开发库](../CONTRIBUTING.md#只构建桌面)。Linux 运行时仍需图形会话、可用的 Vulkan 驱动和字体。Windows 请在带 MSVC 和 Windows SDK 的开发环境中构建。

```sh
cargo install --locked --version '=0.12.4' mcbtodo
cargo install --locked --version '=0.17.0' mcbtodo-desktop
mcbtodo --build-info
mcbtodo-desktop --build-info
```

两条安装命令通常把程序放进同一个 Cargo 的 `bin` 目录。它们不会注册系统服务、创建应用菜单快捷方式或安装 Android 应用。核对两个程序都来自预期目录，若设置了 `MCB_RUNTIME_DIR`，还要核对这个目录中的核心。确认 IPC 13 与完整契约一致后，运行 `mcbtodo-desktop --choose`。已有工作区的升级先做[备份](recovery.md#如何升级)。

## 先核对配套

[桌面 0.17.0][desktop] 配套[核心 0.12.4][core]。Windows Desktop MSIX 自带核心。旧版 MSI 也可保留默认选中的 **Private core**。使用独立程序时，请同时下载对应架构的桌面和核心，运行两个程序的 `--build-info`，确认 `workspace_ipc` 都是 13，`workspace_contract` 都是 `segments-v2.plan-set-v2.vault-v1.errors-v1`。

IPC 是两个程序通信时的协议号，契约说明它们对工作区数据和操作的约定。两项都要一致。桌面已内置 SDK 0.17.0，无需另装。遇到「找不到核心程序」或版本不符，先查程序路径、版本和执行权限，**不要新建、转换或删除工作区**。

## 按平台下载

Windows 可以直接选[自动匹配架构的 Desktop MSIX](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows.msixbundle)，安装前先[核对自签名证书](../distro/windows/README.md#先核对签名)。

官方桌面发行只覆盖 Linux 和 Windows，各有 x64 和 ARM64。Windows 的 Intel 和 AMD 电脑选 x64，Windows on Arm 选 ARM64。Linux 可用 `uname -m` 查看，`x86_64` 对应 x64，`aarch64` 对应 ARM64。

| 安装包 | x64 | ARM64 |
| --- | --- | --- |
| [Windows MSIX](#windows) | [桌面 x64](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-x86_64.msix) | [桌面 ARM64](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-aarch64.msix) |
| Windows MSI | [安装 MSI][msi-x64] | [安装 MSI][msi-arm] |
| Linux DEB | [桌面][debian-x64] · [核心][debian-x64-core] | [桌面][debian-arm] · [核心][debian-arm-core] |
| Linux RPM | [桌面][fedora-x64] · [核心][fedora-x64-core] | [桌面][fedora-arm] · [核心][fedora-arm-core] |
| Linux tar.gz | [桌面][linux-x64] · [核心][linux-x64-core] | [桌面][linux-arm] · [核心][linux-arm-core] |
| Win ZIP | [桌面][windows-x64] · [核心][windows-x64-core] | [桌面][windows-arm] · [核心][windows-arm-core] |

归档文件请核对[桌面][desktop]和[核心][core]发行页的同名 `.sha256`。桌面安装器分别提供 [MSIX 清单](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/SHA256SUMS-windows-msix)和 [MSI 清单](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/SHA256SUMS-windows-msi)。文件名和摘要必须都匹配。校验值只能帮助检查文件完整性，请先确认下载页所属仓库。离线使用前带齐程序和校验值。

## Windows

只用图形界面时选 [Desktop MSIX](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows.msixbundle)。它使用本次构建的自签名证书。请先[核对公钥证书、信任位置和安装包](../distro/windows/README.md#先核对签名)，再打开文件安装。没有管理员权限或不想更改信任设置时，可将两份 ZIP 中的 `mcbtodo.exe` 和 `mcbtodo-desktop.exe` 放在同一目录运行。原始 EXE 和旧 MSI 未附发布者签名。

从开始菜单打开 **mcbtodo Desktop**。SQLite 工作区、冷备份和恢复副本都须放在包外的本机 NTFS 卷上。仅在终端也需要 `mcbtodo` 时另装[独立 CLI](https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-cli-windows.msixbundle)。安装两份包后可运行[两项工作练习](first-work.md#windows-在新目录建库)。

[安装卷、快捷方式和命令别名](../distro/windows/README.md#可选设置) · [保留原有 MSI](../distro/windows/README.md#兼容原有-msi-安装)

## macOS

以下仅供复验旧版。macOS 已退出官方构建、发布和安装验收。Apple Silicon 的 [Desktop 0.13.0 归档][macos-arm]与[核心 0.12.0 归档][macos-arm-core]仍在原发行页。其他历史附件及系统要求请查各自的[桌面][desktop]和[核心][core]发行记录。

解压两个归档，将 `mcbtodo` 放在 `mcbtodo-desktop.app` 旁。应用采用临时签名，未经 Apple 公证。Gatekeeper 可能拒绝运行。请遵循设备的系统信任策略。

在下载目录运行 `shasum -a 256 -c 文件名.sha256`，逐一核对桌面与核心，文件名用实际下载名替换。检查通过再打开应用。也可照[两项工作练习](first-work.md#找到程序)核对版本。其他进程要写同一库时，请先关闭使用该库的全部桌面窗口。

## Linux 免安装

需要图形会话、Vulkan 驱动和中文字体。将本机架构的两份 tar.gz 和同名 .sha256 文件放入**新目录**，在该目录打开 Bash。先校验两份原件，再解压。失败时停下核对文件名和对应版本。

```bash
(
  set -e
  for name in mcbtodo mcbtodo-desktop; do
    sha256sum -c "$name-linux-$(uname -m).tar.gz.sha256"
  done
  tar -xzf "mcbtodo-linux-$(uname -m).tar.gz"
  tar -xzf "mcbtodo-desktop-linux-$(uname -m).tar.gz"
  ./usr/bin/mcbtodo --build-info
  ./usr/bin/mcbtodo-desktop --build-info
)
```

看到两次 `OK` 和[配套输出](#先核对配套)后，留在当前目录，设置两个程序所在位置。

```bash
bin="$PWD/usr/bin"
```

包内的 [Linux 离线说明](../distro/README-linux.md)在 `usr/share/doc/mcbtodo-desktop/README.md`。启动前先看下面的服务检查。

### Linux 试用与系统服务

`--build-info` 一致说明两端版本配套。自动启动还会检查后台服务指向的程序与目录。比如系统单元调用 `/usr/bin/mcbtodo serve`，解压版用的是另一个路径，即使两份程序内容相同也可能被拒绝。

- 已有配套的系统安装，两端优先用 `bin=/usr/bin`。解压版用上面的 `bin`。切勿把旧版核心和新版桌面拼在一起。
- 想从空目录试两项工作，按[影展练习](first-work.md#找到程序)打开两个 Bash 终端。已有单元或不确定时，单项练习也请用[离线说明的两个终端](../distro/README-linux.md#两个终端共用试用库)。这两条路线都只为新目录启动前台服务。
- 打开已有工作区时先核对身份、目录和服务。确认兼容后可用 `MCB_RUNTIME_DIR="$bin" "$bin/mcbtodo-desktop" --choose` 选择。遇到[服务配置不一致](recovery.md#后台服务配置与当前安装不一致)，请保留原单元和原库。

## Linux 系统包

Debian 和 Ubuntu 用 DEB，Fedora 用 RPM。这些命令会修改系统，请只运行当前发行版的一组。示例为 x64，ARM64 须把 `amd64` 换成 `arm64`、`x86_64` 换成 `aarch64`。在下载目录用 `sha256sum -c 文件名.sha256` 逐一校验。

```sh
# Debian / Ubuntu
sudo apt install ./mcbtodo_0.12.4-1_amd64.deb ./mcbtodo-desktop_0.17.0-1_amd64.deb

# Fedora
sudo dnf install ./mcbtodo-0.12.4-1.x86_64.rpm ./mcbtodo-desktop-0.17.0-1.x86_64.rpm
```

从 0.14.0 起，Arch Linux 的 [AUR 预编译桌面](https://aur.archlinux.org/packages/mcbtodo-desktop-bin)要求 `mcbtodo-bin` 和匹配的完整协议。保留源码核心时请用[源码桌面](https://aur.archlinux.org/packages/mcbtodo-desktop)，它仍接受任一提供完整协议的核心。旧版 0.13.0-1 只要求协议。旧混装如需切到两份预编译包，先停写备份，再按[配套升级](../distro/aur/README.md#配套升级)同一事务确认替换。

只卸载桌面时，Debian 系用 `sudo apt remove mcbtodo-desktop`，Fedora 用 `sudo dnf remove mcbtodo-desktop`，提交前检查将被移除的项目。

从应用菜单启动或用 `mcbtodo-desktop --choose`。首次使用请选择空目录，已有工作区请选原位置。要单独试用，在 Bash 里设置 `bin=/usr/bin` 后前往[影展练习](first-work.md)。

[desktop]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.0
[core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.4
[msi-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-x86_64.msi
[msi-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-aarch64.msi
[macos-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/mcbtodo-desktop-macos-aarch64.tar.gz
[macos-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.0/mcbtodo-cli-macos-aarch64.tar.gz
[debian-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop_0.17.0-1_amd64.deb
[debian-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo_0.12.4-1_amd64.deb
[debian-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop_0.17.0-1_arm64.deb
[debian-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo_0.12.4-1_arm64.deb
[fedora-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-0.17.0-1.x86_64.rpm
[fedora-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-0.12.4-1.x86_64.rpm
[fedora-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-0.17.0-1.aarch64.rpm
[fedora-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-0.12.4-1.aarch64.rpm
[linux-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-linux-x86_64.tar.gz
[linux-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-linux-x86_64.tar.gz
[linux-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-linux-aarch64.tar.gz
[linux-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-linux-aarch64.tar.gz
[windows-x64]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-x86_64.zip
[windows-x64-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-cli-windows-x86_64.zip
[windows-arm]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-aarch64.zip
[windows-arm-core]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-cli-windows-aarch64.zip
