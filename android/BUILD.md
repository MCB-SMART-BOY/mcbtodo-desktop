# 在 Android 使用共用 GPUI 工作台

**[已发布的 0.12.0 签名 APK](https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/android-v0.12.0/mcbtodo-android-0.12.0.apk)** · [发行说明、校验值与迁出工具](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/android-v0.12.0)

正式应用 ID 为 `io.github.mcbsmartboy.mcbtodo`，当前开发版本 0.13.0，versionCode 6，配套核心 0.12.0、SDK 0.13.0 和 IPC 13。单个 APK 包含 arm64-v8a 和 x86_64，最低 API 26，目标 API 37。应用只声明通知权限。本文的构建命令输出未签名文件，不能直接安装。

## 首次使用和数据保护

全新安装时选「新建本地工作区」。已有正式备份时，请先选「导入工作区」，核对后再确认。已有工作区不能覆盖或合并。若暂时不想使用所选副本，可在「核对导入副本」中取消尚未确认的导入，再选其他文件。

**请勿卸载或清空存储。** 更新前请备份并核对签名，若安装器要求先卸载，请停止操作。仍有旧原生版、`.preview` 或 `.desktop.lab` 数据时，请保留原应用，查阅[冻结版的迁移说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/6d09deb18de72a7885cbd39c35484eeef912dc16/apps/android/README.md)。请勿为查看回执点击旧版「确认结果」，它可能再次提交请求。

若出现「mcbtodo 启动失败」，请先保留数据。点「复制详情」可复制错误编号、出错步骤和处理建议。内容固定，不包含路径、系统异常正文或工作区信息。若安卓回调不可用，请长按弹窗文字选择复制。系统无法创建弹窗时只能显示简短提示。

## 备份与恢复正式版

1. 先保存编辑内容，核对所有视图中尚待确认的操作。本机工作区所有者可从工作台右上角「… → 备份本机工作区…」进入。未完成打开、身份或权限不符、仍有待核对操作时，入口可能不可用或备份会停止。
2. 点「选择保存位置」，在系统文件选择器中新建 `mcbtodo-backup.tar`。文件未加密，最多 256 MiB。它含工作、历史、回执、成员与授权记录、资源、工作区内文件和以前的迁移核对记录（可能含旧请求原文）。它不保存未提交的界面草稿、应用设置、设备登录文件或其他旧库的完整副本。请使用可信的本地位置，避免泄露。
3. 应用先在私有目录验证快照并试恢复，再将归档写入新文档，关闭后重新读取并核对 SHA-256。看到「已回读并核对备份」时核对条数并另行保存摘要。若另有「应用内仍有临时文件待清理」，核验结果仍然有效。点「完成」后，应用只会尝试清理能确认归属的临时文件，无需重做备份。看到「未写入备份内容」时按提示检查工作区、权限或目标文件。若有未决操作，请先核对原请求，勿重复提交。看到「写入结果未核验」或「文件回读不符」时，请保留本机工作区，勿使用该文件。
4. 在同一正式应用的全新安装中选「导入工作区」，打开备份，核对「正式版备份」、摘要、工作区标识、世代及条数。点「确认使用副本」后才可使用恢复的工作区。逻辑根保留，恢复时创建新的世代。旧迁移信息只供追溯，程序不会重发旧请求。已有工作区不能覆盖或合并。请保留原设备和备份，直至复核恢复结果。

## 工作台和平台范围

`shell/` 与 `gpui-test/` 都从 `../..` 引用同一个 Desktop 包。Android Activity 提供窗口、表面、触摸、按键、输入法和应用私有目录。配套核心的 `apps/android-owner` 在进程内持有 SQLite 工作区，SDK 与工作台共用业务操作和回执。唯一的前台组件是 `dev.gpui.mobile.GpuiActivity`。首次打开时由 Rust 通过 `apps/android/native` 检查本机工作区，只有状态明确、已确认导入或明确选择新建后才启动工作台。从最近任务或旧通知恢复冷进程也要通过检查。

- 右上角「… → 新建独立视图」或 Ctrl+Shift+N 添加工作视图。Ctrl+Tab、Ctrl+Shift+Tab 切换，Ctrl+W 关闭。多个视图在一个表面轮换。关闭最后一个视图退到后台。进程被系统终止后，未提交的草稿和视图布局可能丢失。
- 从「… → 后台操作通知」申请通知权限。通知只汇总操作与回执状态。回到前台、任务结束或重新启动时撤销旧通知。没有常驻服务。SDK 仅按原工作区、身份和范围复核未决写入。
- Android 支持离线本地工作。查看已授权的任务中心记录不代表设备可以启动外部 Agent、MCP 服务或 Worker。此 APK 不使用远程替代服务，不声明网络与共享存储权限。外部工作区、Markdown 文件夹、多个独立系统窗口和完整团队身份管理仍以 Linux 客户端为准。

