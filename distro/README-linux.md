# mcbtodo Desktop 0.17.2 · Linux

用周历安排工作，在关系图里核对前置和后续。新建本地工作区即可开始，无需账号、网络或 Agent。运行需要图形会话、Vulkan 驱动和中文字体。

## 找到两个程序

本版配套 mcbtodo 核心 0.12.6。按安装方式选一组命令，在同一终端继续。

**DEB、RPM 或 Arch 包**已安装时，可从应用菜单打开 mcbtodo Desktop。要先检查版本，请运行以下命令。

```sh
bin=/usr/bin
"$bin/mcbtodo" --build-info
"$bin/mcbtodo-desktop" --build-info
```

**免安装**　将同一架构的两个 tar.gz 放进**新目录**。将[核心清单](https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v0.12.6/SHA256SUMS.json)另存为 `mcbtodo.json`，[桌面清单](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.2/SHA256SUMS.json)另存为 `mcbtodo-desktop.json`。在该目录用 Bash 和 `jq` 执行以下命令，校验失败时停止。

```sh
(
  set -eo pipefail
  for name in mcbtodo mcbtodo-desktop; do
    file="$name-linux-$(uname -m).tar.gz"
    jq -er --arg file "$file" '.sha256[$file] + "  " + $file' "$name.json" | sha256sum -c -
  done
  tar -xzf "mcbtodo-linux-$(uname -m).tar.gz"
  tar -xzf "mcbtodo-desktop-linux-$(uname -m).tar.gz"
  ./usr/bin/mcbtodo --build-info
  ./usr/bin/mcbtodo-desktop --build-info
)
```

两份输出里的 `workspace_ipc` 都应为 `13`，`workspace_contract` 都应为 `segments-v2.plan-set-v2.vault-v1.errors-v1`。缺程序或不一致时，先配齐这一对，再打开工作区。解压版在包含 `usr` 的目录运行 `bin="$PWD/usr/bin"`，再继续下面的试用。

## 在新目录试一次

**已有系统安装时优先用配套的 `/usr/bin` 程序。** 程序版本一致仍可能无法自动启动。若有 `/usr/lib/systemd/user/mcbtodo-daemon.service`、其他同名单元，或不确定，请直接用下面的「两个终端共用试用库」。解压程序的路径或试用的 HOME 可能与服务配置不同。

没有该服务单元时，在图形终端运行这段命令。记下打印的目录，在向导中核对新位置，选择「创建本地工作区」。然后跳到「练习」。

```sh
demo=$(mktemp -d "$HOME/mcbtodo-trial.XXXXXXXX") &&
printf '试用目录 %s\n' "$demo" &&
env -u MCB_SESSION -u MCB_VAULT HOME="$demo" XDG_CONFIG_HOME="$demo/.config" \
  XDG_DATA_HOME="$demo/.local/share" XDG_STATE_HOME="$demo/.local/state" \
  XDG_CACHE_HOME="$demo/.cache" MCB_RUNTIME_DIR="$bin" "$bin/mcbtodo-desktop" --setup
```

### 两个终端共用试用库

这条路径只在新建的临时目录中练习，系统可能清理临时目录。两个 Bash 终端都按上文选好同一对程序，已安装时设 `bin=/usr/bin`，解压版在含有 `usr` 的目录设 `bin="$PWD/usr/bin"`。

**第一个终端**创建练习库并运行前台服务。记下打印的目录和 `root`。保留这个窗口，若服务异常退出就停下检查。

```bash
(
  set -eu
  demo=$(mktemp -d /tmp/mcbtodo-trial.XXXXXXXX)
  printf '试用目录 %s\n' "$demo"
  cd "$demo"
  export HOME="$demo" XDG_CONFIG_HOME="$demo/config" XDG_DATA_HOME="$demo/data"
  export XDG_STATE_HOME="$demo/state" XDG_CACHE_HOME="$demo/cache" MCB_RUNTIME_DIR="$bin"
  unset MCB_SESSION MCB_VAULT
  "$bin/mcbtodo" --vault "$demo/film" workspace init 试用
  exec "$bin/mcbtodo" --vault "$demo/film" serve
)
```

