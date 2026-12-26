# 在 Android 使用共用 GPUI 工作台

正式应用 ID 为 `io.github.mcbsmartboy.mcbtodo`，版本 0.12.0，versionCode 5。单个 APK 包含 arm64-v8a 和 x86_64，最低 API 26，目标 API 37。应用只声明通知权限。本文的构建命令输出未签名文件，不能直接安装。

## 保留旧工作区

| 安装起点 | 操作 |
| --- | --- |
| 公开版 0.1.0、0.2.0、0.2.1 | 保留应用和数据，直接安装由原发行方兼容证书签署的更新。打开「核对旧版工作区」，核对工作区标识、原世代、新世代、条数和未决请求，选择「确认使用副本」。点「稍后核对」可退出，下次继续。 |
| 独立测试版 `.preview` | 在原包内用配套迁出更新导出。保管好导出文件和 SHA-256。首次打开正式版时，选「导入工作区」并核对来源、摘要、工作数和旧请求。 |
| 实验版 `.desktop.lab` | 先在旧 Lab 中完成待查回执的核对。保留原应用，安装相同实验签名的 Lab 迁出更新（code 3）。此更新只提供迁出界面，旧工作台将不能继续使用。点「选择保存位置」，回读成功后记下 SHA-256。正式版中选「导入工作区」并对照摘要。若 Lab 仍有未核对的操作，迁出会停止，请保留应用及其数据。 |
| 全新安装 | 若需导入，先导入。若准备单独开始，选「新建本地工作区」。已有正式库时不能覆盖或合并导入。 |

安装器提示签名不兼容时请保留原应用，向原发行方取得兼容更新。请勿卸载、清空存储或手动覆盖库文件。跨包转移始终经系统文件选择器，由用户选择文件。文件上限为 256 MiB，内容未加密，可能包含任务、附件和旧请求原文。请选择可信的本地存储，核对完成前保留源应用和文件。可以在「核对导入副本」中取消尚未确认的导入，重新选择文件。损坏的导入临时文件可在错误提示中单独移除。

首次打开读取应用私有的 `files/workspace`、`workspace.selected`、所选的 `workspace.copy-*` 和偏好 `decisions.pending`。核对程序保留原请求和原库，在独立目录转换并验证副本。核对结果可能显示回执相符、未查到回执、无法核对。后两种情况仍需根据任务与历史自行核实，请勿直接重做。程序不会重发旧写入。确认后新库位于 `files/.mcbtodo/vault`。缺少原库、选择记录异常、已有未完成的核对、空间不足时保留数据，处理原因后重试。

## 备份与恢复正式版

1. 先保存编辑内容，核对所有视图中尚待确认的操作。本机工作区所有者可从工作台右上角「… → 备份本机工作区…」进入。未完成打开、身份或权限不符、仍有待核对操作时，入口可能不可用或备份会停止。
2. 点「选择保存位置」，在系统文件选择器中新建 `mcbtodo-backup.tar`。文件未加密，最多 256 MiB。它含工作、历史、回执、成员与授权记录、资源、工作区内文件和以前的迁移核对记录（可能含旧请求原文）。它不保存未提交的界面草稿、应用设置、设备登录文件或其他旧库的完整副本。请使用可信的本地位置，避免泄露。
3. 应用先在私有目录验证快照并试恢复，再将归档写入新文档，关闭后重新读取并核对 SHA-256。看到「已回读并核对备份」时核对条数并另行保存摘要。取消、空间不足、系统回收进程或文档提供方不支持回读时，请保留本机工作区，重新创建新文件。不要使用未核对的文档。
4. 在同一正式应用的全新安装中选「导入工作区」，打开备份，核对「正式版备份」、摘要、工作区标识、世代及条数。点「确认使用副本」后才可使用恢复的工作区。逻辑根保留，恢复时创建新的世代。旧迁移信息只供追溯，程序不会重发旧请求。已有工作区不能覆盖或合并。请保留原设备和备份，直至复核恢复结果。

## 工作台和平台范围