## 开发构建

保持 `libmeros`、`meros`、`mcbtodo` 和 `mcbtodo-desktop` 四个源码目录同级。开发构建使用带版本约束的相对路径与 `--locked`，缺少配套源码或锁不匹配会停止构建。Android 的 Rust 工具 workspace 使用最新 stable，保留 edition 2024 和依赖锁。两个目标程序和配套宿主分别保有独立 workspace 与锁，隔离主机工具、测试功能和发行图。构建未签名包需要 Linux C/C++ 环境、Android SDK Platform 37、Build Tools 37.0.0 和 NDK r30。安装 SDK 的 sdkmanager 可另外使用主机 JDK。安装好工具后，打包仅调用原生 SDK 工具 aapt、aapt2、zipalign 及 LLVM 工具。首次解析需取得锁定依赖。Linux x86_64 可用 SDK 管理器准备工具。

```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
sdkmanager "platforms;android-37.0" "build-tools;37.0.0" "ndk;30.0.16248370"
rustup update stable
rustup target add --toolchain stable aarch64-linux-android x86_64-linux-android
cd mcbtodo-desktop
cargo xtask check-shared-desktop --sdk ../mcbtodo/crates/client
cd android
cargo xtask build --check
cargo xtask build
```

在 `android/` 内执行 `cargo xtask` 查看命令。在 Desktop 根目录可通过 `cargo xtask android <命令与参数>` 调用同一入口。`build --check` 检查工具与源文件，`native` 只编译两种 ABI 的库。默认输出为 `$CARGO_TARGET_DIR/mcbtodo-unsigned.apk`。未设置变量时使用 `android/target/`。可在构建命令末尾指定其他 APK 路径。工具使用 `cargo build --locked --release`，确认两种原生库的 ELF 架构、16 KiB 对齐、JNI、入口、版本、权限与 APK 对齐，打印 SHA-256。开发版的 Desktop 根工程和 Android 宿主都使用同一套本地 SDK。

独立工具可设置 `ANDROID_NDK_HOME`、`BT`、`ANDROID_JAR`。Linux ARM64 主机还需要原生 Clang、LLVM、readelf、qemu-x86_64-static 和 `MCB_ANDROID_TOOLS`。目录应包含 NDK r30 的 `android-ndk-r30/toolchains/llvm/prebuilt/linux-x86_64/{sysroot,lib/clang/21}`、`ld.lld`、与 rustc 匹配的两份 `sysroot/lib/rustlib/<triple>/lib`、`tools/android-37.0` 下的构建工具及 android.jar、`x64/usr/lib` 下的 x86_64 动态加载器和配套库。ARM64 主机须显式指定 `MCB_ANDROID_TOOLS` 的绝对路径。`xtask` 在构建目录创建临时编译入口，使用宿主 PATH 中的 clang。x86_64 目标使用宿主 Clang 对应的内置头和 NDK 的 Android 运行时。

## 平台回调

`cargo xtask` 调用配套仓的 `apps/android/native/platform-dex` 生成一份最小 `classes.dex`。它只声明平台子类、透传父构造器的构造方法和 native 回调。构建和运行都不需要应用自有 Java 源码、Gradle、预制 DEX 或动态代码加载。正式应用使用 5 个类和 20 个回调，Lab 只用一个 Activity 和两个回调。原生入口在首次事件循环之前显式注册回调。IME 和无障碍桥仅在完整工作台启用。AccessKit 使用不含注入器的适配器。

系统文件选择器区分工作区导入、备份、Lab 迁出和普通文件。普通文件单选与多选只接受系统临时授权的文档，将副本保存到应用私有缓存，保留扩展名并清理路径分隔符。每次选择合计最多 256 MiB，进程下次冷启动时清理专属暂存目录。可通过独立测试包的 F6 和 F4 验证。头像与登录文件入口仅在启用 `team` 的 Linux 客户端开放。工作台的 Markdown 和文本导出走独立的新建、保存和回读流程。应用在打开输出流后、写入正文前再次检查当前修订和读取权限。复核未通过时不会写入正文，系统可能已创建空文件。无法核验或回读不符时请保留原文。不会将 URI 当成普通路径。文件选择中途丢失进程时，只有带匹配恢复状态的首次导入可以重新核对。写出需要重新选择目标。

