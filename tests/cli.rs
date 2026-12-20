//! Public command-line behavior must work without a display, service or user profile.
use std::process::{Command, Output};

use anyhow::Result;

fn run(args: &[&str]) -> Result<Output> {
    let home = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_mcbtodo-desktop"))
        .args(args)
        .env_clear()
        .env("HOME", home.path())
        .current_dir(home.path())
        .output()?;
    assert!(
        home.path().read_dir()?.next().is_none(),
        "wrote files for {args:?}"
    );
    Ok(output)
}

#[test]
fn version_and_help_are_available_offline() -> Result<()> {
    let version = run(&["--version"])?;
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout)?.trim(),
        concat!("mcbtodo-desktop ", env!("CARGO_PKG_VERSION"))
    );

    let help = run(&["--help"])?;
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout)?;
    #[cfg(all(target_os = "linux", not(feature = "offline-desktop")))]
    let flags = [
        "--build-info",
        "--setup",
        "--choose",
        "--markdown",
        "--vault",
        "--scope",
        "--chat",
        "--agenda",
        "--review",
        "--date",
        "--timezone",
        "--appearance",
    ];
    #[cfg(any(not(target_os = "linux"), feature = "offline-desktop"))]
    let flags = [
        "--build-info",
        "--vault",
        "--date",
        "--timezone",
        "--inspect",
    ];
    for flag in flags {
        assert!(text.contains(flag), "missing {flag} in --help");
    }
    Ok(())
}

#[test]
fn build_info_reports_the_linked_sdk_without_starting_the_desktop() -> Result<()> {
    assert_eq!(
        mcbtodo_client::SDK_VERSION
            .split('.')
            .take(2)
            .collect::<Vec<_>>(),
        [
            env!("CARGO_PKG_VERSION_MAJOR"),
            env!("CARGO_PKG_VERSION_MINOR")
        ]
    );
    let output = run(&["--build-info"])?;
    assert!(output.status.success());
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&output.stdout)?,
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "sdk": mcbtodo_client::SDK_VERSION,
            "core": mcbtodo_client::CORE_VERSION,
            "workspace_ipc": mcbtodo_client::WORKSPACE_IPC,
        }),
    );
    Ok(())
}

#[cfg(all(target_os = "linux", not(feature = "offline-desktop")))]
#[test]
fn rejects_conflicting_modes_and_invalid_dates_before_startup() -> Result<()> {
    for args in [
        &["--build-info", "--setup"][..],
        &["--setup", "--chat"],
        &["--choose", "--markdown"],
        &["--markdown", "--vault", "example"],
        &["--chat", "--agenda"],
        &["--agenda", "--review"],
        &["--date", "2026-02-29"],
        &["--timezone", "Invalid/Zone"],
    ] {
        let output = run(args)?;
        assert_eq!(output.status.code(), Some(2), "{args:?}: {output:?}");
        assert!(
            String::from_utf8(output.stderr)?.contains(args[0]),
            "{args:?}"
        );
    }
    Ok(())
}
