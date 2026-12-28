use super::{Bridge, MENU, TITLE, pixels};
use std::{cell::RefCell, rc::Rc, sync::Arc};
use tray_icon::{
    TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuEventHandler, MenuItem},
};

pub(super) type Backend = Rc<Icon>;

pub(super) struct Icon {
    bridge: Bridge,
    tray: RefCell<Option<TrayIcon>>,
    previous: Option<MenuEventHandler>,
    #[cfg(target_os = "windows")]
    failed_since: std::cell::Cell<Option<std::time::Instant>>,
}

pub(super) fn start(_: &str, bridge: Bridge) -> Backend {
    let tx = bridge.tx.clone();
    let previous = MenuEvent::set_event_handler(Some(Arc::new(move |selection| {
        for (id, _, event) in MENU {
            if id == selection.id.0 {
                let _ = tx.try_send(event);
                break;
            }
        }
    })));
    // Install before building the single application icon. Otherwise even
    // mouse motion is buffered by the crate's default unbounded queue.
    #[cfg(target_os = "windows")]
    {
        use tray_icon::{MouseButton, MouseButtonState};
        let tx = bridge.tx.downgrade();
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
                && let Some(tx) = tx.upgrade()
            {
                let _ = tx.try_send(super::Event::Show);
            }
        }));
    }
    #[cfg(target_os = "macos")]
    TrayIconEvent::set_event_handler(Some(|_| {}));

    let icon = Rc::new(Icon {
        bridge,
        tray: RefCell::new(None),
        previous,
        #[cfg(target_os = "windows")]
        failed_since: Default::default(),
    });
    icon.check();
    icon
}

impl Icon {
    pub(super) fn check(&self) {
        let mut tray = self.tray.borrow_mut();
        if tray.is_none() {
            *tray = create();
        }
        let ready = tray.as_ref().is_some_and(registered);
        self.bridge.availability(ready);
        // Normally the hidden tool window handles TaskbarCreated. Recover
        // even if Explorer lost the broadcast or rejected the new NIM_ADD.
        #[cfg(target_os = "windows")]
        if ready {
            self.failed_since.set(None);
        } else {
            let since = self
                .failed_since
                .get()
                .unwrap_or_else(std::time::Instant::now);
            if since.elapsed().as_secs() >= 10 {
                tray.take();
                self.failed_since.set(None);
            } else {
                self.failed_since.set(Some(since));
            }
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        MenuEvent::set_event_handler(self.previous.take());
    }
}

fn create() -> Option<TrayIcon> {
    let image = pixels(32)?;
    let icon = tray_icon::Icon::from_rgba(image.into_raw(), 32, 32).ok()?;
    let menu = Menu::new();
    for (id, label, _) in MENU {
        menu.append(&MenuItem::with_id(id, label, true, None))
            .ok()?;
    }
    TrayIconBuilder::new()
        .with_icon(icon)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(cfg!(target_os = "macos"))
        .with_menu_on_right_click(true)
        .with_tooltip(TITLE)
        .build()
        .ok()
}

#[cfg(target_os = "windows")]
fn registered(icon: &TrayIcon) -> bool {
    // Explorer can be absent at NIM_ADD. Keep the HWND alive for the crate's
    // TaskbarCreated handler. Overflow icons don't always have a rectangle.
    icon.rect().is_some() || icon.set_tooltip(Some(TITLE)).is_ok()
}

#[cfg(target_os = "macos")]
fn registered(icon: &TrayIcon) -> bool {
    icon.ns_status_item().is_some_and(|item| item.isVisible())
}