## 从已发布的 SDK 构建

当前源码开发版本会在创建暂存目录之前拒绝 `registry-release`。请使用上方开发构建步骤。以下命令仅适用于根清单已切到确切注册表版本的发行源码。发布前，先在没有源替换、路径补丁或本地镜像的独立环境核对 Desktop 正式根锁与已发布的 SDK、核心版本。确保配套的两份源码来自已经核对的发行提交。从 `mcbtodo-desktop/android` 执行下列命令。暂存目录必须尚不存在。

```bash
cargo xtask registry-release --check ../../android-preflight
cargo xtask registry-release ../../android-release
```

预检将工作台与私有宿主复制到新目录，移除公开包的本地路径和 SDK 开发补丁。Cargo 只在暂存副本中为已发布依赖填入注册表来源与摘要。暂存前检查 Desktop、Android 工具、两个入口、工作区回归测试、owner 和 native 的七份锁。native 的所有 workspace 成员都随清单暂存，以便 Cargo 解析。五个子工程的锁随后在两种 ABI 上重验，并逐一比对 `meros-dag` 与 Desktop 根锁中 crates.io 包的身份。两个入口都必须解析唯一的九个公开 mcbtodo 包、同一份 Desktop 包、六项 SDK 功能和工作台的默认功能。

`--check` 只预检。正式命令在指定暂存目录中生成一个 `mcbtodo-unsigned.apk`。请保留锁文件、源码提交与 APK 摘要。构建不创建或读取签名材料。正式包必须使用原正式应用的兼容证书签署，签名后重新验证证书、包名、版本、两种 ABI 和对齐，并在隔离设备上验收。

