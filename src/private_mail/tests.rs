use super::*;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

fn owner() -> Owner {
    Owner {
        root: Id::new_v4(),
        epoch: Id::new_v4(),
        user: Id::new_v4(),
        scope: Id::new_v4(),
    }
}
fn private() -> Result<(tempfile::TempDir, Store)> {
    let dir = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    let store = Store::bind(dir.path(), owner())?;
    Ok((dir, store))
}
fn message(id: &str, revision: u64, body: &str) -> Incoming {
    Incoming {
        source: "个人摘录".into(),
        account: "影展".into(),
        id: id.into(),
        revision,
        subject: "同题".into(),
        body: body.into(),
    }
}

#[test]
fn reading_does_not_create_a_file_and_replaying_never_overwrites_a_correction() -> Result<()> {
    let (dir, store) = private()?;
    assert!(store.list()?.is_empty());
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    let old = message("场地", 1, "PRIVATE\n场地调整至二号厅。请检查投影。");
    let mut other = old.clone();
    other.account = "另一个账号".into();
    let page = vec![old.clone(), other, message("其他通知", 1, "正文")];
    assert_eq!(store.import(page.clone(), true)?, 3);
    for _ in 0..3 {
        assert_eq!(store.import(page.clone(), false)?, 0);
    }
    let entries = store.list()?;
    assert_eq!(entries.len(), 3);
    assert!(entries.iter().all(|entry| entry.status == Status::History));
    let entry = entries.iter().find(|e| e.message == old).unwrap();
    let suggestion = store.analyze(entry, "场地调整至二号厅。")?;
    assert!(suggestion.contains("二号厅") && !suggestion.contains("PRIVATE"));
    assert!(store.analyze(entry, "并不存在").is_err());
    store.save_draft(entry, "本机保留")?;
    assert!(store.mark(entry, Status::Archived).is_err());
    assert_eq!(
        store.import(vec![message("场地", 3, "更正至一号厅")], false)?,
        1
    );
    assert!(store.analyze(entry, "二号厅").is_err());
    assert_eq!(store.import(vec![message("场地", 2, "过期")], false)?, 0);
    let latest = store.list()?.remove(0);
    assert_eq!(latest.id, entry.id);
    assert_eq!(latest.message.revision, 3);
    assert_eq!(latest.status, Status::New);
    assert!(latest.previous == vec![old]);
    assert_eq!(latest.draft, "本机保留");
    assert_eq!(latest.draft_revision, Some(1));
    assert!(
        store
            .import(
                vec![
                    message("新增", 1, "不应部分落库"),
                    message("场地", 3, "冲突")
                ],
                false
            )
            .is_err()
    );
    assert_eq!(store.list()?.len(), 3);
    store.mark(&latest, Status::Later)?;
    let reopened = Store::bind(dir.path(), store.owner)?;
    assert_eq!(reopened.list()?[0].status, Status::Later);
    let export = reopened.export()?;
    assert_eq!(export.metadata()?.permissions().mode() & 0o777, 0o600);
    let saved: Snapshot = serde_json::from_slice(&fs::read(export)?)?;
    assert!(saved.entries == store.list()?);
    let prior = reopened.list()?.remove(0);
    reopened.revise(&prior, "时间更正", "时间改为 15:00")?;
    assert!(reopened.revise(&prior, "并发修订", "不应覆盖").is_err());
    let current = reopened.list()?.remove(0);
    assert_eq!(current.id, prior.id);
    assert_eq!(current.message.revision, 4);
    assert_eq!(current.previous.len(), 2);
    assert_eq!(current.draft_revision, Some(1));
    reopened.forget(&current)?;
    assert!(reopened.revise(&current, "不应恢复", "不应恢复").is_err());
    assert_eq!(store.list()?.len(), 2);
    Ok(())
}

