# GPUI Mobile

Mobile platform layer for [GPUI](https://github.com/zed-industries/zed) — run Rust UI apps natively on **iOS** and **Android**.

[![Build & Test](https://github.com/itsbalamurali/gpui-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/itsbalamurali/gpui-mobile/actions/workflows/ci.yml)

## Overview

Implements the `gpui::Platform` trait for mobile targets, following the same architecture as Zed's desktop platform crates. It builds on the official [`gpui`](https://crates.io/crates/gpui) 0.3.0 and `gpui_renderer_wgpu` 0.3.0 crates from crates.io.

| Platform | Renderer | Text |
|----------|----------|------|
| **iOS** | Metal via wgpu | CoreText |
| **Android** | Vulkan/GL via wgpu | cosmic-text + swash |

**Highlights:** GPU-accelerated rendering, touch input with momentum scrolling, keyboard support, safe area insets, dark mode, and emoji rendering.

## Embedded Android target

This copy is adapted for the mcbtodo workbench. Follow [the Android build and test guide](../BUILD.md) in the parent workspace. The application uses the same GPUI tree as Desktop, a process-lived render thread and Android NativeActivity lifecycle events.

The Rust host registers build-time platform callbacks before entering the event loop. It connects an EditText proxy to the GPUI text handler, a virtual AccessKit provider to Android accessibility services, and the system file picker to asynchronous file prompts. Only the clipboard package is enabled for this Android target. Optional upstream packages requiring additional helper classes are excluded. The workbench and the Lab migration application retain separate Android identities.

## License

Licensed under any one of:

- [GPL-3.0-or-later](LICENSE-GPL)
- [AGPL-3.0-or-later](LICENSE-AGPL)
- [Apache-2.0](LICENSE-APACHE)

## Acknowledgements

[Zed Industries](https://github.com/zed-industries/zed) (GPUI framework) · [wgpu](https://wgpu.rs/) · [cosmic-text](https://github.com/pop-os/cosmic-text) · [swash](https://github.com/dfrg/swash) · [Google Noto Fonts](https://github.com/googlefonts/noto-emoji)
