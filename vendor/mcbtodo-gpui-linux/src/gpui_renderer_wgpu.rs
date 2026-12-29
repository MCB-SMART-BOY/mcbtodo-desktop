// Modified for mcbtodo to join the Linux platform, modal renderer and GPUI Kit components.
#![cfg(target_os = "linux")]

extern crate self as gpui_renderer_wgpu;
mod linux;

pub use ::gpui::*;
pub use gpui_base as base;
pub use gpui_component as component;
pub use gpui_component::init;
pub use gpui_kit_assets as assets;

pub fn application() -> ::gpui::Application {
    ::gpui::Application::with_platform(linux::current_platform(false))
}

mod cosmic_text_system;
mod wgpu_atlas;
mod wgpu_context;
mod wgpu_renderer;

pub use cosmic_text_system::*;
pub use wgpu;
pub use wgpu_atlas::*;
pub use wgpu_context::*;
#[cfg(all(
    not(target_family = "wasm"),
    any(test, feature = "bench-support", feature = "test-support")
))]
pub use wgpu_renderer::WgpuHeadlessRenderer;
pub use wgpu_renderer::{GpuContext, WgpuRenderer, WgpuSurfaceConfig};

// mcbtodo: same-frame modal compositor.
mod modal;
pub use modal::modal_boundary;
