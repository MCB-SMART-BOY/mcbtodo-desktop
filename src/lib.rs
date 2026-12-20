//! Linux service-backed GPUI desktop. Other platforms use the offline CLI adapter.
//!
//! The GUI is a thin presentation adapter over [`mcbtodo_client`]: every
//! query and write travels the same daemon protocol as the TUI and CLI.

#![cfg(all(target_os = "linux", not(feature = "offline-desktop")))]

mod desk;
mod markdown;
mod setup;
pub use setup::run_setup;
mod appearance;
mod components;
mod windows;
mod workspace_client;
pub use appearance::Appearance;
use windows::launch;

use anyhow::Result;
use chrono::NaiveDate;
use chrono_tz::Tz;

use mcbtodo_client::desk::Desk;
use mcbtodo_client::model::{TuiTheme, WorkspacePaths};

#[derive(Clone, Copy, Default)]
pub struct Opening {
    pub date: Option<NaiveDate>,
    pub chat: bool,
    pub review: bool,
    pub agenda: bool,
}

/// Opens the workspace window and runs the GPUI event loop until quit.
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
pub fn run_desk(desk: Desk, opening: Opening) -> Result<()> {
    launch(desk::bind_keys, move |window, cx| {
        desk::Workbench::new(desk, opening, window, cx)
    })
}
