//! Exercise the original desktop CLI and the calendar projection used by
//! its windows. The actual GPUI rendering tests run separately.
use std::{env, path::PathBuf, process::Command};

use anyhow::{Context, Result, ensure};
use chrono_tz::{Asia::Shanghai, UTC};
#[cfg(feature = "team")]
use mcbtodo_client::{
    Credentials, GrantOutcome,
    desk::{Assignment, Performer, ScopeRight},
    host,
};
use mcbtodo_client::{
    desk::{
        Desk, DeskAction, place_block,
        workspace::{Kind, Target},
    },
    model::WorkspacePaths,
};
use mcbtodo_desktop::{Appearance, Opening};

#[test]
#[ignore = "set MCB_RUNTIME_DIR to the absolute binary directory of an IPC-compatible core"]
fn desktop_calendar_survives_window_changes_and_restart() -> Result<()> {
    let runtime = PathBuf::from(env::var_os("MCB_RUNTIME_DIR").context("missing MCB_RUNTIME_DIR")?);
    ensure!(runtime.is_absolute(), "MCB_RUNTIME_DIR must be absolute");
    ensure!(env::var_os("MCB_SESSION").is_none() && env::var_os("MCB_VAULT").is_none());
    let home = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(home.path().canonicalize()?);
    let desktop = env::var_os("MCB_TEST_DESKTOP_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_mcbtodo-desktop")));
    ensure!(desktop.is_absolute(), "expected an absolute desktop path");
    let probe = |flag: &str| -> Result<String> {
        let result = Command::new(&desktop)
            .arg(flag)
            .current_dir(paths.home_dir())
            .env_clear()
            .env("HOME", paths.home_dir())
            .env("USERPROFILE", paths.home_dir())
            .output()?;
        ensure!(result.status.success(), "{flag}: {result:?}");
        Ok(String::from_utf8(result.stdout)?)
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&probe("--build-info")?)?,
        serde_json::json!({
            "version": env!("CARGO_PKG_VERSION"),
            "sdk": mcbtodo_client::SDK_VERSION,
            "workspace_ipc": mcbtodo_client::WORKSPACE_IPC,
            "workspace_contract":mcbtodo_client::WORKSPACE_CONTRACT,
        })
    );
    let help = probe("--help")?;
    for flag in [
        "--setup", "--choose", "--scope", "--agenda", "--review", "--chat",
    ] {
        assert!(help.contains(flag), "missing desktop option {flag}");
    }

    Appearance::initialize(&paths, Some(Appearance::Light));
    let day = "2026-12-19".parse::<chrono::NaiveDate>()?;
    let opening = Opening {
        date: Some(day),
        agenda: true,
        ..Opening::default()
    };
    let root = paths.home_dir().join("日程 Demo");
    let target = Target::discover(&paths, Some(&root))?;
    assert_eq!(target.kind, Kind::Empty);
    let (target, result) = target.connect(&paths, Some(Shanghai), opening.date, "工作室");
    let mut desk = result.context("opening the desktop workspace")?;
    assert_eq!(target.kind, Kind::Current);
    let mut other = desk.independent_view();
    let title = "核对跨日排期";
    desk.execute(DeskAction::Add(title.into()))?;
    let id = desk.view.rows.first().context("missing new item")?.item.id;
    desk.execute(DeskAction::Focus(id))?;
    desk.execute(DeskAction::Schedule {
        start: "00:30".into(),
        end: "01:30".into(),
    })?;
    #[cfg(feature = "team")]
    desk.assign_work(
        id,
        Assignment {
            executor: Some(Performer::Me),
            ..Assignment::default()
        },
    )?;
    // A calendar window still needs the item after navigating off its day.
    // A daily-only query would lose the block and break week/month views.
    let block = place_block(day.and_hms_opt(0, 30, 0).unwrap(), None, Shanghai)
        .context("invalid calendar slot")?;
    assert!(other.poll_workspace()?);
    assert_eq!(other.view.rows.len(), 1);
    assert_eq!(other.view.rows[0].item.block, Some(block));
    #[cfg(feature = "team")]
    assert_eq!(
        other.view.rows[0].item.execution.assignment.executor,
        Some(Performer::Me)
    );
    assert!(other.view.rows[0].today);
    let previous = day.pred_opt().unwrap();
    other.execute(DeskAction::Day(Some(previous)))?;
    assert_eq!(other.view.date, previous);
    assert!(!other.view.rows[0].today);
    assert_eq!(desk.view.date, day);
    let cursor = desk.view.cursor.clone();
    drop((other, desk));

    // The same slot falls on the previous date in UTC. Reopen the saved
    // selection and require the same identities and persisted interval.
    let saved = Target::discover(&paths, None)?;
    assert_eq!(saved.kind, Kind::Current);
    assert_eq!(saved.root, root.canonicalize()?);
    let reopened = Desk::calendar(&paths, saved.root, UTC, Some(previous), None)?;
    assert_eq!(reopened.view.cursor, cursor);
    assert_eq!(reopened.view.rows.len(), 1);
    let row = &reopened.view.rows[0];
    assert!(row.today);
    assert_eq!(row.item.id, id);
    assert_eq!(row.item.title, title);
    assert_eq!(row.item.block, Some(block));
    #[cfg(feature = "team")]
    assert_eq!(row.item.execution.assignment.executor, Some(Performer::Me));
    #[cfg(feature = "team")]
    reviewed_roster(&reopened, &paths)?;
    Ok(())
}