如需复现冻结的 Android 发行，请使用同一标签的 [Desktop](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/android-v0.12.0/android/BUILD.md) 和[核心](https://github.com/MCB-SMART-BOY/mcbtodo/tree/android-v0.12.0)。完整源码中的历史迁出工具 `build --lab-export` 保留为独立手动入口，只能使用原实验签名。正式包暂存目录不包含 Lab 清单。

## 回归检查

在 `android/` 下用 Linux 主机执行。测试只在临时目录构造当前工作区，无需外部数据或设备。

```bash
env -u MCB_SESSION cargo test --locked --manifest-path ../../mcbtodo/apps/android-owner/Cargo.toml --lib
cargo xtask verify
cargo clippy --locked --all-targets --workspace -- -D warnings
cargo clippy --locked --manifest-path history-tests/Cargo.toml --all-targets --workspace -- -D warnings
```

`verify` 依次对 Android 工具和工作区回归测试运行锁定的测试和格式检查。覆盖输入法组合、两端选区和焦点替换，通知与旋转，系统文件关闭失败和回读损坏，已有目标拒绝覆盖，清单异常，以及独立解码平台回调的构造器、父类与方法签名。

[工作区回归测试](history-tests/tests/history.rs)调用当前宿主的交接接口。状态不明确、请求字段异常或输入损坏时不创建正式库。有待核对写入时不能备份，导入不能覆盖已有工作区。同版冷备份使用两项合成工作，核对文件和界面 SHA-256、条数、工作区标识与新世代。中断后重新打开仍须核对。取消会清理私有暂存副本，重新导入后前次令牌失效。只有确认后才可打开副本。首次导入没有历史核对记录，再次备份时只保留刚确认的一条记录。源工作区与所选文件应保持不变。

### 无障碍

设置 `JAVA_HOME` 指向 Linux 主机的 JDK 21 后执行 `cargo xtask test-accessibility`。这项额外的宿主测试用 JNI Invocation API 加载本机 VM，检查 AccessKit 点击、焦点、文本、滚动和过期节点。它不编译应用代码到 JVM，测试依赖不会装入 APK。

### 隔离设备

按配套核心的[设备验收说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/docs/android-device.md)使用一个正式签名 APK 和全新的专用模拟器。在 GPUI 表单创建两项英文工作，核对前后台切换、旋转和冷启动。通过系统文件选择器新建备份，核对摘要后在同版空白安装中只读导入，检查工作区 UUID、新世代、零条既有核对记录和两项工作。确认后再冷启动并验证中文输入法。切勿在日常设备上执行此流程。

`cargo xtask device-tests` 交叉编译设备测试程序。将对应目标的 `android_desk-<hash> --test-threads=1` 和 `mcbtodo-android-gpui-test --keys` 放到独立虚拟机，使用临时可写的 HOME、TMPDIR 和当前目录，设置 `RUST_MIN_STACK=8388608`。这些程序核验视图、按键和场景。GPU 首帧、旋转、暂停、进程重开、系统文件选择和真实输入连接需要安装 APK 单独验证。

`cargo xtask build --probe /绝对路径/probe.apk` 只生成未签名实验包 `io.github.mcbsmartboy.mcbtodo.gpuiprobe`，请仅在隔离设备上使用一次性测试证书。按 F12 查看系统提供方节点的点击属性，F11 请求「月」按钮的无障碍点击。应切换月历，日志返回 accepted=true。F10 在两个测试视图中模拟操作，应用进入后台后分别在第 3、7、13、16 秒核对等待、回执、等待和清除。再试拒绝权限、点通知回台和关闭视图。上述按键代码只在实验包中启用。

正式安装的合成键盘回归由配套仓 `xtask/src/android_device/ime-fixture` 执行。只在一次性虚拟机和指定包的新增工作标题框里点击「预编辑+」和「确认+」。应只得到一份「安卓排程验证🙂」。旋转、暂停恢复、保存后再冷启动两次核对。输入框请求多行文本、禁止个性化学习、禁止整屏提取和全屏编辑。Android 17 可能在 inputType 追加建议选择标识。测试键盘、测试权限和合成内容均不进入正式应用。

还应分别验证通知回台、已有工作区拒绝导入、系统选择器取消、新文件写出与回读、稍后核对、同版恢复和未决写入不重发。请在合成设备测试结束后按设备驱动流程恢复输入法并销毁测试环境。

## 验证普通文件和通知回归

在工作台「手账」中打开已有笔记，或点「＋ 新建笔记」，填写标题后点「创建」，再输入正文并保存。等正文加载完成，在文档标签栏末端点「… 文档操作」，选择「导出 Markdown」或「导出文本」。系统选择器使用固定建议名 `mcbtodo-document.md` 或 `mcbtodo-document.txt`，可以自己改名。请新建文件。返回后，工作台会检查当前的读取权限、工作区加载序号、文档、修订以及可见目录，再通过 SDK 重新读取目录和正文，与当前视图二次核对。确认目标为空并打开输出流后，首字节写出前再核对工作台仍处于前台、SDK 授权和修订仍有效。收到新的回读摘要后，请保留它以便对照系统文件。权限或修订变化时将拒绝导出，选择器创建的空文件可能保留。选择前不会把正文交给平台。对话框取消、读写或回读失败均不会修改原文档。

其余按键只供 `.gpuiprobe` 和无真实数据的独立虚拟机使用。一次只执行一项，可从 `GPUI-Rust` 日志筛选 `FileProbe` 和 `WorkProbe`。

| 按键 | 步骤与验收 |
| --- | --- |
| F2 | 在最后执行，模拟图形启动失败。弹窗显示 M08，点「复制详情」后对照弹窗固定文字，检查可以再次复制，点「关闭」退出。 |
| F3 | 选择新文件后，模拟提供方已打开输出流时授权失效。应记录 `FileProbe revoked after output opened`，文件保持 0 字节。 |
| F4、F6 | 普通文件多选、单选。只选合成样本，核对数量、总字节数和私有缓存标志。取消应只结束选择。不会进入账号或更改登录授权。 |
| F5 | 创建测试文档后放弃一次性写入句柄，模拟来源失效。文件应为空。 |
| F7 | 对固定测试 Markdown 走新建、写入、关闭和回读流程。日志应出现 `FileProbe export verified`。独立比对系统文件和 UTF-8 文本 `# GPUI\n文档验收🙂\n`，两处 `\n` 都表示单个换行符。日志不记录文件摘要。 |
| F8 | 在拒绝通知时运行。覆盖前台抑制、后台回执、后台等待两类状态，日志应出现 `WorkProbe PASS denied`。 |
| F9 | 授权通知后回台运行。检查相隔 2³² 的视图 ID、等待延时、回执优先、400 毫秒结束的操作不发通知、空闲撤销。看到 `WorkProbe TAP receipt now` 后，在一分钟内点通知回台，检查 `WorkProbe PASS granted and foreground return`。同时核对单条通知、通知频道、内容、无操作按钮和不可变启动目标。 |
