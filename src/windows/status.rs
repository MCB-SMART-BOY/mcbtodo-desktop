//! Process-wide menu commands stay on the GPUI event loop. The backend sees
//! neither a window title nor any client, workspace, or conversation state.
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
    let desktop = cx.default_global::<Desktop>();
    if desktop.tray.is_some() {
        return;
    }
    let (tray, events) = Tray::new();
    desktop.tray = Some(tray);
    cx.spawn(async move |cx| {
        while let Ok(event) = events.recv().await {
            cx.update(|cx| handle(event, cx));
        }
        cx.update(|cx| handle(Event::Available(false), cx));
    })
    .detach();
}

fn handle(event: Event, cx: &mut App) {
    let desktop = cx.global_mut::<Desktop>();
    match event {
        Event::Available(true) => return,
        Event::Available(false) if desktop.hidden.is_empty() => return,
        // A queued click can outlive its host. Never strand an editor.
        Event::Hide if !desktop.tray.as_ref().is_some_and(Tray::available) => return,
        _ => {}
    }
    let restore = std::mem::take(&mut desktop.hidden);
    let mut windows = cx.windows();
    if event == Event::Hide {
        let desktop = cx.global_mut::<Desktop>();
        desktop.hidden.extend(windows.iter().map(|w| w.window_id()));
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
