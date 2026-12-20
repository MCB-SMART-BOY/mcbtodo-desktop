//! Desktop workspace window for mcbtodo.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::{path::PathBuf, process::ExitCode};

use anyhow::{Context, Result};
use chrono::NaiveDate;
use chrono_tz::Tz;
use clap::Parser;
#[cfg(all(target_os = "linux", not(feature = "offline-desktop")))]
use mcbtodo_client::desk::{Desk, is_workspace, location};
#[cfg(all(target_os = "linux", not(feature = "offline-desktop")))]
use mcbtodo_client::model::WorkspacePaths;

#[cfg(all(target_os = "linux", not(feature = "offline-desktop")))]
#[derive(Parser)]
#[command(
    version,
    about = "Daily workbench, shared plans, dependencies and focus timer for mcbtodo"
)]
struct Cli {
    /// Print linked SDK, required core and IPC versions as JSON and exit.
    #[arg(long, exclusive = true)]
    build_info: bool,
    /// Override the saved appearance for this session.
    #[arg(long, value_enum)]
    appearance: Option<mcbtodo_desktop::Appearance>,
    /// Launch the packaged desktop workspace setup.
    #[arg(long, conflicts_with_all = ["vault", "chat", "scope", "agenda", "review", "date", "timezone"])]
    setup: bool,
    /// Inspect and explicitly choose a local workspace or backup directory.
    #[arg(long, conflicts_with_all = ["setup", "chat", "scope", "agenda", "review", "date", "timezone", "markdown"])]
    choose: bool,
    /// Open the separate Markdown workspace in the original default directory.
    #[arg(long, conflicts_with_all = ["setup", "vault", "chat", "scope"])]
    markdown: bool,
    /// Open this single-root SQLite workspace. Defaults to the configured Vault.
    #[arg(long, value_name = "PATH")]
    vault: Option<PathBuf>,
    /// Go directly to the single-root conversation.
    #[arg(long, conflicts_with_all = ["review", "agenda"])]
    chat: bool,
    /// Open a specific Scope in the workspace, also usable with --chat.
    #[arg(long, value_name = "UUID")]
    scope: Option<mcbtodo_client::model::Id>,
    /// Start on the timeline or open the Markdown calendar.
    #[arg(long, conflicts_with = "review")]
    agenda: bool,
    /// Start with pending work.
    #[arg(long)]
    review: bool,
    /// Pin the workbench, agenda or review to this date. Defaults to following today.
    #[arg(long, value_name = "YYYY-MM-DD", value_parser = mcbtodo_client::model::time::parse_date)]
    date: Option<NaiveDate>,
    /// Set the SQLite workbench or Markdown agenda timezone.
    #[arg(long, global = true, value_name = "ZONE")]
    timezone: Option<Tz>,
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{}: {error:#}", env!("CARGO_BIN_NAME"));
            ExitCode::FAILURE
        }
    }
}

#[cfg(all(target_os = "linux", not(feature = "offline-desktop")))]
fn run(cli: Cli) -> Result<()> {
    if cli.build_info {
        print_build_info();
        return Ok(());
    }
    let paths = WorkspacePaths::discover().context("resolving workspace paths")?;
    mcbtodo_desktop::Appearance::initialize(&paths, cli.appearance);
    let opening = mcbtodo_desktop::Opening {
        date: cli.date,
        chat: cli.chat,
        review: cli.review,
        agenda: cli.agenda,
    };
    if cli.setup
        || cli.choose
        || (!cli.markdown
            && cli.vault.is_none()
            && !cli.chat
            && cli.scope.is_none()
            && !cli.review
            && !cli.agenda
            && cli.date.is_none()
            && cli.timezone.is_none())
    {
        return mcbtodo_desktop::run_setup(paths, cli.vault, cli.choose, opening, cli.timezone);
    }
    let root = if cli.markdown {
        paths.vault_root()
    } else {
        location::resolve(&paths, cli.vault.as_deref())?
    };
    if is_workspace(&root)? {
        anyhow::ensure!(
            !cli.markdown,
            "SQLite directory cannot be opened as Markdown"
        );
        let zone = match cli.timezone {
            Some(zone) => zone,
            None => paths.workspace_timezone()?,
        };
        let desk = Desk::calendar(&paths, root, zone, cli.date, cli.scope)?;
        return mcbtodo_desktop::run_desk(desk, opening);
    }
    anyhow::ensure!(
        cli.vault.is_none() && !cli.chat && cli.scope.is_none(),
        "--vault, --scope and --chat require a single-root SQLite workspace"
    );
    anyhow::ensure!(
        std::env::var_os("MCB_SESSION").is_none(),
        "MCB_SESSION requires a SQLite workspace"
    );
    let config = if cli.markdown {
        paths.initialize_config()?
    } else if let Some(config) = paths.existing_markdown_config()? {
        config
    } else {
        return mcbtodo_desktop::run_setup(paths, None, false, opening, cli.timezone);
    };
    mcbtodo_desktop::run(
        paths,
        cli.timezone.unwrap_or(config.timezone),
        config.timezone,
        config.tui_theme,
        opening,
    )
}

fn print_build_info() {
    println!(
        "{}",
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "sdk": mcbtodo_client::SDK_VERSION,
            "core": mcbtodo_client::CORE_VERSION,
            "workspace_ipc": mcbtodo_client::WORKSPACE_IPC,
        })
    );
}

#[cfg(any(not(target_os = "linux"), feature = "offline-desktop"))]
mod portable;

#[cfg(any(not(target_os = "linux"), feature = "offline-desktop"))]
#[derive(Parser)]
#[command(version, about = "Offline Markdown workbench for mcbtodo")]
struct Cli {
    /// Print linked SDK and required core versions and exit.
    #[arg(long, exclusive = true)]
    build_info: bool,
    /// Open a Markdown Vault. Without a path, choose a folder in the window.
    #[arg(long)]
    vault: Option<PathBuf>,
    /// Calendar date in the selected timezone (YYYY-MM-DD).
    #[arg(long)]
    date: Option<NaiveDate>,
    /// IANA timezone. Uses the local zone when available.
    #[arg(long)]
    timezone: Option<Tz>,
    /// Print one offline view without opening a window.
    #[arg(long, value_enum, requires = "vault")]
    inspect: Option<portable::View>,
}

#[cfg(any(not(target_os = "linux"), feature = "offline-desktop"))]
fn run(cli: Cli) -> Result<()> {
    if cli.build_info {
        print_build_info();
        return Ok(());
    }
    let zone = cli
        .timezone
        .or_else(|| iana_time_zone::get_timezone().ok()?.parse().ok())
        .unwrap_or(chrono_tz::UTC);
    let date = cli
        .date
        .unwrap_or_else(|| chrono::Utc::now().with_timezone(&zone).date_naive());
    if let Some(view) = cli.inspect {
        let path = cli.vault.context("--inspect requires --vault")?;
        for line in portable::query(&path, date, zone.name(), view)? {
            println!("{line}");
        }
        return Ok(());
    }
    portable::ui::run(cli.vault, date, zone.name().to_owned())
}