#[test]
fn private_records_never_follow_switched_accounts_scopes_or_files() -> Result<()> {
    let (dir, store) = private()?;
    store.import(vec![message("来自本机", 1, "片段")], false)?;
    let original = store.list()?.remove(0);
    for other in [
        Owner {
            user: Id::new_v4(),
            ..store.owner
        },
        Owner {
            scope: Id::new_v4(),
            ..store.owner
        },
        Owner {
            epoch: Id::new_v4(),
            ..store.owner
        },
        Owner {
            root: Id::new_v4(),
            ..store.owner
        },
    ] {
        let wrong = Store::bind(dir.path(), other)?;
        assert!(wrong.list()?.is_empty());
        assert!(wrong.forget(&original).is_err());
    }
    let file = dir.path().join(store.filename());
    let another = dir.path().join("another");
    fs::hard_link(&file, &another)?;
    assert!(store.list().is_err());
    fs::remove_file(&another)?;
    fs::rename(&file, &another)?;
    symlink(&another, &file)?;
    assert!(store.list().is_err());
    assert!(
        store
            .import(vec![message("其他", 1, "未写")], false)
            .is_err()
    );
    assert!(Store::bind(&dir.path().join("alias"), store.owner).is_err());
    fs::remove_file(&file)?;
    fs::rename(&another, &file)?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    assert!(store.list().is_err());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    assert_eq!(store.list()?.len(), 1);
    fs::write(&file, "{}")?;
    assert!(store.import(vec![], false).is_err());
    assert_eq!(fs::read_to_string(&file)?, "{}");
    Ok(())
}

#[test]
fn racing_personal_edits_never_clobber_each_other() -> Result<()> {
    let (_dir, store) = private()?;
    store.import(vec![message("场地", 1, "甲")], false)?;
    let selection = store.list()?.remove(0);
    let barrier = std::sync::Barrier::new(2);
    let (a, b) = std::thread::scope(|s| {
        let call = |text| {
            barrier.wait();
            store.save_draft(&selection, text)
        };
        let a = s.spawn(move || call("first"));
        let b = s.spawn(move || call("second"));
        (a.join().unwrap(), b.join().unwrap())
    });
    assert_ne!(a.is_ok(), b.is_ok());
    let winner = store.list()?.remove(0);
    assert_eq!(winner.draft, if a.is_ok() { "first" } else { "second" });
    Ok(())
}