// Both the extracted portable archive and the installed MSI run this same
// test. Use the active owner connection, including on private-pipe hosts.
#[cfg(feature = "team")]
fn reviewed_roster(desk: &Desk, paths: &WorkspacePaths) -> Result<()> {
    let core = host::connect(paths, None, Credentials::from_env()?)?;
    let team = desk.scope;
    let alice = desk.add_workspace_member(&desk.scope_access()?, "Alice")?;
    let bob = desk.add_workspace_member(&desk.scope_access()?, "Bob")?;
    let empty = desk.scope_access()?;
    assert!(desk.team_access_at(&empty, team)?.0.is_empty());
    let add = desk.edit_team_at(&empty, team, None, Some(alice));
    // IPC 9 predates cursor-bound roster edits. Never retry a rejected
    // operation as an unconditional edit on the first IPC 9 release.
    if core.capabilities().build() == "0.10.0" {
        let reason = add.unwrap_err().to_string();
        assert!(
            reason.contains("0.10.0") && reason.contains("mcbtodo team"),
            "{reason}"
        );
        assert_eq!(desk.scope_access()?, empty);
        assert!(desk.team_access_at(&empty, team)?.0.is_empty());
        return Ok(());
    }
    add?;
    let reviewed = desk.scope_access()?;
    assert_eq!(desk.team_access_at(&reviewed, team)?.0, [alice]);

    // The roster is unchanged, but handing it over now conveys a new
    // grant. The earlier review must no longer authorize this operation.
    let grant = desk.grant_team_at(&reviewed, team, [ScopeRight::Read].into())?;
    assert!(matches!(grant, GrantOutcome::Acknowledged(_)));
    let current = desk.scope_access()?;
    assert!(
        desk.edit_team_at(&reviewed, team, Some(alice), Some(bob))
            .is_err()
    );
    assert_eq!(desk.scope_access()?, current);
    assert_eq!(desk.team_access_at(&current, team)?.0, [alice]);

    desk.edit_team_at(&current, team, Some(alice), Some(bob))?;
    let changed = desk.scope_access()?;
    assert_eq!(changed.cursor.seq, current.cursor.seq + 1);
    assert_eq!(desk.team_access_at(&changed, team)?.0, [bob]);
    desk.edit_team_at(&changed, team, Some(bob), None)?;
    assert!(
        desk.team_access_at(&desk.scope_access()?, team)?
            .0
            .is_empty()
    );
    Ok(())
}
