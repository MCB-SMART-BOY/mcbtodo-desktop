# 参与 mcbtodo Desktop

只想运行程序，可以直接[下载](docs/install.md)。本文面向排查和修改桌面端的读者。使用最新 Rust stable、Cargo 和原生工具链。仓库使用 [stable 通道](rust-toolchain.toml)，没有固定编译器版本。

## 只构建桌面

Linux 从空的父目录开始。需要 Git、C/C++ 工具链、pkg-config、X11、Wayland、字体和 Vulkan 开发库。Ubuntu 的包名见 [CI 的 Prepare native Rust and Linux dependencies](.github/workflows/ci.yml)。Windows 使用 MSVC 工具链。Mac 请用 Apple Silicon、macOS 27 和 Xcode 27，在构建终端中运行 `export MACOSX_DEPLOYMENT_TARGET=27.0`，详见[原生发行](docs/xtask.md#原生发行)。下面使用 Bash，默认未设置 CARGO_TARGET_DIR。

```bash
git clone https://github.com/MCB-SMART-BOY/mcbtodo-desktop.git
cd mcbtodo-desktop
cargo metadata --locked --format-version 1 > /dev/null
cargo build --locked --bin mcbtodo-desktop
target/debug/mcbtodo-desktop --build-info
```

默认桌面工作区使用 crates.io 的 SDK。第一次构建需要下载依赖。输出应包含桌面版本、SDK 版本和[配套契约](docs/install.md#先核对配套)。如果构建成功但工作台无法启动，先确认**核心**的位置。构建桌面不会同时生成 `mcbtodo`。

在 Linux 上将配套核心解压至一个空目录。下面假定解压后的 `usr` 在桌面仓库旁的 `runtime` 目录下。若已安装到系统目录，可直接用 `core=/usr/bin/mcbtodo`。继续留在仓库根目录。

```bash
runtime=$(cd ../runtime/usr/bin && pwd) && core="$runtime/mcbtodo"
desktop="$PWD/target/debug/mcbtodo-desktop"
"$core" --build-info
"$desktop" --build-info
```

在两个终端中都设好 `core` 和 `desktop` 的绝对路径并核对版本。**只在第一个终端[建一次影展库](docs/first-work.md#linux-和-macos-在新目录建库)**，保留前台服务。在[第二个终端](docs/first-work.md#linux-在第二个终端打开桌面)只恢复刚才打印的目录、核对工作编号并打开桌面。检验试放从等待到解锁再到等待，别用日常工作区。

## 运行检查

在桌面仓库根目录执行。两个 Cargo 工作区各自有锁。工具别名见 [.cargo/config.toml](.cargo/config.toml)。

```bash
cargo fmt --all --check
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
cargo fmt --manifest-path xtask/Cargo.toml --check
cargo test --locked --manifest-path xtask/Cargo.toml
cargo clippy --locked --manifest-path xtask/Cargo.toml --all-targets -- -D warnings
```

Linux 再运行 `cargo xtask check-sdk`，核对注册表依赖和第三方声明。运行 `cargo xtask gui --runtime-dir "$(dirname "$core")"` 前，先看[窗口复测所需的宿主条件](docs/xtask.md#linux-窗口复测)。GUI 会启动合成数据的独立 X 服务，额外的原生模型、计时和邮件测试分别有自己的前提。默认单测通过不代表这三项也跑过。

## 改动涉及两仓时

需要改 SDK 或构建手机版，才在桌面仓库同级放置配套核心源码。以下从桌面仓库根目录开始，要求 `../mcbtodo` 尚不存在。标签用于重现这一版。联调新代码时，在独立检出中使用相互匹配的提交。

```bash
git clone --branch v0.12.0 https://github.com/MCB-SMART-BOY/mcbtodo.git ../mcbtodo
cargo build --locked --manifest-path ../mcbtodo/Cargo.toml -p mcbtodo
cargo xtask local-sdk ../mcbtodo/crates/client --test
cargo xtask check-pair ../mcbtodo/crates/client target/local-sdk/debug/mcbtodo-desktop ../mcbtodo/target/debug/mcbtodo
```

如果设置过编译输出目录，用构建日志里给出的实际路径。不要手改主清单或锁来代替[本地 SDK 联调](docs/xtask.md#本地-sdk-联调)。Android 另需[构建工具与双架构目标](android/BUILD.md)。共享界面在 [src/desk](src/desk)，系统窗口在 [src/windows.rs](src/windows.rs)，宿主接入在 [android/shell](android/shell)。[发行与安装检查](docs/xtask.md#公开安装包验收)使用已发布的原件。

## 反馈问题

在[桌面仓库](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/issues)报告窗口、快捷键、安装、APK 或文档问题。若用同版 CLI 在空库也能重现错误结果，请到[核心仓库](https://github.com/MCB-SMART-BOY/mcbtodo/issues)说明。附上系统、架构、程序版本、协议、工作区类型以及最少可复现步骤，说明期望结果和实际结果。

优先用影展练习复现。请勿贴登录票据、真实路径、邮件正文、会话材料、原始工作区或完整环境变量。截图也请先检查。提交修复时，附上会在旧版本失败的检查、实际跑过的命令和未测平台。
