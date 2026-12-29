//! Desktop workspace window for mcbtodo.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
compile_error!("mcbtodo Desktop requires Apple Silicon and macOS 27.0 or later");

use std::{path::PathBuf, process::ExitCode};

use anyhow::{Context, Result};
use chrono::NaiveDate;
use chrono_tz::Tz;
use clap::Parser;
use mcbtodo_client::desk::{Desk, is_workspace, location};
use mcbtodo_client::model::WorkspacePaths;

#[derive(Parser)]
#[command(
    version,
    about = "Daily workbench, shared plans, dependencies and focus timer for mcbtodo"
)]
struct Cli {
    #[cfg(all(feature = "team", target_os = "linux"))]
    #[arg(long, exclusive = true, hide = true)]
    background_worker: bool,
    /// Print the desktop, linked SDK and required workspace IPC versions as JSON and exit.
    #[arg(long, exclusive = true)]
    build_info: bool,
    /// Open an independent TLS workspace using a private ticket, or show the remote chooser.
    #[arg(long, value_name = "SESSION", num_args=0..=1, conflicts_with_all = ["vault","markdown","setup","choose"])]
    remote: Option<Option<PathBuf>>,
    /// Override the saved appearance for this session.
    #[arg(long, value_enum)]
    appearance: Option<mcbtodo_desktop::Appearance>,
    /// Launch the packaged desktop workspace setup.
    #[arg(long, conflicts_with_all = ["vault", "chat", "scope", "agenda", "review", "date", "timezone"])]
    setup: bool,
    /// Inspect and explicitly choose a local workspace or backup directory.
    #[arg(long, conflicts_with_all = ["setup", "chat", "scope", "agenda", "review", "date", "timezone", "markdown"])]
    choose: bool,
    /// Open the separate Markdown workspace in the original default directory (Linux).
    #[arg(long, conflicts_with_all = ["setup", "vault", "chat", "scope"])]
    markdown: bool,
    /// Open this single-root SQLite workspace. Defaults to the configured Vault.
    #[arg(long, value_name = "PATH")]
    vault: Option<PathBuf>,
    /// Go directly to the single-root conversation.
    #[arg(long, conflicts_with_all = ["review", "agenda"])]
    chat: bool,
    /// Read one mcbharness brief from stdin. Open a local chat preview without sending.
    #[arg(long, conflicts_with_all = ["remote", "setup", "choose", "markdown", "review", "agenda", "week"])]
    handoff: bool,
    /// Open a specific Scope in the workspace, also usable with --chat.
    #[arg(long, value_name = "UUID")]
    scope: Option<mcbtodo_client::model::Id>,
    /// Start on the weekly schedule or open the Markdown calendar.
    #[arg(long, conflicts_with = "review")]
    agenda: bool,
    /// Open the seven-day calendar in a SQLite workspace.
    #[arg(long, conflicts_with_all = ["review", "chat", "agenda", "choose", "setup", "markdown"])]
    week: bool,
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

// Only argument diagnostics authored here are safe to print verbatim.
#[derive(Debug)]
struct Usage(&'static str);

impl std::error::Error for Usage {}

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let member = cli.remote.is_some() || std::env::var_os("MCB_SESSION").is_some();
    match run(cli) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let summary = match error.downcast_ref::<Usage>() {
                Some(usage) => usage.to_string(),
                None => mcbtodo_desktop::setup_error(&error, member),
            };
            eprintln!("{}: {summary}", env!("CARGO_BIN_NAME"));
            ExitCode::FAILURE
        }
    }
}

// The SDK's localtime symlink fallback is specific to Linux. Keep its
// configuration and TZ precedence when the OS supplies a native zone.
#[cfg(not(target_os = "linux"))]
fn device_timezone(paths: &WorkspacePaths) -> Option<Tz> {
    if !matches!(paths.load_optional_config(), Ok(None)) {
        return None;
    }
    std::env::var("TZ")
        .ok()
        .and_then(|zone| zone.trim_start_matches(':').parse().ok())
        .or_else(|| iana_time_zone::get_timezone().ok()?.parse().ok())
}

