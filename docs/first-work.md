# 排一场试放，找出它在等谁

片尾多了一句台词。「核对字幕」还有疏漏，「全片试放」就得等。先把这条关系交给工作区，再试一次完工和撤回。练完能在同一张图里看到试放从**等待前置**变成**可开始**，最后重新等待。

这次用 Desktop 0.17.0 和核心 0.12.4 在**本地 SQLite 工作区**练习。本页保留 0.14.0 的关系图练习截图。新版示例见[工作台实拍](gui-daily.md#工作台实拍)。已发的 Desktop 0.13.0 同样支持这套命令和快捷键，界面布局有所不同。无需源码、账号、Agent 或在线服务。只在新目录练习。已完成核心影展练习、仍保留演练目录的读者可以直接[接续 CLI](#接续-cli)。手机请用[Android 两项工作练习](../android/README.md#用两项工作试一次)。

## 找到程序

[先按系统选包](install.md)。图形工作台能查看和追踪依赖。单独新建两个同名工作、在画布上拖动或给它们排先后时间，都不会建立前置关系。这里用配套终端程序的 `add --after` 建关系，再回到窗口安排和核对。

**Linux**　请在图形会话中打开两个 Bash 终端，选择下面一种方式。两个终端都设好 `bin` 并执行随后的版本检查。

- 已有配套的系统安装时优先运行 `bin=/usr/bin`。
- 解压版在同时含有两套 `usr/bin` 文件的解压目录里运行 `bin="$PWD/usr/bin"`。刚下载可先照[免安装步骤](install.md#linux-免安装)校验并解压。

```bash
core="$bin/mcbtodo"
desktop="$bin/mcbtodo-desktop"
"$core" --build-info
"$desktop" --build-info
```

若 Linux 已有后台服务单元，两个程序版本相同也可能因路径不同而无法自动启动。下文在第一个终端运行练习库的服务，第二个终端接入。[了解原因](install.md#linux-试用与系统服务)

**macOS（仅复验旧版）**　下面涉及 macOS 的步骤限已发布的 Desktop 0.13.0 和核心 0.12.0。在放有 `mcbtodo` 和 `mcbtodo-desktop.app` 的文件夹中打开终端，运行以下命令。系统若拦截程序，请按[安装说明](install.md#macos)核对来源和系统策略。

```bash
core="$PWD/mcbtodo"
desktop="$PWD/mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop"
"$core" --build-info
"$desktop" --build-info
```

**Windows**　直接跳到 [PowerShell 步骤](#windows-在新目录建库)。

检查程序各自的 `version`。两份输出中的协议和契约必须[逐项匹配](install.md#先核对配套)，否则先换回配套程序。

## Linux 和 macOS 在新目录建库

选好上面的 `core` 和 `desktop` 后，**只在第一个终端**把这段命令一次贴入 Bash。它会在 /tmp 下打印一个临时目录。这里选短路径，便于本地服务建立连接。临时目录可能随系统清理而消失，请勿在此存放真实资料。括号里的设置只对本次练习生效。记录打印的绝对路径、`root`、`epoch` 和两项工作的编号。看 `why` 结果里试放标题下的编号和 `blocked by` 后的字幕编号，`Saved` 后面是提交编号。

```bash
(
  set -eu
  demo=$(mktemp -d /tmp/mcbtodo-film.XXXXXXXX)
  printf '影展目录 %s\n' "$demo"
  cd "$demo"
  export HOME="$demo" XDG_CONFIG_HOME="$demo/config" XDG_STATE_HOME="$demo/state"
  export XDG_DATA_HOME="$demo/data" XDG_CACHE_HOME="$demo/cache"
  export MCB_RUNTIME_DIR="$(dirname "$core")"
  unset MCB_SESSION MCB_VAULT
  "$core" --vault "$demo/film" workspace init 影展
  "$core" --vault "$demo/film" add 核对字幕
  "$core" --vault "$demo/film" add 全片试放 --after 核对字幕
  "$core" --vault "$demo/film" why 全片试放
  if [ "$(uname -s)" = Linux ]; then
    exec "$core" --vault "$demo/film" serve
  fi
  exec "$desktop" --vault "$demo/film"
)
```

输出会显示试放还在等字幕。**macOS** 将直接打开桌面，跳到[窗口练习](#从等待到解锁)。**Linux** 第一个终端要保持运行，先别按 Ctrl+C。如果命令提前退出，请[核对原目录](#没有看到两项工作)，不要重复创建。

### Linux 在第二个终端打开桌面

确认第二个终端已按[找到程序](#找到程序)设好 `core` 和 `desktop`。单独执行这一行，粘贴第一个终端打印的「影展目录」绝对路径，再按回车。

```bash
read -r demo
```

接着运行下面整段。路径格式不对或目录已经消失时会停止。核对两个终端中的根、世代和工作编号相同。刚建好两项工作时序号是 2，标题含「影展」。从原库恢复时序号可能更大。读到 `workspace head` 只能确认库身份，前台服务仍在运行要看第一个终端。

```bash
(
  set -eu
  [[ $demo =~ ^/tmp/mcbtodo-film[.][[:alnum:]]{8}$ && -O $demo && ! -L $demo ]]
  [[ -d $demo/film/.mcb && -O $demo/film && ! -L $demo/film ]]
  cd "$demo"
  export HOME="$demo" XDG_CONFIG_HOME="$demo/config" XDG_STATE_HOME="$demo/state"
  export XDG_DATA_HOME="$demo/data" XDG_CACHE_HOME="$demo/cache"
  export MCB_RUNTIME_DIR="$(dirname "$core")"
  unset MCB_SESSION MCB_VAULT
  "$core" --vault "$demo/film" workspace head
  "$core" --vault "$demo/film" show 核对字幕 --ids
  "$core" --vault "$demo/film" show 全片试放 --ids
  exec "$desktop" --vault "$demo/film"
)
```

现在转到[窗口练习](#从等待到解锁)。练习结束，先退出桌面，再回到第一个终端按 Ctrl+C 结束这次前台服务。

## Windows 在新目录建库

请在普通 PowerShell 窗口中开始。以下练习同时用到终端与桌面。使用 [MSIX](../distro/windows/README.md) 时，分别安装 CLI 和 Desktop，启用两个应用执行别名。平时只用图形界面无须安装 CLI。使用默认带 **Private core** 的 MSI 时改用 `$bin = "$env:ProgramFiles\mcbtodo Desktop"`。使用 ZIP 时，先进入放有两个程序的文件夹，改用 `$bin = $PWD.Path`。将练习目录放在本机 NTFS 卷上，避开应用安装目录、`AppData` 和同步目录。这次练习使用新的工作区，程序仍会使用当前 Windows 账号的桌面设置。

```powershell
$bin = Join-Path $env:LOCALAPPDATA "Microsoft\WindowsApps"
$core = Join-Path $bin 'mcbtodo.exe'
$desktop = Join-Path $bin 'mcbtodo-desktop.exe'
& $core --build-info
& $desktop --build-info | Out-String
```

核对[版本和契约](install.md#先核对配套)后，在这个窗口继续。若设置过 MCB_SESSION，请换到没有成员票据的终端。

```powershell
if ($env:MCB_SESSION) { throw '请使用本机工作区所有者环境' }
$demo = Join-Path $env:USERPROFILE ("mcbtodo-film-" + [guid]::NewGuid())
New-Item -ItemType Directory -Path $demo -ErrorAction Stop
& $core --vault $demo workspace init 影展
if ($LASTEXITCODE) { throw '建库失败' }
& $core --vault $demo add 核对字幕
if ($LASTEXITCODE) { throw '请先核对字幕工作' }
& $core --vault $demo add 全片试放 --after 核对字幕
if ($LASTEXITCODE) { throw '请先核对试放工作' }
& $core --vault $demo why 全片试放
if ($LASTEXITCODE) { throw '未能读取试放状态' }
& $desktop --vault $demo
```

## 从等待到解锁

终端里应出现 `全片试放  [blocked]`，`blocked by` 后面的编号对应「核对字幕」。编号每次新建都会变。窗口标题或左栏范围应为「影展」。

1. 按 **F8** 进入「工作项」。找到「核对字幕」和「全片试放」。试放旁显示「等前置」。点**字幕的标题**查看详情。左侧圆圈用于完成工作，这里先别点。
2. 按 **t**，在「安排时间」里核对日期、时区和时段。可试当天 09:00–10:00，按回车保存。**F6** 能在周历中看到它。回到 **F8**，确认试放仍在等前置。排期表示预留时间，完成才会解除这一项阻塞。
3. 再选「核对字幕」，按 **F9**，在「工作依赖」全图看箭头从字幕指向试放。按 **Enter** 查看局部卡片。字幕卡是「可开始」，试放卡是「等待前置」。
4. 假设你已核对字幕。确认所选标题是「核对字幕」，点详情里的「标为完成」或按 **x**。回执应显示解锁了「全片试放」。试放卡变成「可开始」，它仍未完成。
5. 发现漏译，立刻在同一窗口、同一范围按 **Ctrl+Z**，或点回执的「撤销」。只做一次。试放重新「等待前置」，刚才给字幕留的时间还在。即使卡片位置变化，也请按标题和箭头核对。

第一张选中「核对字幕」。它已经排在 09:00–10:00，箭头向上指到「等待前置」的试放。

![两项工作的关系图，字幕排在九点，试放等待字幕](images/film-festival/blocked.png)

第二张选中「全片试放」。卡片换了位置，箭头仍从「核对字幕」指向「全片试放」。沿箭头看工作名称和状态，单凭上下位置判断会把依赖方向看反。

![字幕完成，试放可开始，底部回执提供撤销](images/film-festival/ready.png)

两张图取自本机 Hyprland 中的同一个全屏窗口，工作区名为「影展」。为便于阅读，截图前在画布上按住 `Ctrl` 滚动放大。两张图使用同一对工作，日期、时区和编号以自己的窗口为准。[较大项目的周历、收件和设置](gui-daily.md#工作台实拍)使用另一组示例。

## 接续 CLI

如果已经做完核心的影展练习，请保留演练目录，不要重复创建。Linux 上让第一个终端的 `film serve` 继续运行。在第二个有图形会话的终端中沿用[核心教程的两个函数和同一目录](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/first-project.md#换到终端或桌面)，确保两个程序都能从 PATH 找到。保留图形会话的 `XDG_RUNTIME_DIR`。

```bash
film workspace head
film show 核对字幕 --ids
film show 全片试放 --ids
film_env mcbtodo-desktop
```

完成核心教程的撤回、还没有做其他修改时，序号为 4。**F8** 里核对相同两项工作，点标题或按 F4 看详情，用编号末四位比对，再从[安排时间](#从等待到解锁)继续。若在终端工作台另做过完成和撤回，序号会增加。退出图形窗口后回到服务所在终端按 Ctrl+C。macOS 和 Windows 使用私有核心，请先关闭原工作区的其他客户端再打开桌面。

## 没有看到两项工作

遇到首次启动向导、提示创建新库或看不到原工作时，先退出。新建空库不会找回原记录。请按自己刚才走的路线检查。

- **接续 CLI**　回到[核心演练目录](#接续-cli)和原来的 `film_env`。没有显式传入 `--vault` 时，刚建的演练库位于 `$demo/.mcbtodo/vault`。在第二个终端用上面的 `film workspace head` 和两次 `film show` 对比根标识、世代和工作编号。核准后才用 `film_env mcbtodo-desktop` 重开。
- **本篇从头建库**　Linux 和 macOS 用打印出的「影展目录」下的 `film`。在原终端重新设好 `core` 和 `desktop`。在下一段运行第一行，粘贴打印出的目录并按回车，再执行余下各行。若目录已清理，请停止并用新目录重新练习。Windows 用本篇建库的 `$demo` 本身，在原窗口运行 `& $core --vault $demo workspace head`，核对通过后用 `& $desktop --vault $demo` 重开。

```bash
read -r demo
```

```bash
(
  set -eu
  [[ $demo =~ ^/tmp/mcbtodo-film[.][[:alnum:]]{8}$ && -O $demo && ! -L $demo ]]
  [[ -d $demo/film/.mcb && -O $demo/film && ! -L $demo/film ]]
  cd "$demo"
  export HOME="$demo" XDG_CONFIG_HOME="$demo/config" XDG_STATE_HOME="$demo/state"
  export XDG_DATA_HOME="$demo/data" XDG_CACHE_HOME="$demo/cache"
  export MCB_RUNTIME_DIR="$(dirname "$core")"
  unset MCB_SESSION MCB_VAULT
  "$core" --vault "$demo/film" workspace head
  "$core" --vault "$demo/film" doctor
  "$core" --vault "$demo/film" show 核对字幕 --ids
  "$core" --vault "$demo/film" show 全片试放 --ids
  "$core" --vault "$demo/film" why 全片试放
)
```

核对根编号、世代和工作编号。有工作缺失时先停下查原因。若 `doctor` 提到 `systemd_unit`，请读[服务与安装路径](recovery.md#后台服务配置与当前安装不一致)，不要删除或改写原服务。目录已消失、身份不一致或仍有疑问时不要继续。

- **Linux**　如果原练习服务仍在运行，直接[在第二个终端接入](#linux-在第二个终端打开桌面)。确认练习服务已经退出且没有其他进程在使用这个练习库后，在第一个终端重跑上面括号内整段，只把最后一条 `why` 命令换成 `exec "$core" --vault "$demo/film" serve`，再从第二个终端接入。不要重新执行建库或添加命令。若第二个终端提示服务不可用，请先确认第一个终端仍在运行，等启动完成后只重试接入。旧的套接字文件可能在服务退出后留下，不要手动删除。
- **macOS**　确认无误后，在同一个终端重跑上面括号内整段，把最后一条 `why` 命令换成 `exec "$desktop" --vault "$demo/film"`。

### 窗口里的结果不对

- **试放已经可开始**　按 F9 查看是否存在箭头，是否已完成字幕。只有两个独立工作时，检查建库命令中的 `--after`。可另用新的临时目录从头练习，保留旧目录供比对。
- **撤销不可用**　先退出文字输入框。窗口重启、范围切换或其他人的后续修改都可能改变可撤销的内容。先查[操作历史](gui-daily.md#看过的位置和做过的修改)，再决定是否重开字幕。不要重复点完成。
- **保存后断线**　保留请求编号，回到原身份和范围[查回执](recovery.md)。撤回会留下新的历史记录，也不会在磁盘上改回字幕文件。

下一步可以[给字幕分两次留时间](gui-daily.md#同一工作分几次做)，或[把检查交给 Agent](agents.md)，再由你核对结果。
