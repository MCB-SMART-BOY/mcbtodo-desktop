//! Process-wide menu commands stay on the GPUI event loop. The backend sees
//! neither a window title nor any client, workspace, or conversation state.
#[cfg(target_os = "linux")]
mod hyprland;

use crate::tray::{Event, Tray};
use gpui_kit::{App, Global, Window, WindowId};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

type Guard = Rc<dyn Fn(&mut Window, &mut App) -> bool>;

#[derive(Default)]
struct Desktop {
    tray: Option<Tray>,
    guards: HashMap<WindowId, Guard>,
    hidden: HashSet<WindowId>,
}
impl Global for Desktop {}

// Setup and login windows acquire a workbench after they open. Register the
// same check used by the native close button when the editor actually mounts.
pub(super) fn guard(window: &Window, cx: &mut App, check: Guard) {
    cx.default_global::<Desktop>()
        .guards
        .insert(window.window_handle().window_id(), check);
}

pub(super) fn closed(id: WindowId, cx: &mut App) {
    let desktop = cx.default_global::<Desktop>();
    desktop.guards.remove(&id);
    desktop.hidden.remove(&id);
}

pub(super) fn start(cx: &mut App) {
    let compositor = cx.compositor_name();
    let desktop = cx.default_global::<Desktop>();
    if desktop.tray.is_some() {
        return;
    }
    let (tray, events) = Tray::new(compositor);
    desktop.tray = Some(tray);
    #[cfg(target_os = "linux")]
    let parking = hyprland::Parking::current(compositor);
    #[cfg(target_os = "linux")]
    let minimize = parking.is_none();
    #[cfg(not(target_os = "linux"))]
    let minimize = true;
    cx.spawn(async move |cx| {
        loop {
            let request = events.recv().await;
            let event = request.as_ref().copied().unwrap_or(Event::Available(false));
            if cx.update(|cx| should_handle(event, cx)) {
                #[cfg(target_os = "linux")]
                if let Some(parking) = &parking {
                    use gpui_kit::AppContext as _;
                    let parking = parking.clone();
                    // Serialize moves with host loss and quit, never block GPUI.
                    cx.background_spawn(async move { parking.apply(event) })
                        .await;
                }
                cx.update(|cx| handle(event, minimize, cx));
            }
            if request.is_err() {
                break;
            }
        }
    })
    .detach();
}

fn should_handle(event: Event, cx: &App) -> bool {
    let desktop = cx.global::<Desktop>();
    match event {
        Event::Available(true) => false,
        Event::Available(false) => !desktop.hidden.is_empty(),
        Event::Hide => desktop.tray.as_ref().is_some_and(Tray::available),
        Event::Show | Event::Quit => true,
    }
}

fn handle(event: Event, minimize: bool, cx: &mut App) {
    let desktop = cx.global_mut::<Desktop>();
    let restore = std::mem::take(&mut desktop.hidden);
    let mut windows = cx.windows();
    if event == Event::Hide {
        let desktop = cx.global_mut::<Desktop>();
        desktop.hidden.extend(windows.iter().map(|w| w.window_id()));
        if !minimize {
            return;
        }
        #[cfg(target_os = "macos")]
        {
            cx.hide();
            return;
        }
    } else {
        if event == Event::Available(false) {
            windows.retain(|w| restore.contains(&w.window_id()));
        }
        #[cfg(target_os = "macos")]
        cx.activate(true);
    }
    for handle in windows {
        let _ = handle.update(cx, |_, w, cx| match event {
            // Preserve the ordinary desktop task switcher as a recovery path.
            Event::Hide => w.minimize_window(),
            Event::Quit => {
                let check = cx
                    .global::<Desktop>()
                    .guards
                    .get(&handle.window_id())
                    .cloned();
                if check.is_none_or(|can_close| can_close(w, cx)) {
                    w.remove_window();
                } else {
                    w.activate_window();
                }
            }
            _ => w.activate_window(),
        });
    }
}
