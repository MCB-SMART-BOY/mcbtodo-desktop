//! Local, content-free work notifications for a platform NativeActivity.
#[cfg(target_os = "android")]
mod android;
#[cfg(any(target_os = "android", test))]
mod model;
#[cfg(target_os = "android")]
pub use android::{Lifecycle, attach, background, report, request};
#[cfg(all(target_os = "android", feature = "probe"))]
pub use android::{check_notifications, probe};
