use super::{Bridge, Event, MENU, TITLE, pixels};
use ksni::{blocking::TrayMethods, menu::StandardItem};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Duration,
};

// Dropping the application's only sender wakes the worker immediately. Never
// wait for a D-Bus round-trip on the window thread, including at shutdown.
pub(super) type Backend = mpsc::Sender<()>;

pub(super) fn start(bridge: Bridge) -> Backend {
    let (stop, shutdown) = mpsc::channel();
    let _ = std::thread::Builder::new()
        .name("status-notifier".into())
        .spawn(move || {
            let Some(icon) = icon() else { return };
            let bridge = Arc::new(bridge);
            loop {
                let item = Item {
                    bridge: bridge.clone(),
                    icon: icon.clone(),
                    host: AtomicBool::new(true),
                };
                if let Ok(handle) = item.assume_sni_available(true).spawn() {
                    // ksni reports initial absence, but only signals availability
                    // on reconnection. Read the actual state under its item lock.
                    handle
                        .update(|item| item.bridge.availability(item.host.load(Ordering::Acquire)));
                    while !handle.is_stopped() {
                        if shutdown.recv_timeout(Duration::from_secs(2))
                            != Err(mpsc::RecvTimeoutError::Timeout)
                        {
                            handle.shutdown().wait();
                            return;
                        }
                    }
                }
                bridge.availability(false);
                if shutdown.recv_timeout(Duration::from_secs(3))
                    != Err(mpsc::RecvTimeoutError::Timeout)
                {
                    return;
                }
            }
        });
    stop
}

fn icon() -> Option<ksni::Icon> {
    let mut data = pixels(48)?.into_raw();
    // SNI a(iiay) uses network-order ARGB, including for little-endian hosts.
    for pixel in data.chunks_exact_mut(4) {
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
