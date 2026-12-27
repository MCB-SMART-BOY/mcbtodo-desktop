//! Public command-line behavior must work without a display, service or user profile.
use std::process::{Command, Output};

use anyhow::Result;

fn run(args: &[&str]) -> Result<Output> {
    let home = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_mcbtodo-desktop"))
        .args(args)
        .env_clear()
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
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
    for flag in [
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
    ] {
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
            "workspace_ipc": mcbtodo_client::WORKSPACE_IPC,
            "workspace_contract":mcbtodo_client::WORKSPACE_CONTRACT,
        }),
    );
    Ok(())
}

#[test]
#[cfg(not(target_os = "linux"))]
fn markdown_requires_linux_before_initializing_the_workspace() -> Result<()> {
    let output = run(&["--markdown"])?;
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8(output.stderr)?.contains("Linux Markdown service"));
    Ok(())
}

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

#[test]
fn missing_member_ticket_is_reported_without_private_paths() -> Result<()> {
    let home = tempfile::tempdir()?;
    let output = Command::new(env!("CARGO_BIN_EXE_mcbtodo-desktop"))
        .arg("--remote")
        .arg(home.path().join("private-canary"))
        .env_clear()
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .current_dir(home.path())
        .output()?;
    assert_eq!(output.status.code(), Some(1));
    let summary = String::from_utf8(output.stderr)?;
    assert!(summary.contains("成员登录"));
    assert!(
        !summary.contains("private-canary") && !summary.contains(home.path().to_str().unwrap())
    );
    assert!(output.stdout.is_empty());
    Ok(())
}