`shell/` 与 `gpui-test/` 都从 `../..` 引用同一个 Desktop 包。Android Activity 提供窗口、表面、触摸、按键、输入法和应用私有目录。配套核心的 `apps/android-owner` 在进程内持有 SQLite 工作区，SDK 与工作台共用业务操作和回执。首启由 `UpgradeActivity` 交给 `apps/android/native` 的迁移器，只有核对完成或明确选择新建后才进入 `GpuiActivity`。从最近任务或旧通知恢复冷进程也要通过检查。

- 右上角「… → 新建独立视图」或 Ctrl+Shift+N 添加工作视图。Ctrl+Tab、Ctrl+Shift+Tab 切换，Ctrl+W 关闭。多个视图在一个表面轮换。关闭最后一个视图退到后台。进程被系统终止后，未提交的草稿和视图布局可能丢失。
- 从「… → 后台操作通知」申请通知权限。通知只汇总操作与回执状态。回到前台、任务结束或重新启动时撤销旧通知。没有常驻服务。SDK 仅按原工作区、身份和范围复核未决写入。
- Android 支持离线本地工作。查看已授权的任务中心记录不代表设备可以启动外部 Agent、MCP 服务或 Worker。此 APK 不使用远程替代服务，不声明网络与共享存储权限。外部工作区、Markdown 文件夹、多个独立系统窗口和完整团队身份管理仍以 Linux 客户端为准。

## 开发构建

保持 `mcbtodo-desktop` 和配套 `mcbtodo` 为同级目录。Android 的 Rust 工具 workspace 使用最新 stable，保留 edition 2024 和依赖锁。两个目标程序和配套宿主分别保有独立 workspace 与锁，隔离主机工具、测试功能和发行图。需要 Linux C/C++ 环境、JDK 21、Android SDK Platform 37、Build Tools 37.0.0、NDK r30。首次解析需取得锁定依赖。Linux x86_64 可用 SDK 管理器准备工具。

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

在 `android/` 内执行 `cargo xtask` 查看命令。在 Desktop 根目录可通过 `cargo xtask android <命令与参数>` 调用同一入口。`build --check` 检查工具与源文件，`native` 只编译两种 ABI 的库。默认输出为 `$CARGO_TARGET_DIR/mcbtodo-unsigned.apk` 和 `$CARGO_TARGET_DIR/mcbtodo-lab-export-unsigned.apk`。未设置变量时使用 `android/target/`。可在构建命令末尾指定其他 APK 路径。工具使用 `cargo build --locked --release`，确认两种原生库的 ELF 架构、16 KiB 对齐、JNI、入口、版本、权限与 APK 对齐，打印 SHA-256。两种包共用 Java 和 Rust 产物，由各自清单限制入口与权限。开发版只在两个私有 Android 工程中配对同级 SDK 源码，Desktop 根工程的注册表依赖不变。

独立工具可设置 `ANDROID_NDK_HOME`、`BT`、`ANDROID_JAR`。Linux ARM64 主机还需要原生 Clang、LLVM、readelf、qemu-x86_64-static 和 `MCB_ANDROID_TOOLS`。目录应包含 NDK r30 的 `android-ndk-r30/toolchains/llvm/prebuilt/linux-x86_64/{sysroot,lib/clang/21}`、`ld.lld`、与 rustc 匹配的两份 `sysroot/lib/rustlib/<triple>/lib`、`tools/android-37.0` 下的构建工具及 android.jar、`x64/usr/lib` 下的 x86_64 动态加载器和配套库。ARM64 主机须显式指定 `MCB_ANDROID_TOOLS` 的绝对路径。`xtask` 在构建目录创建临时编译入口，使用宿主 PATH 中的 clang。x86_64 目标使用宿主 Clang 对应的内置头和 NDK 的 Android 运行时。

## 从已发布的 SDK 构建

发布前，先在没有源替换、路径补丁或本地镜像的独立环境核对 Desktop 正式根锁与已发布的 SDK、核心版本。确保配套的两份源码来自已经核对的发行提交。从 `mcbtodo-desktop/android` 执行下列命令。暂存目录必须尚不存在。

```bash
cargo xtask registry-release --check ../../android-preflight
cargo xtask registry-release ../../android-release
```

