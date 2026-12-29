//! GPUI desktop front end for the mcbtodo workspace.
//!
//! The GUI is a thin presentation adapter over [`mcbtodo_client`]: every
//! query and write travels the same daemon protocol as the TUI and CLI.

// Use the same GPUI types on every platform. Linux also supplies our modal pass.
#[cfg(target_os = "linux")]
extern crate mcbtodo_gpui_linux as gpui;
#[cfg(target_os = "linux")]
extern crate mcbtodo_gpui_linux as gpui_kit;

mod desk;
mod markdown;
mod plan_feedback;
#[cfg(all(target_os = "linux", feature = "inbox"))]
pub mod private_mail;
mod reading;
mod search;
mod setup;
#[cfg(all(target_os = "linux", feature = "inbox"))]
mod sources;
#[cfg(not(target_os = "android"))]
pub use setup::remote::run_remote;
#[cfg(not(target_os = "android"))]
pub use setup::{run_setup, setup_error};
mod appearance;
mod components;
mod icons;
#[cfg(not(target_os = "android"))]
mod tray;
mod windows;
mod workspace_client;
pub use appearance::Appearance;
#[cfg(not(target_os = "android"))]
use windows::launch;

#[cfg(not(target_os = "android"))]
use anyhow::Result;
use chrono::NaiveDate;
#[cfg(not(target_os = "android"))]
use chrono_tz::Tz;

use mcbtodo_client::desk::Desk;
#[cfg(not(target_os = "android"))]
use mcbtodo_client::model::{TuiTheme, WorkspacePaths};

#[derive(Clone, Copy, Default)]
pub struct Opening {
    pub date: Option<NaiveDate>,
    pub chat: bool,
    pub review: bool,
    pub agenda: bool,
    pub week: bool,
}

/// Opens the workspace window and runs the GPUI event loop until quit.
#[cfg(not(target_os = "android"))]
pub fn run(
    paths: WorkspacePaths,
    timezone: Tz,
    workspace_zone: Tz,
    theme: TuiTheme,
    opening: Opening,
) -> Result<()> {
    launch(markdown::bind_keys, move |window, cx| {
        markdown::WorkspaceApp::new(window, cx, paths, timezone, workspace_zone, theme, opening)
    })
}

/// Open a single-root daily workbench with the same session commands as the TUI.
#[cfg(not(target_os = "android"))]
pub fn run_desk(desk: Desk, opening: Opening) -> Result<()> {
    launch(setup::bind_keys, move |window, cx| {
        desk::Workbench::initial(desk, opening, window, cx)
    })
}

/// Preview one local work handoff. The caller, never the brief, chooses the
/// authenticated Desk. No text is sent to the active agent on launch.
#[cfg(not(target_os = "android"))]
pub fn run_handoff(desk: Desk, date: Option<NaiveDate>, raw: &str) -> Result<()> {
    let preview = desk::Workbench::prepare_handoff(&desk, raw)?;
    let opening = Opening {
        chat: true,
        date,
        ..Opening::default()
    };
    launch(setup::bind_keys, move |window, cx| {
        let mut app = desk::Workbench::initial(desk, opening, window, cx);
        preview(&mut app, window, cx);
        app
    })
}

#[cfg(any(test, target_os = "android"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidAccess {
    Changed,
    Unavailable,
}

#[cfg(any(test, target_os = "android"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AndroidExportError {
    Picker,
    Occupied,
    Unreadable,
    Access(AndroidAccess),
    Unconfirmed,
    Mismatch,
}

/// The host rechecks live access after opening the output stream and before
/// writing the first byte. Only verified readback may produce a digest.
#[cfg(target_os = "android")]
pub type AndroidWrite = Box<
    dyn FnOnce(
            String,
            Box<dyn FnOnce() -> Result<(), AndroidAccess> + Send>,
        ) -> Result<String, AndroidExportError>
        + Send,
>;
#[cfg(target_os = "android")]
pub type AndroidPick = std::pin::Pin<
    Box<dyn Future<Output = Result<Option<AndroidWrite>, AndroidExportError>> + Send>,
>;

/// Platform operations supplied by the APK. No activity or JNI object lives
/// in the workbench, and notifications receive no work or conversation text.
#[cfg(target_os = "android")]
pub struct AndroidHost {
    pub background: fn(),
    pub notify: fn(u64, i32),
    pub request_notifications: fn(),
    pub backup: fn(),
    pub export_document: fn(String) -> AndroidPick,
}
#[cfg(target_os = "android")]
impl gpui_kit::Global for AndroidHost {}

#[cfg(target_os = "android")]
pub fn open_android(
    cx: &mut gpui_kit::App,
    desk: Desk,
    opening: Opening,
    host: AndroidHost,
    failed: impl FnOnce(anyhow::Error) + 'static,
) {
    cx.set_global(host);
    windows::mount(
        cx,
        setup::bind_keys,
        move |window, cx| desk::views::Views::new(desk, opening, window, cx),
        move |error, _| failed(error),
    );
}
