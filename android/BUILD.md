# 构建 Android GPUI 工作台

[在手机上安装或更新](README.md) · [核对已下载的 APK](#签名后核对) · [修改共享界面](#开发构建) · [按正式版本构建](#从已发布的-sdk-构建) · [运行回归测试](TESTING.md)

0.17.0 的 Android 工作台与桌面端使用同一份 GPUI 界面源码。构建工具生成未签名 APK。日常安装请到 [Desktop 0.17.0 发行页](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.17.0)顶部下载 Android 正式签名件。

## 签名后核对

在同一目录保存 [APK](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/mcbtodo-android-0.17.0.apk)、[来源证明](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/provenance-android.json)和[独立校验表 SHA256SUMS-android](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/SHA256SUMS-android)。在 Linux 上执行第一条命令应看到两个文件均为 `OK`。若有 JDK 和 Android SDK Build Tools，将工具目录加入 PATH，继续核对应用身份和签名。

```bash
sha256sum -c SHA256SUMS-android
apk=mcbtodo-android-0.17.0.apk
apksigner verify --verbose --print-certs "$apk"
aapt2 dump badging "$apk"
zipalign -c -P 16 4 "$apk"
```

| 检查项 | 0.17.0 要求 |
| --- | --- |
| APK 文件 SHA-256 | 必须与发行页附件摘要和 `SHA256SUMS-android` 中同名行一致 |
| 唯一签名者证书 SHA-256 | `7c42cc2b276e001133a710b4742d1901f5a9aa4fba2fd083fe21de22df26b278`，和 0.15.0、0.14.0、0.13.0 相同，v2 和 v3 都应通过 |
| 包名与版本 | `io.github.mcbsmartboy.mcbtodo`，版本名 0.17.0，版本码 10 |
| 设备与入口 | 最低 API 26，目标 API 37，arm64-v8a 和 x86_64，启动入口 `dev.gpui.mobile.GpuiActivity` |
| 权限与对齐 | 只声明通知权限，APK 与两个原生库须通过 16 KiB 对齐检查 |

文件摘要核对下载内容，证书指纹核对签名者。任一项不符请停止安装，保留原工作区。旧版迁出工具、实验包和测试键盘各有独立用途，请勿用它们替换正式应用。

复验 [0.15.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.15.0) 时使用版本码 8 的 APK，其 SHA-256 为 `207f2a2311c9f149a81b75a5439a1cb696d4c6e9d7ddc13f2d0c3e48e9fb7eca`。

复验 [0.14.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.14.0) 时使用该页版本码 7 的 APK、Android 校验表和来源证明。

复验 [0.13.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/tag/v0.13.0) 时，选对应版本的 APK 和校验表。旧版版本码为 6，APK 的 SHA-256 是 `48faddab8d9f4c21667c33270262dec026a8e1191729d2b712e1a88f2da883d8`。

## 准备环境

以下步骤面向开发者。使用 Linux、C/C++ 工具链和最新 Rust stable。主机工具、Android 入口、配套宿主和工作区回归测试分别有自己的 Cargo workspace 和锁文件。首次构建需要取得锁定依赖。

在 Linux x86_64 主机安装 JDK、Android SDK 命令行工具，按实际目录设置 `ANDROID_HOME`。SDK 管理器中选择 Android SDK Platform 37、Build Tools 37.0.0 和 NDK r30。已经安装时可直接核对路径。

```bash
export ANDROID_HOME="$HOME/Android/Sdk"
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/build-tools/37.0.0:$PATH"
sdkmanager "platforms;android-37.0" "build-tools;37.0.0" "ndk;30.0.16248370"
rustup update stable
rustup target add --toolchain stable aarch64-linux-android x86_64-linux-android
```

分开安装的工具可用 `ANDROID_NDK_HOME`、`BT`、`ANDROID_JAR` 指定。工具查找规则见 [toolchain.rs](xtask/src/toolchain.rs)。在 Linux ARM64 主机还要准备原生 Clang、LLVM、readelf、qemu-x86_64-static，并设置绝对路径 `MCB_ANDROID_TOOLS`。该目录包含下列文件。

| 相对路径 | 用途 |
| --- | --- |
| `android-ndk-r30/toolchains/llvm/prebuilt/linux-x86_64/` | NDK 的 `sysroot` 和 `lib/clang/21` |
| `ld.lld`、`sysroot/lib/rustlib/<triple>/lib` | 宿主链接器和与当前 stable 匹配的两个 Android 目标标准库 |
| `tools/android-37.0/` | 构建工具和 `android.jar` |
| `x64/usr/lib/` | 执行 x86_64 工具所需的动态加载器和库 |

ARM64 主机的 xtask 会在构建目录创建临时编译入口，调用 PATH 中的 clang。构建 x86_64 目标时使用宿主 Clang 的内置头文件和 NDK 的 Android 运行时。

## 开发构建

把 `mcbtodo-desktop` 和 `mcbtodo` 放在同一父目录。查看或修改本版代码可从下方[同名标签](#从已发布的-sdk-构建)开始。开发时 Desktop 根清单使用公开 SDK，Android 的 shell 和 gpui-test 通过开发补丁使用同级 SDK，这样可以同时调试手机界面与配套宿主。

从两个仓库的父目录执行。前两项检查不生成 APK。

```bash
cd mcbtodo-desktop
cargo xtask check-shared-desktop --sdk ../mcbtodo/crates/client
cd android
cargo xtask build --check
cargo xtask build
```

- `check-shared-desktop` 检查两个 Android 入口是否都指向当前 Desktop，并核对 SDK 来源、版本、特性和 DAG 依赖。0.17.0 配对应返回 `{"version":"0.17.0","sdk":"0.17.0"}`。保留 `--sdk`，否则会要求两入口也使用注册表来源。
- `build --check` 检查工具和输入。`build` 使用 `cargo build --locked --release` 生成两种 ABI 的库，检查 ELF 架构、16 KiB 对齐、JNI、入口、版本、权限和 APK 对齐，输出 SHA-256。默认文件为 `android/target/mcbtodo-unsigned.apk`，设置 `CARGO_TARGET_DIR` 后在该目录下。也可在 `build` 后指定新的 APK 路径。
- 在 `android/` 执行 `cargo xtask` 列出命令，`cargo xtask native` 仅编译两种 ABI 的库。Desktop 根目录也可用 `cargo xtask android --help`，转发命令的相对路径以 `android/` 为准。

## 从已发布的 SDK 构建

[Android 0.17.0 来源证明](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.17.0/provenance-android.json)记录两个 `android-v0.17.0` 标签的提交、暂存锁和公开包摘要。应用和 SDK 都为 0.17.0，配套核心为 0.12.4，IPC 为 13。用标签检出后，对照来源证明核实两边完整提交号。

下表只用于[复验 Android 0.13.0](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases/download/v0.13.0/provenance-android.json)。其桌面标签 `v0.13.0` 另含安装包测试配对和文档，不能拿来替换 Android 来源。

| 同级目录 | 0.13.0 源码 | 用途 |
| --- | --- | --- |
| [mcbtodo-desktop](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/tree/android-v0.13.0) | `7524be513113f1d71507c4844dd6b8876c13b3b0` | 共享工作台、Android 宿主和打包工具 0.13.0 |
| [mcbtodo](https://github.com/MCB-SMART-BOY/mcbtodo/tree/android-v0.13.0) | `2911f187bbdde840cf02b155c7966bff97a5bd40` | 核心 0.12.0、客户端 SDK 0.13.0、IPC 13 |

要复建 0.17.0，在空目录执行以下命令。分别核对 `rev-parse` 的结果。

```bash
git clone --branch android-v0.17.0 --single-branch https://github.com/MCB-SMART-BOY/mcbtodo.git
git clone --branch android-v0.17.0 --single-branch https://github.com/MCB-SMART-BOY/mcbtodo-desktop.git
git -C mcbtodo rev-parse HEAD
git -C mcbtodo-desktop rev-parse HEAD
```

保持两个检出干净。使用独立的 Cargo 环境，排除额外路径补丁、源替换和镜像。从两个仓库的父目录执行，两个输出目录都应尚未创建。

```bash
cd mcbtodo-desktop/android
cargo xtask registry-release --check ../../android-preflight
cargo xtask registry-release ../../android-release
```

1. 两条命令均检查七份锁，分别来自 Desktop、Android 工具、shell、gpui-test、history-tests、android-owner 和 native。工具把必要源码复制到新目录，保留私有宿主的路径依赖，移除公开包的本地路径和 SDK 开发补丁。仅暂存副本的清单与锁会调整。根清单仍引用开发路径时，工具会在暂存前停止。
2. 对后五个工程分别按 ARM64、x86_64 用锁解析，逐项核对公开包版本、来源和校验和。两个入口均须使用同一份 Desktop、九个公开 mcbtodo 包各一份、相同 SDK 特性及工作台默认功能。`meros-dag` 也必须与根锁一致。
3. `--check` 在暂存目录做工具预检。完整命令在已核对的暂存目录构建，输出两仓父目录下的 `android-release/mcbtodo-unsigned.apk`。保存源码提交、暂存锁、工具版本和摘要。构建不读取签名材料，正式签名另行完成。

### 发布 Android 安装包

把同批正式签名 APK、`SHA256SUMS-android` 和 `provenance-android.json` 一起放到 Desktop 同版发行页。核心仓的设备检查使用同仓临时草稿里的原件。先核对资产 ID 与 SHA-256，验收后只把同一批文件公开到 Desktop，保留原始来源记录和桌面端校验表。上传后从公开链接取回三件，按[签名后核对](#签名后核对)复验。旧版 0.13.0 仍保留[核心仓首次发布的原件](https://github.com/MCB-SMART-BOY/mcbtodo/releases/tag/android-v0.13.0)。

### 怎样比对复建结果

0.13.0 使用同一批解压后的依赖、相同工具和路径，从空编译目录完整重编得到相同的未签名 APK。重新解压依赖会改变 `gpui-kit-assets` 中图标的文件创建时刻。`rust-embed` 将这些时刻写入库，实测 107 个 SVG 的时间字段和两库 GNU build ID 随之变化。跨环境复核时先逐项比对来源证明、锁、依赖和 APK 内容。安装前按[签名后核对](#签名后核对)检查公开文件。

Rust 和 C/C++ 可能把构建目录写入诊断信息。使用独立、固定的源码和 Cargo 缓存路径，必要时用 `--remap-path-prefix` 和 `-ffile-prefix-map` 映射本机目录。解包核对每个成员，排除个人目录、私有测试内容和调试入口。发布前在[隔离设备](TESTING.md#隔离设备)验证更新、输入、回执和恢复。

## 工作台和平台范围

桌面端的 [run_desk](../src/lib.rs) 与 Android [视图容器](../src/desk/views.rs) 都通过 `Workbench::initial` 创建工作台。手机的 [shell](shell/Cargo.toml) 与 [gpui-test](gpui-test/Cargo.toml) 直接依赖仓库根目录的 `mcbtodo-desktop`。要调整日程、工作项和计划审阅，先查看[共用界面](../src/desk/ui.rs)。涉及触摸、软键盘、系统栏和旋转时，再看 [Android 入口](shell/src/lib.rs)和 [GPUI 移动适配](gpui-mobile/README.md)。

Android Activity 提供窗口、绘图表面、按键、输入法和应用私有目录。配套核心的 `apps/android-owner` 在进程内持有 SQLite 工作区。Rust 入口先通过 `apps/android/native` 检查本机工作区。已有工作区可安全打开、确认导入或明确选择新建后，才启动工作台。从最近任务或旧通知恢复冷进程也会执行该检查。

手机支持离线本机工作区，在同一屏幕切换多个视图。查看授权范围内的任务记录不需要在手机启动外部程序。外部 Agent、MCP 服务、Worker、外部工作区和 Markdown 文件夹请使用 Linux 上相应的入口。

## 平台回调

`cargo xtask` 调用配套仓的 `apps/android/native/platform-dex` 生成最小 `classes.dex`，声明平台子类、透传父构造器的构造方法和 native 回调。正式应用使用 5 个类和 20 个回调，原生入口在首次事件循环之前显式注册。构建与运行均无需应用自有 Java 源码、Gradle、预制 DEX 或动态代码加载。IME 和无障碍桥只在完整工作台启用，AccessKit 使用不含注入器的适配器。

系统文件选择器区分工作区导入、备份、旧版迁出和普通文件。普通文件单选或多选只接受临时授权，将副本保存到应用私有缓存，清理路径分隔符并保留扩展名。每次选择合计最多 256 MiB，进程下次冷启动时清理专属暂存目录。验证步骤见[文件与通知回归](TESTING.md#验证普通文件和通知回归)。

导出 Markdown 或文本会重新检查修订和读取权限，先打开输出流，再在首字节写出前复核。复核失败可能留下空文件，源文档保留。URI 不作为普通路径使用。文件选择期间进程中断时，只有带匹配恢复状态的首次导入可以重新核对，写出须重新选目标。

完整源码的 `build --lab-export` 只用于历史实验版的迁出工具，使用独立的 Activity 和两个回调。正式暂存目录不含 Lab 清单。
