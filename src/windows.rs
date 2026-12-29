//! A single event loop hosts multiple independent views over one client service.
#[cfg(not(target_os = "android"))]
use anyhow::Result;
use gpui_kit::{App, AppContext as _, Context, Render, Window, WindowOptions};
#[cfg(not(target_os = "android"))]
use gpui_kit::{WindowBounds, px, size};
#[cfg(target_os = "linux")]
use std::sync::{Arc, LazyLock};
#[cfg(not(target_os = "android"))]
use std::{cell::Cell, rc::Rc};

#[cfg(not(target_os = "android"))]
mod status;

pub(crate) fn guard_close(
    window: &Window,
    cx: &mut App,
    check: impl Fn(&mut Window, &mut App) -> bool + 'static,
) {
    #[cfg(not(target_os = "android"))]
    let check = {
        let check = Rc::new(check);
        status::guard(window, cx, check.clone());
        move |w: &mut Window, cx: &mut App| check(w, cx)
    };
    window.on_window_should_close(cx, check);
}

#[cfg(target_os = "linux")]
static WINDOW_ICON: LazyLock<Arc<image::RgbaImage>> = LazyLock::new(|| {
    let icon =
        image::load_from_memory_with_format(crate::components::APP_ICON, image::ImageFormat::Png)
            .expect("embedded mcbtodo window icon");
    Arc::new(icon.into_rgba8())
});

// GPUI may close the source window before a newly requested one is ready.
// Keep this count on the event loop only. SDK service handles stay on Desk.
#[derive(Default)]
struct Opening(usize);
impl gpui_kit::Global for Opening {}

impl Opening {
    fn finished(&self, visible: usize) -> bool {
        visible == 0 && self.0 == 0
    }
}

fn quit_if_idle(cx: &mut App) {
    if cx.global::<Opening>().finished(cx.windows().len()) {
        cx.quit();
    }
}

pub(crate) fn open<V: Render>(
    cx: &mut App,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    failed: impl FnOnce(anyhow::Error, &mut App) + 'static,
) {
    // The Android backend currently hands every open request the same surface.
    // Do not overwrite the original window's callbacks and input handler.
    #[cfg(target_os = "android")]
    if !cx.windows().is_empty() || cx.default_global::<Opening>().0 != 0 {
        failed(
            anyhow::anyhow!(
                "Android 目前只支持应用内的本机工作区。查看同一工作区的其他内容，请使用「新建独立视图」。"
            ),
            cx,
        );
        return;
    }
    #[cfg(not(target_os = "android"))]
    let bounds = WindowBounds::centered(None, size(px(1200.), px(780.)), cx);
    cx.default_global::<Opening>().0 += 1;
    let opening = cx.open_window(
        WindowOptions {
            #[cfg(not(target_os = "android"))]
            window_bounds: Some(bounds),
            #[cfg(not(target_os = "android"))]
            window_min_size: Some(size(px(480.), px(380.))),
            // Match distro/mcbtodo.desktop on Wayland and provide pixels for X11.
            #[cfg(target_os = "linux")]
            app_id: Some("mcbtodo".into()),
            #[cfg(target_os = "linux")]
            icon: Some(Arc::clone(&WINDOW_ICON)),
            ..Default::default()
        },
        move |window, cx| {
            crate::appearance::observe(window, cx);
            let view = cx.new(|cx| build(window, cx));
            cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
        },
    );
    // Keep the pending window alive even if the originating view closes.
    cx.spawn(async move |cx| {
        let result = opening.await;
        cx.update(|cx| {
            cx.global_mut::<Opening>().0 -= 1;
            #[cfg(not(target_os = "android"))]
            if result.is_ok() {
                status::start(cx);
            }
            if let Err(error) = result {
                failed(error, cx);
                #[cfg(target_os = "android")]
                return; // Keep the Activity alive to show the startup error.
            }
            quit_if_idle(cx);
        });
    })
    .detach();
}

/// Every native host mounts its first view through the same path. Bind once
/// per application, independently of how many workbenches it later creates.
pub(crate) fn mount<V: Render>(
    cx: &mut App,
    bind: fn(&mut App),
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
    failed: impl FnOnce(anyhow::Error, &mut App) + 'static,
) {
    gpui_kit::init(cx);
    bind(cx);
    cx.on_window_closed(|cx, _id| {
        #[cfg(not(target_os = "android"))]
        status::closed(_id, cx);
        quit_if_idle(cx);
    })
    .detach();
    open(cx, build, failed);
}

#[cfg(not(target_os = "android"))]
pub(crate) fn launch<V: Render>(
    bind: fn(&mut App),
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V + 'static,
) -> Result<()> {
    let failure = Rc::new(Cell::new(None));
    let first_window = failure.clone();
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            mount(cx, bind, build, move |error, _| {
                first_window.set(Some(error.context("failed to open the mcbtodo window")));
            });
        });
    failure.take().map_or(Ok(()), Err)
}

#[test]
fn exit_only_after_last_window_and_outstanding_openings_finish() {
    assert!(!Opening(1).finished(0));
    assert!(!Opening(0).finished(1));
    assert!(Opening(0).finished(0));
}
