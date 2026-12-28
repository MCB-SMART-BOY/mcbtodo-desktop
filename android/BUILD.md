# 构建 Android GPUI 工作台

[安装、更新和备份](README.md) · [主机与设备验收](TESTING.md) · [Android 发行页](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/android-v0.13.0)

工作台 0.13.0 使用核心 0.12.0、SDK 0.13.0 和 IPC 13。构建工具只生成未签名 APK。日常设备请安装从发行页核验过的签名文件。开发联调使用同级源码，复现正式包使用两仓同名标签和已发布的公开依赖。

## 准备环境

使用 Linux 主机、C/C++ 工具链和最新 Rust stable。主机工具、两个 Android 入口、工作区回归测试和配套宿主分别使用独立的 Cargo workspace 与锁。Linux x86_64 可用 SDK 管理器安装 Android SDK Platform 37、Build Tools 37.0.0 和 NDK r30。SDK 管理器与签名工具可使用主机 JDK。首次构建需取得锁定依赖。

```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"
sdkmanager "platforms;android-37.0" "build-tools;37.0.0" "ndk;30.0.16248370"
rustup update stable
rustup target add --toolchain stable aarch64-linux-android x86_64-linux-android
```

独立工具可设置 `ANDROID_NDK_HOME`、`BT`、`ANDROID_JAR`。Linux ARM64 主机还需要原生 Clang、LLVM、readelf、qemu-x86_64-static 和 `MCB_ANDROID_TOOLS`。目录应包含 NDK r30 的 `android-ndk-r30/toolchains/llvm/prebuilt/linux-x86_64/{sysroot,lib/clang/21}`、`ld.lld`、与 rustc 匹配的两份 `sysroot/lib/rustlib/<triple>/lib`、`tools/android-37.0` 下的构建工具及 android.jar、`x64/usr/lib` 下的 x86_64 动态加载器和配套库。ARM64 主机须显式指定 `MCB_ANDROID_TOOLS` 的绝对路径。`xtask` 在构建目录创建临时编译入口，使用宿主 PATH 中的 clang。x86_64 目标使用宿主 Clang 对应的内置头和 NDK 的 Android 运行时。

## 开发构建

把配套的 `mcbtodo` 和 `mcbtodo-desktop` 放在同级目录。核心使用已发布的 Meros 依赖时，这两个检出就够了。只有核心也使用本地路径时，才要在同级补齐 `meros` 和 `libmeros`。两个 Android 入口与私有宿主使用同一个本地 SDK。下面的命令用于 Desktop 根清单也引用同级 SDK 的开发树。

```bash
cd mcbtodo-desktop
cargo xtask check-shared-desktop --sdk ../mcbtodo/crates/client
cd android
cargo xtask build --check
cargo xtask build
```