fn read_handoff(input: impl std::io::Read, terminal: bool) -> Result<String> {
    use std::io::Read as _;
    anyhow::ensure!(!terminal, Usage("请通过管道提供一份 mcbharness 交接单。"));
    // Do not buffer a whole file to check its size. Permit a trailing CRLF.
    let mut raw = String::new();
    input
        .take(65539)
        .read_to_string(&mut raw)
        .map_err(|_| Usage("交接单需要使用 UTF-8。"))?;
    let value = raw.trim_end_matches(['\r', '\n']);
    anyhow::ensure!(
        raw.len() <= 65538 && value.len() <= 65536 && !value.trim().is_empty(),
        Usage("请提供 1 至 65536 字节的交接单。")
    );
    Ok(value.to_owned())
}

fn run(mut cli: Cli) -> Result<()> {
    #[cfg(all(feature = "team", target_os = "linux"))]
    if cli.background_worker {
        return Desk::background_worker();
    }
    if cli.build_info {
        #[derive(serde::Serialize)]
        struct BuildInfo {
            version: &'static str,
            sdk: &'static str,
            workspace_ipc: u16,
            workspace_contract: &'static str,
        }
        let info = BuildInfo {
            version: env!("CARGO_PKG_VERSION"),
            sdk: mcbtodo_client::SDK_VERSION,
            workspace_ipc: mcbtodo_client::WORKSPACE_IPC,
            workspace_contract: mcbtodo_client::WORKSPACE_CONTRACT,
        };
        println!("{}", serde_json::to_string(&info)?);
        return Ok(());
    }
    anyhow::ensure!(
        cfg!(target_os = "linux") || !cli.markdown,
        Usage("--markdown requires the Linux Markdown service")
    );
    let brief = if cli.handoff {
        use std::io::IsTerminal as _;
        anyhow::ensure!(
            std::env::var_os("MCB_SESSION").is_none(),
            Usage("管道交接只在本地工作区可用。请在远程会话内手动核对。")
        );
        cli.chat = true;
        let input = std::io::stdin();
        Some(read_handoff(input.lock(), input.is_terminal())?)
    } else {
        None
    };
    let paths = WorkspacePaths::discover().context("resolving workspace paths")?;
    let timezone = cli.timezone;
    #[cfg(not(target_os = "linux"))]
    let timezone = timezone.or_else(|| device_timezone(&paths));
    mcbtodo_desktop::Appearance::initialize(&paths, cli.appearance);
    let opening = mcbtodo_desktop::Opening {
        date: cli.date,
        chat: cli.chat,
        review: cli.review,
        agenda: cli.agenda,
        week: cli.week,
    };
    // Decide the transport before resolving any local selection, including
    // missing, obsolete or corrupt default directories. Never set env vars in
    // a running GUI. Each independent connection owns its own TLS ticket.
    use mcbtodo_client::desk::RemoteLogin;
    let login = match &cli.remote {
        Some(path) => {
            anyhow::ensure!(
                std::env::var_os("MCB_SESSION").is_none(),
                Usage("请选择 --remote 或 MCB_SESSION 中的一种远程登录方式")
            );
            path.as_deref().map(RemoteLogin::from_file).transpose()?
        }
        None => RemoteLogin::from_env()?,
    };
    if cli.remote.is_some() || login.is_some() {
        anyhow::ensure!(
            !cli.markdown && cli.vault.is_none() && !cli.setup && !cli.choose,
            Usage("远程会话不能与本地工作区参数混用")
        );
        return mcbtodo_desktop::run_remote(paths, login, timezone, cli.scope, opening);
    }
    if cli.setup
        || cli.choose
        || (!cli.markdown
            && cli.vault.is_none()
            && !cli.chat
            && cli.scope.is_none()
            && !cli.review
            && !cli.agenda
            && !cli.week
            && cli.date.is_none()
            && cli.timezone.is_none())
    {
        return mcbtodo_desktop::run_setup(paths, cli.vault, cli.choose, opening, timezone);
    }
    // A saved selection can be too old for normal service discovery. Only
    // the owner's setup flow may inspect it for an offline conversion.
    if !cli.markdown && std::env::var_os("MCB_SESSION").is_none() {
        use mcbtodo_client::desk::workspace::{Kind, Target};
        if let Ok(target) = Target::discover(&paths, cli.vault.as_deref())
            && matches!(target.kind, Kind::Upgrade | Kind::Backup)
        {
            anyhow::ensure!(
                brief.is_none(),
                Usage("请先打开当前版本的工作区，再重新生成交接单。")
            );
            anyhow::ensure!(
                cli.scope.is_none(),
                Usage("请先不带 --scope 升级或恢复工作区，再打开指定范围。")
            );
            return mcbtodo_desktop::run_setup(paths, cli.vault, cli.choose, opening, timezone);
        }
    }
    let root = if cli.markdown {
        paths.vault_root()
    } else {
        location::resolve(&paths, cli.vault.as_deref())?
    };
    if is_workspace(&root)? {
        anyhow::ensure!(
            !cli.markdown,
            Usage("SQLite directory cannot be opened as Markdown")
        );
        let zone = match timezone {
            Some(zone) => zone,
            None => paths.workspace_timezone()?,
        };
        let desk = Desk::calendar(&paths, root, zone, cli.date, cli.scope)?;
        #[cfg(all(feature = "team", target_os = "linux"))]
        desk.verify_member_launch()?;
        if let Some(raw) = brief {
            return mcbtodo_desktop::run_handoff(desk, cli.date, &raw)
                .map_err(|_| Usage("未打开交接预览。请核对当前工作区、账号、--scope 和工作版本，再重新生成交接单。").into());
        }
        return mcbtodo_desktop::run_desk(desk, opening);
    }
    anyhow::ensure!(
        cli.vault.is_none() && !cli.chat && cli.scope.is_none(),
        Usage("--vault, --scope and --chat require a single-root SQLite workspace")
    );
    anyhow::ensure!(
        std::env::var_os("MCB_SESSION").is_none(),
        Usage("MCB_SESSION requires a SQLite workspace")
    );
    // --week explicitly requests SQLite. A pre-existing Markdown notebook
    // must not silently redirect that request to an unrelated data store.
    if cli.week || !cfg!(target_os = "linux") {
        return mcbtodo_desktop::run_setup(paths, None, false, opening, timezone);
    }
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

#[cfg(all(test, not(target_os = "linux")))]
#[test]
fn device_zone_is_only_a_default_for_unconfigured_workspaces() -> Result<()> {
    let home = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(home.path().canonicalize()?);
    let expected = std::env::var("TZ")
        .ok()
        .and_then(|zone| zone.trim_start_matches(':').parse::<Tz>().ok())
        .unwrap_or(iana_time_zone::get_timezone()?.parse()?);
    assert_eq!(device_timezone(&paths), Some(expected));
    assert!(!paths.config_path().exists());
    paths.initialize_config()?;
    assert_eq!(device_timezone(&paths), None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_brief_never_auto_selects_a_workspace_or_reads_a_terminal() {
        assert!(Cli::try_parse_from(["mcbtodo-desktop", "--handoff", "--vault", "studio"]).is_ok());
        for arg in [
            "--setup",
            "--remote",
            "--choose",
            "--review",
            "--agenda",
            "--week",
            "--markdown",
        ] {
            assert!(Cli::try_parse_from(["mcbtodo-desktop", "--handoff", arg]).is_err());
        }
        assert!(read_handoff("{}".as_bytes(), true).is_err());
        assert!(read_handoff(&[0xff_u8][..], false).is_err());
        assert!(read_handoff(" \n".as_bytes(), false).is_err());
        let json = "x".repeat(65536);
        assert_eq!(
            read_handoff(format!("{json}\r\n").as_bytes(), false).unwrap(),
            json
        );
        assert!(read_handoff(format!("{json}y").as_bytes(), false).is_err());
        assert!(read_handoff(std::io::repeat(b' '), false).is_err());
    }
}
