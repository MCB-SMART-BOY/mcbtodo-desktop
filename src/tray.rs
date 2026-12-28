//! One application-wide notification icon. Only the GPUI thread owns windows
//! and decides whether a hide or quit request can actually be honoured.
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

#[cfg(target_os = "linux")]
#[path = "tray/linux.rs"]
mod platform;
#[cfg(any(target_os = "windows", target_os = "macos"))]
#[path = "tray/native.rs"]
mod platform;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Event {
    Show,
    Hide,
    Quit,
    Available(bool),
}

const MENU: [(&str, &str, Event); 3] = [
    ("mcbtodo.show", "显示窗口", Event::Show),
    ("mcbtodo.hide", "隐藏窗口", Event::Hide),
    ("mcbtodo.quit", "退出", Event::Quit),
];
const TITLE: &str = "mcbtodo";

struct Bridge {
    ready: Arc<AtomicBool>,
    tx: async_channel::Sender<Event>,
}

impl Bridge {
    fn availability(&self, ready: bool) {
        if self.ready.swap(ready, Ordering::AcqRel) != ready {
            self.post(Event::Available(ready));
        }
    }

    fn post(&self, event: Event) {
        let _ = self.tx.try_send(event);
    }
}

pub(crate) struct Tray {
    ready: Arc<AtomicBool>,
    _backend: platform::Backend,
}

pub(crate) struct Events {
    rx: async_channel::Receiver<Event>,
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    monitor: std::rc::Weak<platform::Icon>,
}

impl Tray {
    /// Construct once on the main thread after GPUI opens the first window.
    pub(crate) fn new(compositor: &str) -> (Self, Events) {
        let (tx, rx) = async_channel::unbounded();
        let ready = Arc::new(AtomicBool::new(false));
        let backend = platform::start(
            compositor,
            Bridge {
                ready: ready.clone(),
                tx,
            },
        );
        let events = Events {
            rx,
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            monitor: std::rc::Rc::downgrade(&backend),
        };
        (
            Self {
                ready,
                _backend: backend,
            },
            events,
        )
    }

    pub(crate) fn available(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }
}

impl Events {
    pub(crate) async fn recv(&self) -> Result<Event, async_channel::RecvError> {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        return futures_lite::future::or(self.rx.recv(), async {
            // Keep all AppKit/Win32 calls on the original message loop.
            loop {
                async_io::Timer::after(std::time::Duration::from_secs(2)).await;
                if let Some(icon) = self.monitor.upgrade() {
                    icon.check();
                } else {
                    return Err(async_channel::RecvError);
                }
            }
        })
        .await;
        #[cfg(target_os = "linux")]
        self.rx.recv().await
    }
}

fn pixels(size: u32) -> Option<image::RgbaImage> {
    let icon =
        image::load_from_memory_with_format(crate::components::APP_ICON, image::ImageFormat::Png)
            .ok()?;
    Some(
        icon.resize_exact(size, size, image::imageops::FilterType::Lanczos3)
            .into_rgba8(),
    )
}
