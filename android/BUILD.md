# 在 Android 使用共用 GPUI 工作台

**[正式签名 APK](https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/android-v0.12.0/mcbtodo-android-0.12.0.apk)** · [发行说明、校验值与迁出工具](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/android-v0.12.0)

正式应用 ID 为 `io.github.mcbsmartboy.mcbtodo`，版本 0.12.0，versionCode 5。单个 APK 包含 arm64-v8a 和 x86_64，最低 API 26，目标 API 37。应用只声明通知权限。本文的构建命令输出未签名文件，不能直接安装。

## 保留旧工作区

**旧原生版和旧 `.preview` 的「确认结果」会尝试重发原请求。** 请勿为查看回执或解锁菜单点击它。保留原文，公开版升级后在 GPUI 核对。独立 `.preview` 可带未决请求迁出。更新迁出工具之前，请先选好要保留的副本。若需要旧版普通备份，先读[普通备份恢复说明](https://github.com/MCB-SMART-BOY/mcbtodo/blob/main/apps/android/README.md#旧原生应用与普通备份)。更新后无法切换副本或使用旧版恢复入口。

| 安装起点 | 操作 |
| --- | --- |
| 已使用同包 GPUI | 保留现有工作区，直接覆盖更新。无需降级或使用迁出工具。 |
| 公开版 0.1.0、0.2.0、0.2.1 | 保留应用和数据，直接安装由原发行方兼容证书签署的更新。打开「核对旧版工作区」，核对工作区标识、原世代、新世代、条数和未决请求，选择「确认使用副本」。点「稍后核对」可退出，下次继续。 |
| 独立测试版 `.preview` | 在原包内用配套迁出更新导出。保管好导出文件和 SHA-256。首次打开正式版时，选「导入工作区」并核对来源、摘要、工作数和旧请求。 |
| 实验版 `.desktop.lab` | 先在旧 Lab 中完成待查回执的核对。保留原应用，安装相同实验签名的 Lab 迁出更新（code 3）。此更新只提供迁出界面，旧工作台将不能继续使用。点「选择保存位置」，回读成功后记下 SHA-256。正式版中选「导入工作区」并对照摘要。若 Lab 仍有未核对的操作，迁出会停止，请保留应用及其数据。 |
| 全新安装 | 若需导入，先导入。若准备单独开始，选「新建本地工作区」。已有正式库时不能覆盖或合并导入。 |

安装器提示签名不兼容时请保留原应用，向原发行方取得兼容更新。请勿卸载、清空存储或手动覆盖库文件。跨包转移始终经系统文件选择器，由用户选择文件。文件上限为 256 MiB，内容未加密，可能包含任务、附件和旧请求原文。请选择可信的本地存储，核对完成前保留源应用和文件。可以在「核对导入副本」中取消尚未确认的导入，重新选择文件。损坏的导入临时文件可在错误提示中单独移除。

首次打开读取应用私有的 `files/workspace`、`workspace.selected`、所选的 `workspace.copy-*` 和偏好 `decisions.pending`。核对程序保留原请求和原库，在独立目录转换并验证副本。核对结果可能显示回执相符、未查到回执、无法核对。后两种情况仍需根据任务与历史自行核实，请勿直接重做。程序不会重发旧写入。确认后新库位于 `files/.mcbtodo/vault`。缺少原库、选择记录异常、已有未完成的核对、空间不足时保留数据，处理原因后重试。

若出现「mcbtodo 启动失败」，请先保留数据。点「复制详情」可复制错误编号、出错步骤和处理建议。内容固定，不包含路径、系统异常正文或工作区信息。若安卓回调不可用，请长按弹窗文字选择复制。系统无法创建弹窗时只能显示简短提示。

## 备份与恢复正式版

1. 先保存编辑内容，核对所有视图中尚待确认的操作。本机工作区所有者可从工作台右上角「… → 备份本机工作区…」进入。未完成打开、身份或权限不符、仍有待核对操作时，入口可能不可用或备份会停止。
2. 点「选择保存位置」，在系统文件选择器中新建 `mcbtodo-backup.tar`。文件未加密，最多 256 MiB。它含工作、历史、回执、成员与授权记录、资源、工作区内文件和以前的迁移核对记录（可能含旧请求原文）。它不保存未提交的界面草稿、应用设置、设备登录文件或其他旧库的完整副本。请使用可信的本地位置，避免泄露。
3. 应用先在私有目录验证快照并试恢复，再将归档写入新文档，关闭后重新读取并核对 SHA-256。看到「已回读并核对备份」时核对条数并另行保存摘要。取消、空间不足、系统回收进程或文档提供方不支持回读时，请保留本机工作区，重新创建新文件。不要使用未核对的文档。
4. 在同一正式应用的全新安装中选「导入工作区」，打开备份，核对「正式版备份」、摘要、工作区标识、世代及条数。点「确认使用副本」后才可使用恢复的工作区。逻辑根保留，恢复时创建新的世代。旧迁移信息只供追溯，程序不会重发旧请求。已有工作区不能覆盖或合并。请保留原设备和备份，直至复核恢复结果。

## 工作台和平台范围

`shell/` 与 `gpui-test/` 都从 `../..` 引用同一个 Desktop 包。Android Activity 提供窗口、表面、触摸、按键、输入法和应用私有目录。配套核心的 `apps/android-owner` 在进程内持有 SQLite 工作区，SDK 与工作台共用业务操作和回执。唯一的前台组件是 `dev.gpui.mobile.GpuiActivity`。首次打开时由 Rust 通过 `apps/android/native` 核对原库，只有核对完成或明确选择新建后才启动工作台。从最近任务或旧通知恢复冷进程也要通过检查。

- 右上角「… → 新建独立视图」或 Ctrl+Shift+N 添加工作视图。Ctrl+Tab、Ctrl+Shift+Tab 切换，Ctrl+W 关闭。多个视图在一个表面轮换。关闭最后一个视图退到后台。进程被系统终止后，未提交的草稿和视图布局可能丢失。
- 从「… → 后台操作通知」申请通知权限。通知只汇总操作与回执状态。回到前台、任务结束或重新启动时撤销旧通知。没有常驻服务。SDK 仅按原工作区、身份和范围复核未决写入。
- Android 支持离线本地工作。查看已授权的任务中心记录不代表设备可以启动外部 Agent、MCP 服务或 Worker。此 APK 不使用远程替代服务，不声明网络与共享存储权限。外部工作区、Markdown 文件夹、多个独立系统窗口和完整团队身份管理仍以 Linux 客户端为准。

## 开发构建

保持 `mcbtodo-desktop` 和配套 `mcbtodo` 为同级目录。Android 的 Rust 工具 workspace 使用最新 stable，保留 edition 2024 和依赖锁。两个目标程序和配套宿主分别保有独立 workspace 与锁，隔离主机工具、测试功能和发行图。构建未签名包需要 Linux C/C++ 环境、Android SDK Platform 37、Build Tools 37.0.0 和 NDK r30。安装 SDK 的 sdkmanager 可另外使用主机 JDK。安装好工具后，打包仅调用原生 SDK 工具 aapt、aapt2、zipalign 及 LLVM 工具。首次解析需取得锁定依赖。Linux x86_64 可用 SDK 管理器准备工具。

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
cargo xtask build --lab-export
```

在 `android/` 内执行 `cargo xtask` 查看命令。在 Desktop 根目录可通过 `cargo xtask android <命令与参数>` 调用同一入口。`build --check` 检查工具与源文件，`native` 只编译两种 ABI 的库。默认输出为 `$CARGO_TARGET_DIR/mcbtodo-unsigned.apk` 和 `$CARGO_TARGET_DIR/mcbtodo-lab-export-unsigned.apk`。未设置变量时使用 `android/target/`。可在构建命令末尾指定其他 APK 路径。工具使用 `cargo build --locked --release`，确认两种原生库的 ELF 架构、16 KiB 对齐、JNI、入口、版本、权限与 APK 对齐，打印 SHA-256。两种包共用 Rust 库，各自的清单限定入口、身份、权限和自动备份排除规则。开发版只在两个私有 Android 工程中配对同级 SDK 源码，Desktop 根工程的注册表依赖不变。

独立工具可设置 `ANDROID_NDK_HOME`、`BT`、`ANDROID_JAR`。Linux ARM64 主机还需要原生 Clang、LLVM、readelf、qemu-x86_64-static 和 `MCB_ANDROID_TOOLS`。目录应包含 NDK r30 的 `android-ndk-r30/toolchains/llvm/prebuilt/linux-x86_64/{sysroot,lib/clang/21}`、`ld.lld`、与 rustc 匹配的两份 `sysroot/lib/rustlib/<triple>/lib`、`tools/android-37.0` 下的构建工具及 android.jar、`x64/usr/lib` 下的 x86_64 动态加载器和配套库。ARM64 主机须显式指定 `MCB_ANDROID_TOOLS` 的绝对路径。`xtask` 在构建目录创建临时编译入口，使用宿主 PATH 中的 clang。x86_64 目标使用宿主 Clang 对应的内置头和 NDK 的 Android 运行时。

## 平台回调

`cargo xtask` 调用配套仓的 `apps/android/native/platform-dex` 生成一份最小 `classes.dex`。它只声明平台子类、透传父构造器的构造方法和 native 回调。构建和运行都不需要应用自有 Java 源码、Gradle、预制 DEX 或动态代码加载。正式应用使用 5 个类和 20 个回调，Lab 只用一个 Activity 和两个回调。原生入口在首次事件循环之前显式注册回调。IME 和无障碍桥仅在完整工作台启用。AccessKit 使用不含注入器的适配器。

系统文件选择器区分工作区导入、备份、Lab 迁出和普通文件。普通文件单选与多选只接受系统临时授权的文档，将副本保存到应用私有缓存，保留扩展名并清理路径分隔符。每次选择合计最多 256 MiB，进程下次冷启动时清理专属暂存目录。可通过独立测试包的 F6 和 F4 验证。头像与登录文件入口仅在启用 `team` 的 Linux 客户端开放。工作台的 Markdown 和文本导出走独立的新建、保存和回读流程。不会将 URI 当成普通路径。文件选择中途丢失进程时，只有带匹配恢复状态的首次导入可以重新核对。写出需要重新选择目标。

## 从已发布的 SDK 构建

重建 Android 0.12.0 时，在 [Desktop](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/tree/android-v0.12.0) 和 [核心](https://github.com/MCB-SMART-BOY/mcbtodo/tree/android-v0.12.0) 两个仓库都选 `android-v0.12.0`。电脑端标签仍含早期 Android 实现。

发布前，先在没有源替换、路径补丁或本地镜像的独立环境核对 Desktop 正式根锁与已发布的 SDK、核心版本。确保配套的两份源码来自已经核对的发行提交。从 `mcbtodo-desktop/android` 执行下列命令。暂存目录必须尚不存在。

```bash
cargo xtask registry-release --check ../../android-preflight
cargo xtask registry-release ../../android-release
```

预检在新目录保留工作台与私有宿主，移除公开包的本地路径和 SDK 开发补丁。Cargo 只在暂存副本为已发布依赖填入注册表来源与摘要。暂存前检查 Desktop、Android 工具、两个入口、历史测试、owner 与 native 的七份锁。五个子工程的锁随后在两种 ABI 上重验，并逐一比对 `meros-dag` 与 Desktop 根锁中 crates.io 包的身份。两个入口都必须解析唯一的九个公开 mcbtodo 包、同一份 Desktop 包、六项 SDK 功能和工作台的默认功能。正式命令还会生成两个未签名 APK。保存暂存目录的锁文件、源码提交与 APK 摘要。模拟注册表的锁和摘要仅能用于演练。

**两个证书分别管理。** 正式包只能用原正式应用的兼容证书签署。Lab 迁出包只给旧实验包使用，必须匹配其原实验签名。两种构建均不创建或读取签名材料。签名后重新验证证书、包名、版本、两种 ABI 和对齐，逐版覆盖旧 APK 并复测实际设备。禁止用实验签名替换正式发行身份。

## 回归检查

在 `android/` 下运行主机检查和交叉编译。设备程序应在仅含合成数据的独立环境运行。

```bash
cargo test --locked --manifest-path ../../mcbtodo/apps/android-owner/Cargo.toml --lib
cargo xtask verify
cargo clippy --locked --all-targets --workspace -- -D warnings
cargo xtask device-tests
```

`verify` 执行无需样本的宿主测试和格式检查。回归包括输入法组合、两端选区和焦点替换，通知与旋转，系统文件关闭失败和回读损坏，已有目标拒绝覆盖，清单异常，以及独立解码平台回调的构造器、父类与方法签名。

### 历史升级与无障碍

在 Linux 上设置两个绝对目录后执行 `cargo xtask test-upgrade`。测试只复制合成样本到临时目录，使用与 APK 相同的 Rust 交接函数。缺少任何一套材料时会失败。

- `MCB_ANDROID_DEVICE_SAMPLES` 包含 0.1.0、0.2.0、0.2.1 各自的 `<版本>-matched` 和 `<版本>-missing` 六套目录，由配套核心的 `apps/android/native` 下 `cargo xtask history --samples <目录>` 生成。
- `MCB_PREVIEW_SAMPLES` 包含两版旧预览程序在切换副本并提交一次写入后生成的 `phase3-handoff.tar` 和 `phase4-handoff.tar`。

另可设置 `JAVA_HOME` 指向 Linux 主机的 JDK 21 后执行 `cargo xtask test-accessibility`。只有这项额外的宿主测试会用 JNI Invocation API 加载本机 VM，检查 AccessKit 点击、焦点、文本、滚动和过期节点。该测试不编译应用代码到 JVM，测试依赖不会装入 APK。

### 隔离设备

将对应目标的 `android_desk-<hash> --test-threads=1` 和 `mcbtodo-android-gpui-test --keys` 放到独立虚拟机，使用临时可写的 HOME、TMPDIR 和当前目录，设置 `RUST_MIN_STACK=8388608`。这些程序核验视图、按键和场景。GPU 首帧、旋转、暂停、进程重开、系统文件选择和真实输入连接需要安装 APK 单独验证。

`cargo xtask build --probe /绝对路径/probe.apk` 只生成未签名实验包 `io.github.mcbsmartboy.mcbtodo.gpuiprobe`，请仅在隔离设备上使用一次性测试证书。按 F12 查看系统提供方节点的点击属性，F11 请求「月」按钮的无障碍点击。应切换月历，日志返回 accepted=true。F10 在两个测试视图中模拟操作，应用进入后台后分别在第 3、7、13、16 秒核对等待、回执、等待和清除。再试拒绝权限、点通知回台和关闭视图。上述按键代码只在实验包中启用。

正式安装的合成键盘回归由配套仓 `xtask/src/android_device/ime-fixture` 执行。只在一次性虚拟机和指定包的新增工作标题框里点击「预编辑+」和「确认+」。应只得到一份「安卓排程验证🙂」。旋转、暂停恢复、保存后再冷启动两次核对。输入框请求多行文本、禁止个性化学习、禁止整屏提取和全屏编辑。Android 17 可能在 inputType 追加建议选择标识。测试键盘、测试权限和合成内容均不进入正式应用。

还应分别验证通知回台、已有工作区拒绝导入、系统选择器取消、新文件写出与回读、稍后核对、全新安装恢复和旧请求不重发。请在合成设备测试结束后按设备驱动流程恢复输入法并销毁测试环境。

## 验证普通文件和通知回归

在工作台「手账」中打开已有笔记，或点「＋ 新建笔记」，填写标题后点「创建」，再输入正文并保存。等正文加载完成，在文档标签栏末端点「… 文档操作」，选择「导出 Markdown」或「导出文本」。系统选择器使用固定建议名 `mcbtodo-document.md` 或 `mcbtodo-document.txt`，可以自己改名。请新建文件。返回后，工作台会检查当前的读取权限、工作区加载序号、文档、修订以及可见目录，再通过 SDK 重新读取目录和正文，与当前视图二次核对。确认目标为空并打开输出流后，首字节写出前再核对工作台仍处于前台、SDK 授权和修订仍有效。收到新的回读摘要后，请保留它以便对照系统文件。权限或修订变化时将拒绝导出，选择器创建的空文件可能保留。选择前不会把正文交给平台。对话框取消、读写或回读失败均不会修改原文档。

其余按键只供 `.gpuiprobe` 和无真实数据的独立虚拟机使用。一次只执行一项，可从 `GPUI-Rust` 日志筛选 `FileProbe` 和 `WorkProbe`。

| 按键 | 步骤与验收 |
| --- | --- |
| F2 | 在最后执行，模拟图形启动失败。弹窗显示 M08，点「复制详情」后对照弹窗固定文字，检查可以再次复制，点「关闭」退出。 |
| F3 | 选择新文件后，模拟提供方已打开输出流时授权失效。应记录 `FileProbe revoked after output opened`，文件保持 0 字节。 |
| F4、F6 | 普通文件多选、单选。只选合成样本，核对数量、总字节数和私有缓存标志。取消应只结束选择。不会进入账号或更改登录授权。 |
| F5 | 创建测试文档后放弃一次性写入句柄，模拟来源失效。文件应为空。 |
| F7 | 对固定测试 Markdown 走新建、写入、关闭和回读流程。核对系统文件与日志 SHA-256。 |
| F8 | 在拒绝通知时运行。覆盖前台抑制、后台回执、后台等待两类状态，日志应出现 `WorkProbe PASS denied`。 |
| F9 | 授权通知后回台运行。检查相隔 2³² 的视图 ID、等待延时、回执优先、400 毫秒结束的操作不发通知、空闲撤销。看到 `WorkProbe TAP receipt now` 后，在一分钟内点通知回台，检查 `WorkProbe PASS granted and foreground return`。同时核对单条通知、通知频道、内容、无操作按钮和不可变启动目标。 |
