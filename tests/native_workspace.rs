//! Exercise the original desktop CLI and the calendar projection used by
//! its windows. The actual GPUI rendering tests run separately.
use std::{env, path::PathBuf, process::Command};

use anyhow::{Context, Result, ensure};
use chrono_tz::{Asia::Shanghai, UTC};
#[cfg(feature = "team")]
use mcbtodo_client::{
    GrantOutcome,
    desk::{Assignment, Performer, ScopeRight},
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
    // A second window still has the empty board. This write is explicitly
    // rejected. No pending operation or fabricated receipt can survive it.
    let rejection = other.execute(DeskAction::Add("stale".into())).unwrap_err();
    use mcbtodo_client::workspace::{FailureReason, Phase, WorkspaceError};
    let evidence = rejection
        .downcast_ref::<WorkspaceError>()
        .context("missing write decision")?;
    assert_eq!(evidence.phase, Phase::Rejected);
    assert_eq!(evidence.reason, Some(FailureReason::StaleVersion));
    assert_eq!(evidence.recovery(), None);
    assert!(other.pending_write().is_none() && other.last_acknowledged_write().is_none());
    assert_eq!(
        other.write_status(),
        mcbtodo_client::desk::WriteStatus::Ready
    );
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
    reviewed_roster(&reopened)?;
    Ok(())
}