预检在新目录保留工作台与私有宿主，移除公开包的本地路径和 SDK 开发补丁。Cargo 只在暂存副本为已发布依赖填入注册表来源与摘要。暂存前检查 Desktop、Android 工具、两个入口、owner 与 native 的六份锁。四个目标子工程的锁随后在两种 ABI 上重验，并逐一比对 `meros-dag` 与 Desktop 根锁中 crates.io 包的身份。两个入口都必须解析唯一的九个公开 mcbtodo 包、同一份 Desktop 包、六项 SDK 功能和工作台的默认功能。正式命令还会生成两个未签名 APK。保存暂存目录的锁文件、源码提交与 APK 摘要。模拟注册表的锁和摘要仅能用于演练。

**两个证书分别管理。** 正式包只能用原正式应用的兼容证书签署。Lab 迁出包只给旧实验包使用，必须匹配其原实验签名。两种构建均不创建或读取签名材料。签名后重新验证证书、包名、版本、两种 ABI 和对齐，逐版覆盖旧 APK 并复测实际设备。禁止用实验签名替换正式发行身份。

## 回归检查

在 `android/` 下运行主机检查和交叉编译。设备程序应在仅含合成数据的独立环境运行。

```bash
cargo test --locked --manifest-path ../../mcbtodo/apps/android-owner/Cargo.toml --lib
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo xtask device-tests
cargo xtask fixtures
```

将对应目标的 `android_desk-<hash> --test-threads=1` 和 `mcbtodo-android-gpui-test --keys` 放到独立虚拟机，使用临时、可写的 HOME、TMPDIR 和当前目录，设置 `RUST_MIN_STACK=8388608`。GPUI TestPlatform 能检验视图、按键与场景输出。实际 GPU、首帧、输入法、旋转、分屏、暂停、杀进程重开和离线落盘需要另测。

`cargo xtask test-upgrade 28` 通过 Robolectric 运行 Java 首启界面和实际 JNI 迁移函数。设置 `ROBOLECTRIC_HOME` 为离线 Robolectric 4.14.1 目录，根下放对应版本的 instrumented Android jar，`jars/` 下放 JUnit 4.13.2、Robolectric 和其依赖（含已解包的 AndroidX test monitor 与 espresso-idling-resource 的 classes.jar）。设置 `MCB_LEGACY_FIXTURE` 为历史标签中链接原 `mcbtodo_mobile` 的测试程序，该程序接收两个参数，即临时工作区路径和请求 JSON，打印原始 `dispatch` 返回值。分别使用 0.1.0、0.2.0、0.2.1 的实际引擎，按可用环境传入 26、28、33 或 35。用 `MCB_PREVIEW_SAMPLES` 指定两版预览程序生成的 `phase3-handoff.tar` 和 `phase4-handoff.tar` 所在目录，样本应含一次选择切换及可核对回执。未设置时会跳过这两例。主机测试需要 GNU timeout 和已缓存的 Cargo 依赖。测试包含新文档的写入和回读、已有文档拒写、取消、回读损坏、全新安装显式恢复与再次导出。主机测试使用离线持有者和模拟文档提供方，只观察 GPUI 启动 Intent，不会创建真实 Surface。运行中的持有者和真实系统文件选择器另在隔离设备验证。

`tests/Load.java` 用于核对 ART 加载与 JNI 方法。`cargo xtask fixtures` 输出独立的 `ime-fixture-unsigned.apk` 和 `notification-fixture-unsigned.apk`，仅供一次性模拟器检查中文预编辑、表情提交、通知许可和拒绝行为。测试程序位于 `tests/ime-fixture/` 和 `tests/notification-fixture/`，均不进入发行包。

需要临时安装时执行 `cargo xtask fixtures --test-sign`。命令仅为刚生成的两个测试包分别创建一次性测试签名，校验后清理工作目录，在系统临时目录下保留两个测试 APK 并打印路径。它不接收外部 APK、密码或密钥，不能用于签署工作台或迁出更新。不要把测试键盘装到日常设备。

在隔离的空白虚拟机中启用 `io.github.mcbsmartboy.mcbtodo.imefixture/.TestIme`，在工作台的新增工作输入框依次点「预编辑+」和「确认+」。应只得到一份「安卓排程验证🙂」。切换横竖屏、暂停并恢复，保存后杀进程，冷启动后再核对。键盘仅向 `io.github.mcbsmartboy.mcbtodo` 的非密码文本框提交固定文字，不接收任意输入。测试完毕后销毁这台一次性虚拟机。
