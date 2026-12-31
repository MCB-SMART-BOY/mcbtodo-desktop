# 验收 Android GPUI 工作台

[主机回归](#回归检查) · [核验写入结果](#结果与恢复) · [隔离设备](#隔离设备) · [文件与通知](#验证普通文件和通知回归)

只想安装应用、更新或找回工作时，请用[手机操作指南](README.md)。以下步骤用于验证代码和安装包。测试数据全部使用虚构内容，设备步骤只在可销毁的隔离模拟器上执行。请记录两个源码提交、应用版本与 SHA-256、Android 版本、架构以及每一步的实际结果。

## 设备验收范围

本版先检查 0.17.1 到 0.17.2 的覆盖更新、同版恢复和软键盘输入。只有按下方步骤核过相同摘要的正式签名 APK，才能使用其验收结果。

在 720 × 1348 的窄屏上，新建后先显示工作详情。等软键盘收起，点右下角的收起按钮，再点「工作项」。列表行出现后，点右上角的加号新建下一项。只在无障碍树中读到「工作项」还不能确定按钮已露出，详情可能遮住了它。

以下是历史记录，均在虚拟设备上完成。[0.15.0 的正式 APK](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.15.0) 已验 Android 17 ARM64 覆盖升级、中文输入与恢复。[API 35 x86_64 设备](https://github.com/MCB-SMART-BOY/mcbtodo/actions/runs/52471384473/job/162327767665)首轮在安装前遇到系统启动器无响应，第二轮通过同版恢复与输入检查。

[0.14.0 的正式 APK](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.14.0) 已验 ARM64 覆盖升级、备份恢复和 [API 35 x86_64 设备](https://github.com/MCB-SMART-BOY/mcbtodo/actions/runs/52421533177)上的录入、恢复与重开。下表两组使用[同一份 0.13.0 正式 APK](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.13.0)。

| 环境 | 实际核对的结果 |
| --- | --- |
| Android 17 ARM64 Cuttlefish | 从正式版 0.12.0 原地更新到 0.13.0，工作区标识和世代不变。两次冷启动保留原有两项工作。另验拟定截止、草稿和确认采纳、中文输入、备份回读、损坏文件拒绝导入，以及空白安装中的同版恢复。 |
| Android API 35 x86_64 托管模拟器 | [设备工作流](https://github.com/MCB-SMART-BOY/mcbtodo/actions/runs/52203708006)创建两项工作并冷启动两次，备份后在空白安装中恢复至新世代，中文组字和表情在冷启动后仍保留。该组从 0.13.0 开始。 |

## 回归检查

在 Linux 上按[开发构建](BUILD.md#开发构建)准备同级 `mcbtodo` 和 `mcbtodo-desktop`。下列命令从 `mcbtodo-desktop/android/` 运行。主机测试使用临时目录，无需接入手机或个人工作区。

```bash
env -u MCB_SESSION cargo test --locked --manifest-path ../../mcbtodo/apps/android-owner/Cargo.toml --lib
cargo xtask verify
cargo clippy --locked --all-targets --workspace -- -D warnings
cargo clippy --locked --manifest-path history-tests/Cargo.toml --all-targets --workspace -- -D warnings
```

- 第一条命令检查进程内工作区所有者。再由 `verify` 对 Android 工具和工作区回归测试执行锁定测试和格式检查。覆盖输入法组合、选区、焦点替换、通知、旋转、已有文件保护、输出流关闭失败、回读损坏、清单异常及最小 DEX 的独立解码。
- [工作区回归测试](history-tests/tests/history.rs)通过真实宿主交接接口创建两项合成工作。它核对回读摘要、条数和面板结果，确认导入中断后仍须核对、取消后旧令牌失效、确认后生成新世代，源工作区和所选文件保持不变。首次导入的历史核对记录应为零，再次备份时包含刚确认的一条记录。
- 最后两条命令分别检查 Android 工作区和独立的 history-tests。若看到一项无障碍测试被跳过，请按下一节单独运行。

### 无障碍

把 `JAVA_HOME` 指向 Linux 主机的 JDK 21，在同一目录运行。

```bash
cargo xtask test-accessibility
```

该测试用 JNI Invocation API 加载主机 VM，检查 AccessKit 点击、焦点、文本、滚动和过期节点。主机的测试依赖不装入 APK，应用无需自有 Java 源码或 Gradle。

## 结果与恢复

核对文件、工作和回执的实际变化。测试用例应分别记录主结果和可能同时出现的清理告警。

| 场景 | 独立核对 |
| --- | --- |
| 缺失工作区但仍有选择或写入记录 | 在临时目录模拟，打开、导入或确认应停止，原记录完好，不新建空库。 |
| 原请求结果无法确认 | 只读查询同一请求，检查操作记录和计数。不得自动重发。仍有待核对写入时备份应停止。 |
| 选择取消、已有文件、权限变化 | 核对原内容保持不变，区分未写入正文与系统已建空文件。 |
| 写入或关闭失败、回读失败、回读不符 | 对照[备份结果表](README.md#在原设备上备份)分别检查文件和提示。结果未核验或回读不符的文件不得用于恢复。 |
| 私有临时文件清理失败 | 依次叠加已验证成功、首个错误和回读不符。主结果及恢复建议保留，清理告警单列。核验成功后不重做备份。 |
| 恢复到空白安装 | 独立核对文件摘要、工作区标识、工作数量和候选世代。确认后保留原工作区标识，采用新世代。与原地更新分开判断。 |

## 隔离设备

先做[正式 APK 核验](BUILD.md#签名后核对)。正式应用、开发探针和测试输入法分别记录包名、签名和用途。设备测试结束后，按设备驱动流程恢复输入法并销毁测试环境。

### 覆盖更新与同版恢复

1. **覆盖更新。** 在空白虚拟设备上安装[正式 0.17.1](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.1)。创建两项合成工作，保存可核对的回执和备份。确认来源与证书一致，覆盖安装 0.17.2。不得先卸载或清空数据。版本码应从 11 变为 12。冷启动两次，核对应用身份、两项工作、回执、工作区标识和世代，确认没有多写一笔。
2. **草稿与采纳。** 按[两项工作练习](README.md#用两项工作试一次)核对一项截止日。在「采纳预览」点「返回草案」，打开原工作确认截止日未变化。重新预览并确认采纳，核对只有选中的一项改变。切换前后台、横竖屏和冷启动后复查结果。
3. **同版恢复。** 经系统文件选择器保存到新文件，独立计算 SHA-256，与应用显示的摘要核对。保留源设备和备份，在另一份空白 0.17.2 安装中先试取消、损坏副本、有效文件和「稍后核对」。冷启动后候选世代应相同。最后点「确认使用副本」，核对工作、截止日和原回执仍在。工作区标识保留，世代更新。确认恢复会新增一笔恢复记录，不能要求版本号与原库相同。
4. **本机会话。** 按[接着写本机会话](README.md#接着写本机会话)保存一条记录并查找正文。再开启「保留草稿」，写下未提交的普通文字，等本机保存后冷启动。核对同一会话可取回文字、另一范围不可见，工作内容与回执均未改变。用另一台空白设备恢复工作区备份，核对本机会话与草稿没有随工作区迁移。

### 窄屏与触摸

- 不接外部键盘，分别在竖屏、横屏打开空工作区和两项工作列表。核验「新建第一项工作」、工作项右侧的「＋」、左栏「我的一周」及「核对差异」可触达。窄屏左栏用图标，列表底部仍会显示 J/K、F4 等键盘提示。
- 检查日期、完整工作编号、长标题和文字放大后的换行，确认工作范围、原值、新值和确认按钮可读。键盘弹出与收起后，焦点应仍属于原输入框。分别记录按钮被挤出、标题截断或误触时的页面和方向。

### 中文输入和设备程序

[核心设备验收说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/v0.12.6/docs/android-device.md)描述原仓库的托管模拟器流程。使用同仓附件 ID 和已独立核对的摘要，驱动不会接入本地日常设备。

合成键盘来自配套核心的 `xtask/src/android_device/ime-fixture`。仅在一次性模拟器、指定包的新增工作标题框里点「预编辑+」和「确认+」。结果应只有一份「安卓排程验证🙂」。确认后旋转、暂停恢复、保存再冷启动两次。输入框请求多行文本、禁止个性化学习、禁止整屏提取和全屏编辑。Android 17 可能追加建议选择标识。测试键盘、测试权限和合成文本不进入正式 APK。

**在 Linux 主机编译。** 按[准备环境](BUILD.md#准备环境)配置好两种架构，在 `mcbtodo-desktop/android/` 用 Bash 一次执行下面整段。它在 `CARGO_TARGET_DIR` 指定的目录下新建一次性目录，未设置时用当前目录下的 `target/`。只在子进程里改动目标目录。

```bash
(
  set -euo pipefail
  base=${CARGO_TARGET_DIR:-"$PWD/target"}
  mkdir -p -- "$base"
  run=$(mktemp -d -- "$base/device.XXXXXXXX")
  run=$(realpath -- "$run")
  export CARGO_TARGET_DIR="$run/target" CARGO_TERM_COLOR=never
  cargo xtask device-tests 2>&1 | tee "$run/cargo.log" || exit 1

  shopt -s globstar nullglob
  for target in aarch64-linux-android x86_64-linux-android; do
    debug="$CARGO_TARGET_DIR/$target/debug"
    desk=()
    for f in "$debug"/**/android_desk-*; do
      if [[ -f $f && -x $f ]]; then desk+=("$f"); fi
    done
    gui="$debug/mcbtodo-android-gpui-test"
    if (( ${#desk[@]} != 1 )) || [[ ! -f $gui || ! -x $gui ]]; then
      echo "$target 的测试程序缺失或不唯一" >&2
      exit 1
    fi
    grep -F 'Executable tests/android_desk.rs (' "$run/cargo.log" |
      grep -F "/$target/debug/${desk[0]#"$debug"/})" >/dev/null || {
        echo "$target 的文件路径与 Cargo 输出不符" >&2
        exit 1
      }
    install -Dm700 "${desk[0]}" "$run/$target/android_desk"
    install -m700 "$gui" "$run/$target/"
  done
  printf '两种架构均已就绪，取件目录为 %s\n' "$run"
)
```

以本次输出的 `Cargo output` 和两行 `Executable tests/android_desk.rs` 为准。测试程序名带哈希，所在子目录随 Cargo 版本而变。脚本核对路径后将它复制为 `android_desk`，另一个程序保留原名。**只有最后一行显示「两种架构均已就绪」时，才使用该行给出的目录。** 若构建失败或没有这一行，检查工具链和本次 `cargo.log`，修好后重跑整段。不要沿用旧目录或从多个结果里挑一个。

**在隔离虚拟机上核验。** ARM64 选 `aarch64-linux-android`，x86_64 选 `x86_64-linux-android`。只将对应子目录里的两个程序复制到一次性 Android 虚拟机上可写、允许执行的空目录，核对传输前后的 SHA-256。进入该目录后在设备终端运行。

```sh
(
  set -eu
  unset MCB_SESSION
  export RUST_MIN_STACK=8388608
  chmod 700 ./android_desk ./mcbtodo-android-gpui-test
  mkdir desk gpui
  (cd desk && HOME="$PWD" TMPDIR="$PWD" ../android_desk --test-threads=1)
  (cd gpui && HOME="$PWD" TMPDIR="$PWD" ../mcbtodo-android-gpui-test --keys)
)
```

配套 0.17.2 的 `android_desk` 应报告 `test result: ok`、9 项通过、0 项失败。按键测试应打印 `PASS independent views` 和 `PASS Android GPUI TestPlatform` 开头的两行。若执行失败，先核对架构、权限和错误输出，换空目录再试。图形首帧、旋转、暂停、冷启动、文件选择和真实输入连接仍需用 APK 另验。

## 验证普通文件和通知回归

先用普通工作台测试导出。打开「手账」里的已有笔记，或用「＋ 新建笔记」填写标题并点「创建」。输入正文并保存，等正文加载后按[单篇导出步骤](README.md#导出一篇笔记)新建文件。建议文件名为 `mcbtodo-document.md` 和 `mcbtodo-document.txt`，允许改名。

选择前不把正文交给平台。返回后，工作台会核对工作区加载序号、文档、修订、可见目录和读取权限。打开输出流后，第一字节写出前再核对前台状态、SDK 授权和修订。权限或修订变化时，系统选择器创建的空文件可能保留。成功时对照回读摘要，取消、写入失败与回读不符时检查源文档未变。

### 仅供实验包使用的按键

`cargo xtask build --probe /绝对路径/probe.apk` 只生成实验包 `io.github.mcbsmartboy.mcbtodo.gpuiprobe`。仅在隔离设备上使用一次性测试证书。以下按键只在实验包中启用，一次执行一项，日志可按 `GPUI-Rust` 下的 `FileProbe` 和 `WorkProbe` 筛选。

| 按键 | 步骤与验收 |
| --- | --- |
| F2 | 在最后执行，模拟图形启动失败。弹窗显示 M08，点「复制详情」后对照弹窗固定文字，检查可以再次复制，点「关闭」退出。 |
| F3 | 选择新文件后，模拟提供方已打开输出流时授权失效。应记录 `FileProbe revoked after output opened`，文件保持 0 字节。 |
| F4、F6 | 普通文件多选、单选。只选合成样本，核对数量、总字节数和私有缓存标志。取消应只结束选择。不会进入账号或更改登录授权。 |
| F5 | 创建测试文档后放弃一次性写入句柄，模拟来源失效。文件应为空。 |
| F7 | 对固定测试 Markdown 走新建、写入、关闭和回读流程。日志应出现 `FileProbe export verified`。独立比对系统文件和 UTF-8 文本 `# GPUI\n文档验收🙂\n`，两处 `\n` 都表示单个换行符。日志不记录文件摘要。 |
| F8 | 在拒绝通知时运行。覆盖前台抑制、后台回执、后台等待两类状态，日志应出现 `WorkProbe PASS denied`。 |
| F9 | 授权通知后回台运行。检查相隔 2³² 的视图 ID、等待延时、回执优先、400 毫秒结束的操作不发通知、空闲撤销。看到 `WorkProbe TAP receipt now` 后，在一分钟内点通知回台，检查 `WorkProbe PASS granted and foreground return`。同时核对单条通知、通知频道、内容、无操作按钮和不可变启动目标。 |
| F10 | 在两个测试视图模拟操作，转后台后分别在第 3、7、13、16 秒核对等待、回执、等待和清除。再试拒绝权限、点通知回台和关闭视图。 |
| F12、F11 | 先按 F12 检查系统提供方节点的点击属性，再按 F11 请求「月」按钮的无障碍点击。应切到月历，日志返回 `accepted=true`。 |