// Both the extracted portable archive and the installed MSI run this same
// test. Use the active owner connection, including on private-pipe hosts.
#[cfg(feature = "team")]
fn reviewed_roster(desk: &Desk) -> Result<()> {
    let team = desk.scope;
    let alice = desk.add_workspace_member(&desk.scope_access()?, "Alice")?;
    let bob = desk.add_workspace_member(&desk.scope_access()?, "Bob")?;
    let empty = desk.scope_access()?;
    assert!(desk.team_access_at(&empty, team)?.0.is_empty());
    desk.edit_team_at(&empty, team, None, Some(alice))?;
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

// Both packaged desktop hosts must review a restored copy before selecting it.
// Use a separate device home so this can run alongside the native calendar test.
#[test]
#[ignore = "requires MCB_RUNTIME_DIR and a local private temp directory (NTFS on Windows)"]
fn desktop_restore_replans_occupied_destinations_before_review_and_connect() -> Result<()> {
    use mcbtodo_client::{
        desk::workspace::{Migration, SetupIssue},
        model::workspace::Cursor,
    };
    use std::{fs, path::Path};

    let runtime = PathBuf::from(env::var_os("MCB_RUNTIME_DIR").context("missing MCB_RUNTIME_DIR")?);
    ensure!(runtime.is_absolute(), "MCB_RUNTIME_DIR must be absolute");
    ensure!(env::var_os("MCB_SESSION").is_none() && env::var_os("MCB_VAULT").is_none());
    let core = mcbtodo_client::host::installed()?;
    assert_eq!(
        core.path(),
        runtime.join(format!("mcbtodo{}", env::consts::EXE_SUFFIX))
    );
    let home = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(home.path().canonicalize()?);
    let source = paths.home_dir().join("原工作区");
    let archive = paths.home_dir().join("备份");
    let command = |root: &Path| {
        let mut cmd = Command::new(core.path());
        cmd.current_dir(paths.home_dir())
            .env_clear()
            .env("HOME", paths.home_dir())
            .env("USERPROFILE", paths.home_dir())
            .env("APPDATA", paths.home_dir())
            .env("LOCALAPPDATA", paths.home_dir())
            .env("TEMP", paths.home_dir())
            .env("TMP", paths.home_dir())
            .arg("--vault")
            .arg(root);
        cmd
    };
    let json = |cmd: &mut Command| -> Result<serde_json::Value> {
        let out = cmd.output()?;
        ensure!(out.status.success(), "{cmd:?}: {out:?}");
        Ok(serde_json::from_slice(&out.stdout)?)
    };
    let head = |root: &Path| -> Result<Cursor> {
        Ok(serde_json::from_value(json(
            command(root).args(["workspace", "head"]),
        )?)?)
    };
    json(command(&source).args(["workspace", "init", "原工作区"]))?;
    json(command(&source).args(["workspace", "use"]))?;
    let title = "核对恢复副本";
    json(command(&source).args(["workspace", "add", title]))?;
    let original = head(&source)?;
    let snapshot = json(command(&source).arg("backup").arg(&archive))?;
    assert_eq!(snapshot["cursor"], serde_json::to_value(&original)?);
    let selection = paths.state_dir().join("workspace.json");
    let initial = paths.read_state_file(&selection)?;
    assert_eq!(Target::discover(&paths, None)?.root, source.canonicalize()?);

    let occupied = paths.data_dir().join("restored-workspace");
    fs::create_dir(&occupied)?;
    fs::write(occupied.join("keep"), b"existing")?;
    let backup = Target::discover(&paths, Some(&archive))?;
    assert_eq!(backup.kind, Kind::Backup);
    let preview = Migration::plan(&backup, &paths)?;
    let raced = paths.data_dir().join("restored-workspace-2");
    assert_eq!(preview.destination(), raced);
    assert!(!raced.try_exists()?);
    assert!(preview.backup().is_none());

    // Another window took the reviewed name. Preparation must not switch to a
    // third directory behind the user's back or modify either occupied one.
    fs::create_dir(&raced)?;
    fs::write(raced.join("keep"), b"concurrent")?;
    let rejected = preview
        .prepare(&paths, None)
        .err()
        .context("occupied preview was accepted")?;
    assert_eq!(
        SetupIssue::classify(&rejected),
        Some(SetupIssue::DestinationExists),
        "{rejected:#}"
    );
    let destination = paths.data_dir().join("restored-workspace-3");
    assert!(!destination.try_exists()?);
    assert_eq!(paths.read_state_file(&selection)?, initial);

    let plan = Migration::plan(&Target::discover(&paths, Some(&archive))?, &paths)?;
    assert_eq!(plan.destination(), destination);
    let prepared = plan.prepare(&paths, None)?;
    let review = prepared.review();
    assert_eq!(review.source, original);
    assert_eq!(review.head, head(&destination)?);
    assert_eq!(review.head.root, original.root);
    assert_ne!(review.head.epoch, original.epoch);
    assert_eq!(review.head.seq, original.seq + 1);
    assert_eq!(snapshot["revisions"], review.revisions);
    assert!(review.manager.owner && review.management_grants > 0);
    assert_eq!(head(&source)?, original);
    assert_eq!(paths.read_state_file(&selection)?, initial);
    assert_eq!(Target::discover(&paths, None)?.root, source.canonicalize()?);

    let desk = prepared.connect(&paths, UTC, None)?;
    assert_eq!(desk.view.cursor, review.head);
    assert_eq!(desk.user_id(), review.manager.id);
    assert!(desk.is_owner() && desk.session_id().is_none());
    assert!(desk.view.rows.iter().any(|row| row.item.title == title));
    assert_eq!(
        Target::discover(&paths, None)?.root,
        destination.canonicalize()?
    );
    assert_eq!(fs::read(occupied.join("keep"))?, b"existing");
    assert_eq!(fs::read(raced.join("keep"))?, b"concurrent");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
#[ignore = "requires MCB_RUNTIME_DIR with the matching core"]
fn service_read_and_content_failures_keep_the_original_configuration() -> Result<()> {
    use mcbtodo_client::desk::workspace::SetupIssue;
    use std::fs;

    // Isolate service discovery without mutating the running test harness.
    if env::var_os("TEST_PRIVATE_SYSTEMD").is_none() {
        let home = tempfile::tempdir()?;
        let status = Command::new(env::current_exe()?)
            .args([
                "--ignored",
                "--exact",
                "service_read_and_content_failures_keep_the_original_configuration",
            ])
            .env_clear()
            .env("HOME", home.path())
            .env("TMPDIR", home.path())
            .env("TEST_PRIVATE_SYSTEMD", "1")
            .env(
                "MCB_RUNTIME_DIR",
                env::var_os("MCB_RUNTIME_DIR").context("missing runtime")?,
            )
            .current_dir(home.path())
            .status()?;
        ensure!(status.success(), "private service discovery failed");
        return Ok(());
    }
    ensure!(env::var_os("XDG_CONFIG_HOME").is_none());
    let home = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(home.path().to_owned());
    let root = home.path().join("workspace");
    let check = |expected: SetupIssue, hint: &str| -> Result<()> {
        let target = Target::discover(&paths, Some(&root))?;
        assert_eq!(target.kind, Kind::Empty);
        let (after, result) = target.connect(&paths, Some(UTC), None, "Example");
        let error = result.err().context("unexpected initialization")?;
        assert_eq!(SetupIssue::classify(&error), Some(expected));
        let text = mcbtodo_desktop::setup_error(&error, false);
        assert!(text.contains(hint));
        assert!(!text.contains("private-canary") && !text.contains(home.path().to_str().unwrap()));
        assert_eq!(after.kind, Kind::Empty);
        assert!(!root.try_exists()?);
        Ok(())
    };
    // ENOTDIR is deterministic even for privileged CI users.
    let dir = home.path().join(".config/systemd");
    fs::create_dir_all(&dir)?;
    let path = dir.join("user");
    fs::write(&path, "private-canary")?;
    check(SetupIssue::UnitRead, "读取权限")?;
    assert_eq!(fs::read_to_string(&path)?, "private-canary");
    fs::remove_file(&path)?;
    fs::create_dir(&path)?;
    let unit = path.join("mcbtodo-daemon.service");
    fs::write(&unit, "ExecStart=private-canary")?;
    check(SetupIssue::UnitMismatch, "启动命令")?;
    assert_eq!(fs::read_to_string(unit)?, "ExecStart=private-canary");
    Ok(())
}
