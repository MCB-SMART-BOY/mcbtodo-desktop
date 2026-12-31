# Windows 安装

**只用图形界面，下载[桌面通用包][db]即可。** 它自带核心 0.12.4，Windows 会自动选择 x64 或 ARM64。只想在终端用 `mcbtodo`，单独装 CLI 即可。两者可分别升级和移除。

| 用途 | 自动选择架构 | x64 | ARM64 |
| --- | --- | --- | --- |
| Desktop 0.17.0 | [桌面包][db] | [桌面 x64][dx] | [桌面 ARM64][da] |
| CLI 0.12.4 | [命令行包][cb] | [命令行 x64][cx] | [命令行 ARM64][ca] |

每个程序选一个文件即可。同一程序的 `.msixbundle` 和 `.msix` 共用应用标识。安装包面向 Windows 10 2004 及以上的桌面系统。系统中显示的包版本采用 `1.主版本.次版本.修订号`，对应桌面 `1.0.17.0`、核心 `1.0.12.4`。程序本身的版本没有变化。

## 先核对签名

这两套包使用**本次构建专用的自签名证书**，仅用于代码签名，没有公共受信任机构的背书。直接双击时 Windows 可能报发布者不受信任。来源有疑问或摘要不符时，请停止安装。设备受管或不愿更改证书信任时，请咨询管理员，或在策略允许时选择[同架构的 MSI](../../docs/install.md#按平台下载)。MSIX 的签名覆盖内部程序，原始 EXE 和之前的 MSI 仍未单独签名。

本次[公钥证书](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-windows-msix.cer)到期日为 2028-12-31（UTC）。它的 SHA-256 见下方。

```text
b41e381d372cf4a9f68fa827952c582a234afaaac35dee2bfa5d2fd8b84a76b2
```

1. 从[桌面][d]或[核心][c]发行页选择对应的包、`mcbtodo-windows-msix.cer` 和该页的 `SHA256SUMS.json`。两页提供同一份公钥证书。不要导入他人提供的私钥文件。
2. 运行下方命令，将包和证书的 SHA-256 与发行说明末尾的同名条目逐一比对。另从[本次 Windows 构建记录](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/actions/runs/52890863493)的 `package` 日志核对证书摘要，并确认来源可信。单独一个相同的发布者名称不足以证明身份。
3. 按照 [Microsoft 关于软件包签名证书的说明](https://learn.microsoft.com/windows/msix/package/create-certificate-package-signing)，如决定信任本次证书，双击 `.cer`，点「安装证书」→「本地计算机」→「将所有的证书都放入下列存储」→「受信任人」（`Trusted People`）。这一步需要管理员权限，影响这台设备。**请勿放进「受信任的根证书颁发机构」**。

```powershell
Get-FileHash .\mcbtodo-desktop-windows.msixbundle -Algorithm SHA256
Get-FileHash .\mcbtodo-windows-msix.cer -Algorithm SHA256
```

要取消信任，先关闭程序并移除用此证书安装的包。用 `certlm.msc` 打开本地计算机证书管理器，在「受信任人 → 证书」中找到这次导入的**确切证书**，核对序列号和指纹后只移除这一张。卸载程序不会自动移除手动信任的证书。

## 安装与更新

完成核验并信任证书后，用 Windows 的「应用安装程序」打开所选包，确认名称和发布者后点「安装」。桌面包从开始菜单打开，CLI 在新开的终端里运行 `mcbtodo --version`。如果系统没有「应用安装程序」，可在下载目录用普通 PowerShell 运行 `Add-AppxPackage -Path .\mcbtodo-desktop-windows.msixbundle`。受组织策略限制时请联系管理员。

此包没有配置自动更新源。新版若使用其他证书，请重新核对签名及来源。可在 Windows「已安装的应用」中分别移除桌面和 CLI。更新或移除前请先备份包外工作区。

## 可选设置

- **安装位置**　Windows 为当前用户管理包文件夹。可用 `Get-AppxVolume -Online` 查看系统已登记的应用卷。要指定卷，按 [Add-AppxPackage](https://learn.microsoft.com/powershell/module/appx/add-appxpackage) 的 `-Volume` 方式安装，见下例。没有可用的其他应用卷时使用默认位置。
- **桌面快捷方式**　在「运行」中输入 `shell:AppsFolder`，找到 mcbtodo Desktop 后选择「创建快捷方式」。也可自行固定到开始菜单或任务栏。
- **命令入口**　在系统设置里搜索「应用执行别名」。图形程序提供 `mcbtodo-desktop.exe`，只有独立 CLI 包提供 `mcbtodo.exe`。两个开关互不影响。包不会手动改写 PATH，遇到旧命令优先时可用 `Get-Command mcbtodo -All` 查实际位置。
- **工作区**　首次启动时选本机 NTFS 上包目录和应用数据目录以外的位置。跨版本打开旧库或移除旧程序前，请备份并关闭相关进程。保留旧库和备份到新版本验证完成。MSIX 的移除或重置可能清除该包的本地状态。
- **从 MSI 切换**　MSI 和 MSIX 是不同的安装方式，系统不会将二者自动合并。关闭旧版，记下原工作区位置并备份。先核对 MSIX 及其证书，再分别处理旧版的开始菜单入口、`MCB_RUNTIME_DIR` 和独立核心。已有变量优先于内置核心。不要并行打开同一库。

```powershell
# 仅当列表中已有 F: 对应的应用卷时使用这个示例。
Get-AppxVolume -Online
$volume = Get-AppxVolume -Path F:\ -ErrorAction Stop
Add-AppxPackage -Path .\mcbtodo-desktop-windows.msixbundle -Volume $volume
```

[d]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.0
[db]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows.msixbundle
[dx]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-x86_64.msix
[da]: https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-desktop-windows-aarch64.msix
[c]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.4
[cb]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-cli-windows.msixbundle
[cx]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-cli-windows-x86_64.msix
[ca]: https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/mcbtodo-cli-windows-aarch64.msix

## 兼容原有 MSI 安装

使用旧 MSI 的设备可以继续修复或更改已安装的程序。保留默认选中的 **Private core** 即可使用内置核心。以下选项仅适用于 MSI。

| 系统 | Desktop 安装程序 | 可选的独立核心 |
| --- | --- | --- |
| Windows x64 | `mcbtodo-desktop-windows-x86_64.msi` | `mcbtodo-cli-windows-x86_64.msi` |
| Windows ARM64 | `mcbtodo-desktop-windows-aarch64.msi` | `mcbtodo-cli-windows-aarch64.msi` |

安装范围为整台计算机，需管理员权限。MSI 和程序未附发布者数字签名。请仅使用可信发行来源。可在下载目录运行 `Get-FileHash .\mcbtodo-desktop-windows-x86_64.msi -Algorithm SHA256` 核对文件。SHA-256 用于核对内容完整性，不能代替发布者身份验证。

### 已安装核心或需要独立升级核心

仅在已经有配套核心、并能核对它的位置时取消 **Private core**。准备使用独立安装器时，先在[核心 0.12.4 发行页](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.4)确认同架构的独立 MSI 和校验值已经公开。缺件时可用默认的 **Private core**。

在功能选择页将 **Private core** 设为不可用，保留 **Desktop**。已安装后也可再次打开 MSI，选择 **Change** 修改。若要静默安装，在管理员终端执行 `msiexec.exe /i mcbtodo-desktop-windows-x86_64.msi ADDLOCAL=Desktop /qn /norestart`，ARM64 请替换文件名。

使用独立核心 MSI 时，安装位置为 `%ProgramFiles%\mcbtodo`。使用其他来源的核心时，指定实际包含 `mcbtodo.exe` 的绝对目录。以下 PowerShell 示例只影响本次启动。

```powershell
$env:MCB_RUNTIME_DIR = "$env:ProgramFiles\mcbtodo"
& "$env:MCB_RUNTIME_DIR\mcbtodo.exe" --build-info
& "$env:ProgramFiles\mcbtodo Desktop\mcbtodo-desktop.exe" --build-info | Out-String
& "$env:ProgramFiles\mcbtodo Desktop\mcbtodo-desktop.exe"
```

两个程序的 `workspace_ipc` 和 `workspace_contract` 都必须一致。希望从开始菜单始终使用外部核心，可在 Windows 用户环境变量里设置 `MCB_RUNTIME_DIR`，重新登录生效。显式配置优先于私有核心。恢复默认方式时请移除此变量并确认已安装 **Private core**。安装器不改写用户的环境变量或 PATH。

### 通过 WinGet 选择独立核心

这条路线只安装**独立核心**，适用于提供 MSI 的核心版本。WinGet 从发行页下载对应架构的 MSI 并核对摘要。

这是[本地清单安装](https://learn.microsoft.com/windows/package-manager/winget/install#local-install)，尚未提交至 WinGet 社区源。已安装 WinGet 且所在设备允许本地清单时，下载[核心清单](https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.4/SHA256SUMS.json)。在新的空目录中打开 PowerShell，将下面的 `$arch` 设为 `x86_64` 或 `aarch64`，从清单取出同名 YAML，保留原始换行。

```powershell
$arch = 'x86_64'
$name = "mcbtodo-cli-windows-$arch.winget.yaml"
$index = Get-Content .\SHA256SUMS.json -Raw -Encoding UTF8 | ConvertFrom-Json
$record = $index.records.$name
if (!$record.data -or (Test-Path $name)) { throw "缺少记录或文件已存在" }
$path = Join-Path (Get-Location).Path $name
[IO.File]::WriteAllText($path, $record.data, [Text.UTF8Encoding]::new($false))
if ((Get-FileHash $path -Algorithm SHA256).Hash -ne $record.sha256) { throw "清单校验失败" }
```

通过校验后，按架构选择一条命令。

```powershell
# Windows x64
winget install --manifest .\mcbtodo-cli-windows-x86_64.winget.yaml
# Windows ARM64
winget install --manifest .\mcbtodo-cli-windows-aarch64.winget.yaml
```

如果 WinGet 不可用或设备策略不允许本地清单，直接双击同一发行页的独立核心 MSI。无需更改系统设置。安装完毕后按上节启动 Desktop。需要新版本时选择新版清单，社区源不会自动更新这个本地清单。

### 升级、修复和移除

MSI 只更新程序文件。转换旧库前先保留旧程序和完整数据，核对待提交的更改并退出所有相关进程。启动新版桌面，选择旧库或受支持的备份，按[工作区向导](../../docs/gui-daily.md#打开已有工作区)核对新位置和恢复结果后再切换。SQLite 工作区、冷备份及恢复副本都须位于本机 NTFS 卷。

回退前确认新库是否已有写入，包括重新授权或签发票据。如有，请先停写，保全新旧两份完整工作区和回执，逐项核对新增事件和外部效果。不能直接用旧备份覆盖新库。

先关闭所有使用该工作区的窗口，等待私有子进程退出。运行新版同架构 MSI 完成升级。Desktop 的私有核心归 Desktop 管理，位于 `%ProgramFiles%\mcbtodo Desktop`，不要手动覆盖。独立核心和 Desktop 分别安装、升级、卸载。切换到独立核心后只要工作区接口与协议不变，升级核心无需更新 Desktop。

保留原始 MSI，重新运行可选择 **Repair**。卸载时在 Windows 的“已安装的应用”中分别选择 **mcbtodo Desktop** 或 **mcbtodo**。工作区、设置和用户状态保留在安装目录之外。若移除正在使用的外部核心，需重新选择可用核心或恢复私有核心后再打开工作区。

## 构建和验收

[MSIX 工作流](../../.github/workflows/windows-installer.yml) 在原生 x64 和 ARM64 主机分别执行 `cargo xtask msix-prepare`，逐件检查 Desktop、核心的版本、来源、PE 架构、程序与归档摘要、SDK 和工作区契约。Windows SDK 的 MakeAppx 从核准文件构建两种单架构包及各自的通用包。SignTool 用同一份临时证书签署六个包，构建机在签名后删除密钥。仅导出公钥证书。

两台一次性主机分别部署通用包和本机架构包，检查实际架构、安装字节与协议。桌面包的私有核心在包身份下运行，独立 CLI 从执行别名启动。验收在包外创建工作区并写入一项工作。分别先移除 CLI 和先移除桌面，用保留的程序核对工作编号、标题以及工作区标识、世代和摘要。主机最后移除测试证书。工作流只上传 Actions 产物。[公开安装验收](../../docs/xtask.md#公开安装包验收)会再从两个发行页下载，按打包时核准的来源检查签名和内容。两页的 `SHA256SUMS.json` 都在 `records["provenance-windows-msix.json"].data` 中保存相同的签名构建记录。

[旧版 MSI 构建流程](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.17.0/.github/workflows/windows-installer.yml) 保留在原标签中。如需复核历史版本，请使用对应版本的文件和清单。