**第二个终端**先单独运行这一行，再粘贴刚才打印的绝对目录并按回车。

```bash
read -r demo
```

接着运行下面整段。目录不对、找不到或服务已退出时请停止，不要重新建库。核对 `root` 与第一个窗口相同，标题应含「试用」，再开始练习。

```bash
(
  set -eu
  [[ $demo =~ ^/tmp/mcbtodo-trial[.][[:alnum:]]{8}$ && -O $demo && ! -L $demo ]]
  [[ -d $demo/film/.mcb && -O $demo/film && ! -L $demo/film ]]
  cd "$demo"
  export HOME="$demo" XDG_CONFIG_HOME="$demo/config" XDG_DATA_HOME="$demo/data"
  export XDG_STATE_HOME="$demo/state" XDG_CACHE_HOME="$demo/cache" MCB_RUNTIME_DIR="$bin"
  unset MCB_SESSION MCB_VAULT
  "$bin/mcbtodo" --vault "$demo/film" workspace head
  exec "$bin/mcbtodo-desktop" --vault "$demo/film"
)
```

退出试用窗口后，回到第一个终端，按 Ctrl+C 结束这次前台服务。

### 练习

按 F6 打开周历，按 `a`，填入「核对字幕」，点「创建工作」。把它从「待安排」拖到空白时段，松手保存。点标题核对排期，点「标为完成」。误点时在同一窗口按 Ctrl+Z，核对要撤销的动作。退出前记下实际工作区位置。试用目录会保留。

## 打开原库或处理意外

已安装的程序用 `mcbtodo-desktop --choose` 选择目录。解压版在包含 `usr` 的目录运行 `MCB_RUNTIME_DIR="$PWD/usr/bin" ./usr/bin/mcbtodo-desktop --choose`。原工作区不见时先核对目录、账号和挂载，不要用空库替代。

- 遇到「后台服务配置与当前安装不一致」时，保留试用目录，退出向导。不要反复创建、停用原服务或改写单元。检查 `"$bin/mcbtodo" doctor` 的 `systemd_unit`，核对程序来源与启动路径。要诊断指定库，在相同环境下用 `"$bin/mcbtodo" --vault 工作区目录 doctor`。只想练习时可另用上面的两个终端。
- 显示「已保存，视图待更新」时等待刷新。断线可按 F5。显示「正在核对」时保留原请求编号，用原身份回到原范围查回执。计划结果未明时重新打开原计划核对，避免重复提交。
- 核心 0.11.0 和 0.12.0 至 [0.12.4](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.4) 的 SQLite 库无需转换。先核对未决写入，备份工作区和设备上的会话记录，退出客户端，停止旧服务和同步，一起升级桌面与核心再打开原库。
- 只有向导提示旧格式时才考虑转换。保留原库和原程序，检查备份与新目录，再选「备份并转换」。冷备份未加密。核对根标识、世代、管理员、历史和授权后再切换。只要新库已有后续写入，就应先停写并保全两份库和回执，逐项核对。不要用旧副本覆盖新库。

## 手册与许可

联网后可查[本版操作手册](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/v0.17.2/docs/gui-daily.md)、[配套核心](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/v0.12.6)和[升级与回退](https://github.com/MCB-SMART-BOY/mcbtodo/blob/v0.12.6/docs/release-0.12.6.md#升级和回退)。

系统的 `/usr/share/licenses/mcbtodo-desktop/` 或解压目录下的 `usr/share/licenses/mcbtodo-desktop/` 包含 Apache-2.0 许可证 `LICENSE` 和第三方声明 `third-party-notices.md`。声明中引用的 Cargo 清单、锁文件和源码目录可从[同版源代码](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/tree/v0.17.2)查阅。本说明旁的 `requires.json` 记录本版要求的工作区协议。
