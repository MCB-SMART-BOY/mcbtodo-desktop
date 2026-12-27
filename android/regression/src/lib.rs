//! Offline verification shell. No app Activity, application state or workspace.
extern crate self as gpui;
pub use accesskit;
pub struct A11yCallbacks {
    /// Called when the adapter is activated (a screen reader connects).
    pub activation: Box<dyn Fn() -> Option<accesskit::TreeUpdate> + Send + 'static>,
    /// Called when an action is requested by the screen reader.
    pub action: Box<dyn Fn(accesskit::ActionRequest) + Send + 'static>,
    /// Called when the adapter is deactivated (screen reader disconnects).
    pub deactivation: Box<dyn Fn() + Send + 'static>,
}
pub fn mark_text_input_dirty() {}
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub mod a11y {
    include!("../../gpui-mobile/src/android/a11y.rs");
    #[cfg(all(test, not(target_os = "android")))]
    mod regression {
        include!("tests.rs");
    }
}
pub fn install(callbacks: A11yCallbacks, update: accesskit::TreeUpdate) -> a11y::Adapter {
    a11y::set_root_size(500., 700.);
    let mut adapter = a11y::install(callbacks).unwrap();
    adapter.update_if_active(|| a11y::with_root_bounds(update));
    adapter
}
