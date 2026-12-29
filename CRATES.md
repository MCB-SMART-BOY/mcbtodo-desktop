# mcbtodo Desktop

在周历上安排工作，在关系图里检查依赖，在工作台里核对交付物。已有工作区请先[备份](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/main/docs/recovery.md)。

## 安装和启动

此版本支持 Linux 和 Windows 的 x86_64 与 ARM64。使用最新 Rust stable。Linux 需安装[开发库](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/main/CONTRIBUTING.md)，运行时需要可用的 Vulkan 驱动、字体和 X11 或 Wayland 图形会话。Windows 请使用 MSVC 工具链和 Windows SDK。

桌面负责显示和操作，配套核心提供本机服务。请在同一台电脑上安装两个程序。

```sh
cargo install --locked --version '=0.12.2' mcbtodo
cargo install --locked --version '=0.15.0' mcbtodo-desktop
mcbtodo --build-info
mcbtodo-desktop --build-info
mcbtodo-desktop --choose
```

两端应报告 IPC 13 和相同的工作区契约。若设置了 `MCB_RUNTIME_DIR`，请先核对该目录中的核心。Linux 编译时会自动获取配套的 `mcbtodo-gpui-linux 0.14.0` 窗口和渲染后端。Cargo 安装不会注册系统服务或添加应用菜单快捷方式。

[第一次安排工作](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/main/docs/first-work.md) · [工作台操作](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/blob/main/docs/gui-daily.md) · [系统安装包及 Android 应用](https://github.com/MCB-SMART-BOY/mcbtodo-desktop/releases)