若使用发行标签，请改用[注册表构建](#从已发布的-sdk-构建)。此时根清单使用已发布 SDK，而两个 Android 入口的开发补丁仍指向同级源码。直接执行普通 `build` 只能验证本地联调。

在 `android/` 运行 `cargo xtask` 查看命令。Desktop 根目录也可用 `cargo xtask android <命令与参数>`。普通 `build --check` 检查工具与输入文件。`native` 仅编译两种 ABI 的库。`build` 默认写入 `$CARGO_TARGET_DIR/mcbtodo-unsigned.apk`，未设置变量时使用 `android/target/`。可在命令末尾指定其他 APK 路径。工具运行 `cargo build --locked --release`，检查原生库的 ELF 架构、16 KiB 对齐、JNI、入口、版本、权限与 APK 对齐，打印 SHA-256。

## 从已发布的 SDK 构建

取 [Desktop](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/tree/android-v0.13.0) 与[核心](https://github.com/MCB-SMART-BOY/mcbtodo/tree/android-v0.13.0) 的 `android-v0.13.0` 标签，按 `mcbtodo-desktop` 和 `mcbtodo` 放在同级目录。逐一核对发行页 `provenance-android.json` 中的源码提交。使用独立的 Cargo 环境，排除外部路径补丁、源替换和镜像。Desktop 根锁应指向确切的 crates.io SDK。若该依赖仍是开发路径，工具会在创建暂存目录前停止。

建议将配对源码与 Cargo 缓存放在独立构建环境的固定路径下。Rust 和 C/C++ 库可能把构建路径写入诊断信息。必要时用 Rust 的 `--remap-path-prefix` 和编译器的 `-ffile-prefix-map` 映射本机目录。发布前解包检查每个成员，排除个人目录、私有测试内容和调试入口。

在两仓的父目录执行，最后两条命令各自需要全新目录。

```bash
cd mcbtodo-desktop/android
cargo xtask registry-release --check ../../android-preflight
cargo xtask registry-release ../../android-release
```

1. 两条命令都检查七份输入锁，分别对应 Desktop、Android 工具、shell、gpui-test、history-tests、android-owner 和 native。将必要源码复制到指定目录，保留私有宿主的路径依赖，移除公开包的本地路径和 Android 入口的 SDK 开发补丁。Android 入口已注明的 SDK 版本必须与 Desktop 根清单完全相同。只有暂存副本的锁会补入注册表来源和摘要。
2. 对后五个工程分别按 ARM64、x86_64 用锁重新解析，逐一比对公开包的版本、来源和各份锁中的校验和，核对 `meros-dag` 与 Desktop 根锁身份一致。两个入口都必须使用唯一的九个公开 mcbtodo 包、同一份 Desktop、六项 SDK 功能和工作台的默认功能。
3. `--check` 在暂存目录继续做工具预检。完整命令在该目录用已核对的依赖构建，输出 `android-release/mcbtodo-unsigned.apk`。保存两个源码提交、暂存锁、构建环境版本和文件摘要。构建过程不读取签名材料。正式签名由维护者在构建外单独完成。

## 签名后核对

从同一发行页下载 APK、`provenance-android.json` 和 `SHA256SUMS-android`。将 SDK Build Tools 加入 PATH，在三份文件所在目录运行。

```bash
apk=mcbtodo-android-0.13.0.apk
sha256sum -c SHA256SUMS-android
apksigner verify --verbose --print-certs "$apk"
aapt2 dump badging "$apk"
zipalign -c -P 16 4 "$apk"
```

- 应只有一个签名者，APK 签名方案 v2 通过，签名证书 SHA-256 为 `7c42cc2b276e001133a710b4742d1901f5a9aa4fba2fd083fe21de22df26b278`。证书指纹与 APK 文件摘要要分别核对。
- 正式包名为 `io.github.mcbsmartboy.mcbtodo`，版本名 0.13.0，版本码 6。最低 API 26，目标 API 37。一个 APK 同时包含 arm64-v8a 和 x86_64。唯一启动入口为 `dev.gpui.mobile.GpuiActivity`，只声明通知权限。
- 任一项不符就停止。发布前还需在[隔离设备](TESTING.md#隔离设备)验证更新、输入、回执和恢复。历史迁出工具与测试包不得混入正式制品。完整源码的 `build --lab-export` 只用于原实验签名的迁出工具，正式暂存目录不含 Lab 清单。

## 工作台和平台范围

`shell/` 与 `gpui-test/` 都从 `../..` 引用同一个 Desktop 包。Android Activity 提供窗口、表面、触摸、按键、输入法和应用私有目录。配套核心的 `apps/android-owner` 在进程内持有 SQLite 工作区，SDK 与工作台共用业务操作和回执。唯一的前台组件是 `dev.gpui.mobile.GpuiActivity`。首次打开时由 Rust 通过 `apps/android/native` 检查本机工作区，只有状态明确、已确认导入或明确选择新建后才启动工作台。从最近任务或旧通知恢复冷进程也要通过检查。

Android 支持离线本地工作。查看已授权的任务中心记录不代表设备可以启动外部 Agent、MCP 服务或 Worker。此 APK 不使用远程替代服务，不声明网络与共享存储权限。外部工作区、Markdown 文件夹、多个独立系统窗口和完整团队身份管理仍以 Linux 客户端为准。

## 平台回调

`cargo xtask` 调用配套仓的 `apps/android/native/platform-dex` 生成一份最小 `classes.dex`。它只声明平台子类、透传父构造器的构造方法和 native 回调。构建和运行都不需要应用自有 Java 源码、Gradle、预制 DEX 或动态代码加载。正式应用使用 5 个类和 20 个回调，Lab 只用一个 Activity 和两个回调。原生入口在首次事件循环之前显式注册回调。IME 和无障碍桥仅在完整工作台启用。AccessKit 使用不含注入器的适配器。

系统文件选择器区分工作区导入、备份、Lab 迁出和普通文件。普通文件单选与多选只接受系统临时授权的文档，将副本保存到应用私有缓存，保留扩展名并清理路径分隔符。每次选择合计最多 256 MiB，进程下次冷启动时清理专属暂存目录。可通过独立测试包的 F6 和 F4 验证。头像与登录文件入口仅在启用 `team` 的 Linux 客户端开放。工作台的 Markdown 和文本导出走独立的新建、保存和回读流程。应用在打开输出流后、写入正文前再次检查当前修订和读取权限。复核未通过时不会写入正文，系统可能已创建空文件。无法核验或回读不符时请保留原文。不会将 URI 当成普通路径。文件选择中途丢失进程时，只有带匹配恢复状态的首次导入可以重新核对。写出需要重新选择目标。
