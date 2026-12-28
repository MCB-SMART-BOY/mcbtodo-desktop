use super::{Bridge, Event, MENU, TITLE, pixels};
use ksni::{TrayMethods, menu::StandardItem};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// Keep registration and re-connection off the GPUI thread. Dropping the
// application task also withdraws the item without blocking the window loop.
pub(super) type Backend = Option<zruntime::Task<(), zruntime::Shared>>;

pub(super) fn start(bridge: Bridge) -> Backend {
    let rt = zruntime::SharedRuntime::current().ok()?;
    Some(rt.spawn("mcbtodo-notifier", serve(rt.clone(), Arc::new(bridge))))
}

struct Service(ksni::Handle<Item>);

impl Drop for Service {
    fn drop(&mut self) {
        drop(self.0.shutdown());
    }
}

async fn serve(rt: zruntime::SharedRuntime, bridge: Arc<Bridge>) {
    let Some(icon) = icon() else { return };
    loop {
        let item = Item {
            bridge: bridge.clone(),
            icon: icon.clone(),
            host: AtomicBool::new(true),
        };
        // ksni follows watcher and host changes. A daemon exit ends those
        // signal streams silently, so keep an independent bus lifetime watch.
        if let Ok(bus) = zbus::Connection::session().await
            && let Ok(handle) = item.assume_sni_available(true).spawn().await
        {
            let service = Service(handle);
            // Initial absence is reported during registration. tray_available
            // fires only on later transitions, so sample under the item lock.
            service
                .0
                .update(|item| item.bridge.availability(item.host.load(Ordering::Acquire)))
                .await;
            while !service.0.is_stopped() && !bus.is_closed() {
                let _ = rt.timeout(Duration::from_secs(5), bus.closed()).await;
            }
        }
        bridge.availability(false);
        rt.sleep(Duration::from_secs(2)).await;
    }
}

fn icon() -> Option<ksni::Icon> {
    let mut data = pixels(48)?.into_raw();
    // SNI a(iiay) uses network-order ARGB, including for little-endian hosts.
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.rotate_right(1);
    }
    Some(ksni::Icon {
        width: 48,
        height: 48,
        data,
    })
}

struct Item {
    bridge: Arc<Bridge>,
    icon: ksni::Icon,
    host: AtomicBool,
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "mcbtodo-desktop".into()
    }

    fn title(&self) -> String {
        TITLE.into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![self.icon.clone()]
    }

    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        self.bridge.post(Event::Show);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        MENU.into_iter()
            .map(|(_, label, event)| {
                StandardItem {
                    label: label.into(),
                    activate: Box::new(move |item: &mut Self, _| item.bridge.post(event)),
                    ..Default::default()
                }
                .into()
            })
            .collect()
    }

    fn tray_unavailable(&self, reason: ksni::Error) -> bool {
        self.host.store(false, Ordering::Release);
        self.bridge.availability(false);
        matches!(reason, ksni::Error::NoWatcher | ksni::Error::NoHost)
    }

    fn tray_available(&self) {
        self.host.store(true, Ordering::Release);
        self.bridge.availability(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[test]
    fn sni_activation_and_menu_only_request_window_actions() {
        let (tx, rx) = async_channel::unbounded();
        let bridge = Arc::new(Bridge {
            ready: Default::default(),
            tx,
        });
        let mut item = Item {
            bridge,
            icon: icon().unwrap(),
            host: AtomicBool::new(true),
        };
        let pixels = pixels(48).unwrap();
        for (rgba, argb) in pixels.pixels().zip(item.icon.data.as_chunks::<4>().0) {
            let [r, g, b, a] = rgba.0;
            assert_eq!(*argb, [a, r, g, b]);
        }
        assert_eq!(item.id(), "mcbtodo-desktop");
        assert_eq!(item.title(), "mcbtodo");
        item.activate(0, 0, None);
        assert_eq!(rx.try_recv(), Ok(Event::Show));
        let mut labels = Vec::new();
        for entry in item.menu() {
            let ksni::MenuItem::Standard(action) = entry else {
                panic!("expected an action")
            };
            labels.push(action.label);
            (action.activate)(&mut item, None);
        }
        assert_eq!(labels, ["显示窗口", "隐藏窗口", "退出"]);
        for event in [Event::Show, Event::Hide, Event::Quit] {
            assert_eq!(rx.try_recv(), Ok(event));
        }
        assert!(rx.is_empty());
    }

    #[test]
    fn a_watcher_without_a_host_must_not_allow_hiding() {
        let (tx, rx) = async_channel::unbounded();
        let bridge = Arc::new(Bridge {
            ready: Default::default(),
            tx,
        });
        let item = Item {
            bridge,
            icon: icon().unwrap(),
            host: AtomicBool::new(true),
        };
        assert!(item.tray_unavailable(ksni::Error::NoHost));
        assert!(!item.host.load(Ordering::Acquire));
        assert!(rx.is_empty());
        item.tray_available();
        item.tray_available();
        assert!(item.tray_unavailable(ksni::Error::NoWatcher));
        assert!(item.tray_unavailable(ksni::Error::NoHost));
        assert!(!item.bridge.ready.load(Ordering::Acquire));
        item.tray_available();
        for ready in [true, false, true] {
            assert_eq!(rx.try_recv(), Ok(Event::Available(ready)));
        }
        assert!(rx.is_empty());
    }
}
