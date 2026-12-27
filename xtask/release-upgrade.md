# 从最后一对 IPC 9 正式包升级

两仓的新版归档、系统包和 Windows 补充附件全部公开后，手动运行 [Released package upgrades](../.github/workflows/release-upgrade.yml)。输入不带 `v` 的核心和 Desktop 版本。该工作流读取两个标签对应的提交，使用两种架构的 Linux、Windows、macOS 原生运行器。它不会创建标签或发布附件。

基线为 [核心 0.10.1](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.10.1) 和 [Desktop 0.11.4](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.11.4)。[旧包摘要](src/release_upgrade/previous.json) 固定各自仓库发布的 24 份安装包及归档，两个仓库的同名 MSI 来源记录不能混用。新旧两组都要从对应发行地址取得官方文件、来源记录和各自的同名摘要。下载失败、校验不符或契约不匹配即中止。更换基线需要重新确认历史格式、提交和所有文件摘要。

## 单独重放

在有图形会话的一次性原生环境中使用最新 Rust stable。从可信发行标签取得两个完整提交散列并分别设为 `CORE_COMMIT` 和 `DESKTOP_COMMIT`。在本仓库根目录运行以下命令。

```sh
cargo xtask release-upgrade archive \
  --core-version 0.11.0 --core-commit "$CORE_COMMIT" \
  --desktop-version 0.12.0 --desktop-commit "$DESKTOP_COMMIT"
```

每条路径都先从旧核心创建隔离工作区、选择该根并写入一项工作。替换两份程序后，验证旧库转换副本、回执、升级后的新增工作、重开和卸载。旧库、选中根及设备偏好应保持不变。Windows 上转换目的路径超过 260 个 UTF-16 单元。

- `archive` 在临时目录安装和替换两个公开归档。Linux 核对服务单元并实际启动核心，检查套接字与进程映像。macOS 核对签名、报告 Gatekeeper 结果，打开和重开安装的 .app，确认使用旁边的私有核心。Gatekeeper 输出单独记录，不据此宣称已公证。Windows 校验 ZIP 中的 PE、构建信息及发布者签名状态。
- Linux 把命令里的 `archive` 改成 `packages`，分别在私有 dpkg 和 RPM 根中核对两个方向的混搭拒绝、共同升级及卸载。普通用户需能创建用户命名空间。依赖检查保持开启，外部库与字体由夹具提供。Ubuntu 与 Fedora 真实依赖解析和 Linux 图形界面另见核心仓的套件作业。
- Windows 的 `msi` 仅允许一次性的原生 GitHub 托管运行器。它实际安装、升级、修复、切换私有核心、卸载两套产品，核对程序注册、安装字节和签名状态，验证公开 WinGet 清单描述同一 CLI MSI。有 winget.exe 时再调用其验证器。该流程不会向 WinGet 提交清单。

## Arch Linux

先按 [Arch 说明](../distro/aur/README.md) 在单独构建环境从对应版本的已核验配方准备本机包。作为普通用户，分别对源码包和 `-bin` 包各调用一次，四个参数均为本地成品包路径。

```sh
cargo xtask aur-pair-upgrade "$OLD_CORE" "$OLD_DESKTOP" "$CORE" "$DESKTOP"
```

在临时 pacman 根先安装真实旧版组合。分别验证只升级其中一个时出现协议依赖冲突，拒绝后核对原包文件和数据。接着在同一次事务升级两个包，启动服务、验证迁移与回执并分别卸载。原有 `aur-upgrade` 继续检查同协议的独立补丁升级。
