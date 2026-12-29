# Windows 安装

**使用默认选项时，只需一份 Desktop MSI。** MSI 单独发布。若 [Desktop 发行页](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.15.0) 尚未提供对应版本，可先用[桌面与核心 ZIP](../../docs/install.md#按平台下载)。选择对应系统架构的 MSI，核对安装包的 SHA-256，双击安装，保留默认选中的 **Private core**。打开开始菜单里的 **mcbtodo Desktop**，选择本机 NTFS 上的空目录建库或已有工作区。无需单独下载核心、配置环境变量或安装 Rust。

| 系统 | Desktop 安装程序 | 可选的独立核心 |
| --- | --- | --- |
| Windows x64 | `mcbtodo-desktop-windows-x86_64.msi` | `mcbtodo-cli-windows-x86_64.msi` |
| Windows ARM64 | `mcbtodo-desktop-windows-aarch64.msi` | `mcbtodo-cli-windows-aarch64.msi` |

安装范围为整台计算机，需管理员权限。MSI 和程序未附发布者数字签名。请仅使用可信发行来源。可在下载目录运行 `Get-FileHash .\mcbtodo-desktop-windows-x86_64.msi -Algorithm SHA256` 核对文件。SHA-256 用于核对内容完整性，不能代替发布者身份验证。

## 已安装核心或需要独立升级核心

仅在已经有配套核心、并能核对它的位置时取消 **Private core**。准备使用独立安装器时，先在[核心 0.12.2 发行页](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.2)确认同架构的独立 MSI 和校验值已经公开。缺件时可用默认的 **Private core**，也可以改用[桌面与核心两个 ZIP](../../docs/install.md#按平台下载)。

在功能选择页将 **Private core** 设为不可用，保留 **Desktop**。已安装后也可再次打开 MSI，选择 **Change** 修改。若要静默安装，在管理员终端执行 `msiexec.exe /i mcbtodo-desktop-windows-x86_64.msi ADDLOCAL=Desktop /qn /norestart`，ARM64 请替换文件名。

使用独立核心 MSI 时，安装位置为 `%ProgramFiles%\mcbtodo`。使用其他来源的核心时，指定实际包含 `mcbtodo.exe` 的绝对目录。以下 PowerShell 示例只影响本次启动。

```powershell
$env:MCB_RUNTIME_DIR = "$env:ProgramFiles\mcbtodo"
& "$env:MCB_RUNTIME_DIR\mcbtodo.exe" --build-info
& "$env:ProgramFiles\mcbtodo Desktop\mcbtodo-desktop.exe" --build-info | Out-String
& "$env:ProgramFiles\mcbtodo Desktop\mcbtodo-desktop.exe"
```

两个程序的 `workspace_ipc` 和 `workspace_contract` 都必须一致。希望从开始菜单始终使用外部核心，可在 Windows 用户环境变量里设置 `MCB_RUNTIME_DIR`，重新登录生效。显式配置优先于私有核心。恢复默认方式时请移除此变量并确认已安装 **Private core**。安装器不改写用户的环境变量或 PATH。

## 通过 WinGet 选择独立核心

这条路线只安装**独立核心**。同一版核心发行页必须同时提供对应架构的 `.winget.yaml`、清单中引用的独立 MSI 和两份文件的摘要。只有 ZIP 时请按[免安装方式](../../docs/install.md#windows)使用两个 ZIP，或使用默认带 **Private core** 的桌面 MSI。

这是[本地清单安装](https://learn.microsoft.com/windows/package-manager/winget/install#local-install)，尚未提交至 WinGet 社区源。已安装 WinGet 且所在设备允许本地清单时，从[核心发行页](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.2)下载对应架构的 `*.winget.yaml`，按同一页的 `SHA256SUMS-windows-msi` 核对清单后在下载目录执行一条对应命令。WinGet 会从该版本核心的 GitHub Release 下载并校验独立 MSI。

```powershell
# Windows x64
winget install --manifest .\mcbtodo-cli-windows-x86_64.winget.yaml
# Windows ARM64
winget install --manifest .\mcbtodo-cli-windows-aarch64.winget.yaml
```

如果 WinGet 不可用或设备策略不允许本地清单，直接双击同一发行页的独立核心 MSI。无需更改系统设置。安装完毕后按上节启动 Desktop。需要新版本时选择新版清单，社区源不会自动更新这个本地清单。

## 升级、修复和移除

MSI 只更新程序文件。转换旧库前先保留旧程序和完整数据，核对待提交的更改并退出所有相关进程。启动新版桌面，选择旧库或受支持的备份，按[工作区向导](../../docs/gui-daily.md#打开已有工作区)核对新位置和恢复结果后再切换。SQLite 工作区、冷备份及恢复副本都须位于本机 NTFS 卷。

回退前确认新库是否已有写入，包括重新授权或签发票据。如有，请先停写，保全新旧两份完整工作区和回执，逐项核对新增事件和外部效果。不能直接用旧备份覆盖新库。

先关闭所有使用该工作区的窗口，等待私有子进程退出。运行新版同架构 MSI 完成升级。Desktop 的私有核心归 Desktop 管理，位于 `%ProgramFiles%\mcbtodo Desktop`，不要手动覆盖。独立核心和 Desktop 分别安装、升级、卸载。切换到独立核心后只要工作区接口与协议不变，升级核心无需更新 Desktop。

保留原始 MSI，重新运行可选择 **Repair**。卸载时在 Windows 的“已安装的应用”中分别选择 **mcbtodo Desktop** 或 **mcbtodo**。工作区、设置和用户状态保留在安装目录之外。若移除正在使用的外部核心，需重新选择可用核心或恢复私有核心后再打开工作区。

## 构建和验收

[Windows installers 工作流](../../.github/workflows/windows-installer.yml) 使用两个已经发布的 GitHub 标签。在 Windows x64 和 ARM64 原生主机分别检查两份官方 ZIP 的标签提交、来源记录、归档摘要、程序摘要、PE 架构、SDK 与工作区协议。构建使用 WiX Toolset 5.0.2 和同版本的 UI 扩展，生成可离线安装的 MSI。

提前演练时可指定 `desktop_run_id`。此时仅从 Desktop 仓库对应标签提交的 CI 运行获取同架构 Windows 构建，保留全部来源和摘要校验。核心仍使用正式发行包。在 Desktop 正式发布后，核对公开 ZIP 的 SHA-256 和来源记录与演练输入完全一致，再决定是否分发安装包。

工作流在一次性环境中执行真实 MSI 安装、修复、可选组件增删和卸载。升级演练使用相同的已核验程序创建临时低版本 MSI，验证 Windows Installer 的升级流程。两种核心选择都运行对应 Desktop 标签的 SDK 工作区测试。正式 MSI、本地 WinGet 清单、SHA-256 和来源记录只输出到 Actions 产物，临时升级包不会上传。此流程不向 WinGet 提交清单或发布 GitHub Release。