#[test]
#[ignore = "requires MCB_RUNTIME_DIR pointing to a compatible, trusted Linux core"]
fn transfer_restarts_with_a_receipt_and_no_private_text_in_shared_state() -> Result<()> {
    use mcbtodo_client::{
        Credentials,
        host::{self, WorkspacePaths},
    };
    use std::{
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };
    ensure!(
        std::env::var_os("MCB_RUNTIME_DIR").is_some()
            && std::env::var_os("MCB_SESSION").is_none()
            && std::env::var_os("MCB_VAULT").is_none()
    );
    let tmp = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(tmp.path().canonicalize()?);
    let workspace = paths.home_dir().join("workspace");
    let core = host::installed()?;
    let command = || {
        let mut c = Command::new(core.path());
        c.env_clear()
            .env("HOME", paths.home_dir())
            .arg("--vault")
            .arg(&workspace);
        c
    };
    ensure!(
        command()
            .args(["workspace", "init", "Team"])
            .stdout(Stdio::null())
            .status()?
            .success()
    );
    struct Service(Child);
    impl Drop for Service {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let mut service = Service(
        command()
            .args(["serve", "--attached"])
            .stdin(Stdio::piped())
            .spawn()?,
    );
    let until = Instant::now() + Duration::from_secs(8);
    loop {
        ensure!(service.0.try_wait()?.is_none(), "test resident exited");
        match host::connect(&paths, Some(&workspace), Credentials::from_env()?) {
            Ok(_) => break,
            Err(e) if Instant::now() >= until => return Err(e.into()),
            Err(_) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let open = || Desk::calendar(&paths, workspace.clone(), chrono_tz::UTC, None, None);
    let mut desk = open()?;
    let mut peer = open()?;
    let store = Store::open(&paths.state_dir(), &desk)?;
    let start = desk.view.cursor.seq;
    let original = message("private-label", 1, "PRIVATE_MESSAGE\n请核对二号厅。");
    store.import(vec![original], false)?;
    let original = store.list()?.remove(0);
    store.save_draft(&original, "PRIVATE_DRAFT")?;
    let original = store.list()?.remove(0);
    assert!(
        store
            .capture(&mut desk, &original, "错选", "禁止提交")
            .is_err()
    );
    assert_eq!(desk.view.cursor.seq, start);
    let excerpt = "请核对二号厅。";
    let capture = |d: &mut Desk| store.capture(d, &original, excerpt, "确认会场");
    std::thread::scope(|s| {
        let other = s.spawn(|| capture(&mut peer));
        let first = capture(&mut desk);
        let second = other.join().unwrap();
        assert_ne!(first.is_ok(), second.is_ok(), "{first:?} / {second:?}");
    });
    desk.refresh()?;
    assert_eq!(desk.view.cursor.seq, start + 1);
    let env = desk.environment()?;
    assert_eq!(env.items.len(), 1);
    let row = &env.items[0];
    assert_eq!(row.title, "确认会场");
    assert!(row.inbox);
    let work = row.id;
    let current = store.list()?.remove(0);
    assert_eq!(current.decisions.len(), 1);
    assert_eq!(current.decisions[0].work, work);
    assert_eq!(current.decisions[0].state, Delivery::Shared);
    assert!(
        store
            .capture(&mut desk, &current, excerpt, "阻止重复提交")
            .is_err()
    );

    store.import(vec![message("private-label", 2, "更正至一号厅")], false)?;
    let changed = store.list()?.remove(0);
    assert_eq!(changed.draft_revision, Some(1));
    assert_eq!(changed.decisions[0].revision, 1);
    assert!(
        store
            .link(&mut desk, &changed, "更正", Id::new_v4())
            .is_err()
    );
    store.link(&mut desk, &changed, "更正", work)?;
    let linked = store.list()?.remove(0);
    assert_eq!(linked.decisions[1].state, Delivery::Linked);
    store.unlink(&linked, &linked.decisions[1])?;
    assert_eq!(desk.view.cursor.seq, start + 1);

    // End the client after the confirmed request, before settling its
    // separate record. Reopen the original personal store after a correction.
    let changed = store.list()?.remove(0);
    desk.capture_inbox_checked(
        desk.scope,
        &desk.view.cursor.clone(),
        "确认设备",
        |id, pending| store.reserve(&changed, "更正", id, pending),
    )?;
    drop(desk);
    drop(peer);
    drop(store);
    let mut desk = open()?;
    let store = Store::open(&paths.state_dir(), &desk)?;
    store.import(vec![message("private-label", 3, "取消场地调整")], false)?;
    let latest = store.list()?.remove(0);
    assert_eq!(latest.decisions[1].state, Delivery::Pending);
    assert!(
        store
            .capture(&mut desk, &latest, "取消", "禁止未决重派")
            .is_err()
    );
    store.reconcile(&mut desk, &latest)?;
    let latest = store.list()?.remove(0);
    assert_eq!(latest.decisions[1].state, Delivery::Shared);
    assert_eq!(latest.decisions[1].revision, 2);
    assert_eq!(latest.message.revision, 3);
    store.forget(&latest)?;
    desk.refresh()?;
    assert_eq!(desk.view.cursor.seq, start + 2);
    assert_eq!(desk.environment()?.items.len(), 2);
    assert!(store.list()?.is_empty());
    let shown = command().args(["workspace", "show"]).output()?;
    ensure!(shown.status.success());
    let shared = String::from_utf8(shown.stdout)?;
    assert!(shared.contains("确认设备") && shared.contains("确认会场"));
    for private in [
        "private-label",
        "PRIVATE_MESSAGE",
        "PRIVATE_DRAFT",
        excerpt,
        "更正",
        "取消场地调整",
    ] {
        assert!(!shared.contains(private));
    }
    println!(
        "PASS two windows, one claim, correction, private link, crash boundary, original receipt, 2 public titles and no private text"
    );
    Ok(())
}

#[test]
fn two_windows_keeping_the_same_selection_reuse_the_original_receipt_chain() -> Result<()> {
    let (_dir, store) = private()?;
    let other = store.clone();
    let mut a = message("first", 1, "同一选段");
    let id = store.keep_selection(a.clone())?;
    a.id = "another-click".into();
    assert_eq!(other.keep_selection(a.clone())?, id);
    let entry = store.list()?.remove(0);
    store.revise(&entry, "更正", "完整选段")?;
    assert!(other.keep_selection(a).is_err());
    assert_eq!(store.list()?.len(), 1);
    Ok(())
}
