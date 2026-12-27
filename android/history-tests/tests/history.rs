//! Exercise the GPUI owner's cold backup and restore with current, temporary workspaces.
//! Only the host snapshot path runs here. Android tests exercise the live owner and SAF.

use anyhow::{Result, ensure};
use mcbtodo_android_owner::handoff;
use mcbtodo_android_transfer::policy::{
    Action, Document, Flow, OwnerFailure, Problem, export_archive,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

const VAULT: &str = ".mcbtodo/vault";
const INPUT: &str = "workspace.in.tar";
const OUTPUT: &str = "workspace.out.tar";

fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .mode(0o600)
        .open(path)?
        .write_all(bytes)?;
    Ok(())
}

fn call(files: &Path, request: Value, expected: bool) -> Result<Value> {
    let response: Value = serde_json::from_str(&handoff(files, &request.to_string()))?;
    ensure!(response["ok"] == expected, "unexpected handoff result");
    if !expected {
        ensure!(response.get("error").is_none());
        ensure!(OwnerFailure::from_reply(&response) != OwnerFailure::Unknown);
    }
    Ok(response)
}

fn prepare(files: &Path) -> Result<Value> {
    call(files, json!({"op":"prepare","pending":null}), true)
}

fn board(files: &Path, request: Value) -> Result<Value> {
    let reply = mcbtodo_mobile::dispatch(&files.join(VAULT), &request.to_string());
    let view: Value = serde_json::from_str(&reply)?;
    ensure!(view["ok"] == true, "{view}");
    Ok(view)
}

fn populated(files: &Path) -> Result<Value> {
    assert_eq!(prepare(files)?["status"], "fresh");
    let mut view = board(files, json!({"op":"list"}))?;
    for (title, id) in [
        ("First", "73d469dc-69af-40a5-984e-962eb987272c"),
        ("Second", "ba5df9fc-3d07-40b7-bbb8-1ffacf4cef92"),
    ] {
        view = board(
            files,
            json!({
                "op":"add","title":title,"request_id":id,"cursor":view["cursor"]
            }),
        )?;
    }
    assert_eq!(view["items"].as_array().unwrap().len(), 2);
    Ok(view)
}

fn snapshot(files: &Path) -> Result<Vec<u8>> {
    let result = call(files, json!({"op":"backup"}), true)?;
    let bytes = fs::read(files.join(OUTPUT))?;
    assert_eq!(result["count"], 2);
    assert_eq!(result["sha256"], hex::encode(Sha256::digest(&bytes)));
    Ok(bytes)
}

fn stage(files: &Path, bytes: &[u8]) -> Result<Value> {
    write_new(&files.join(INPUT), bytes)?;
    let view = call(files, json!({"op":"import","pending":null}), true)?;
    // The picker adapter discards its private input copy before approval.
    fs::remove_file(files.join(INPUT))?;
    assert_eq!(prepare(files)?, view);
    assert_eq!(view["status"], "review");
    assert_eq!(view["imported"], true);
    assert_eq!(view["count"], 2);
    let digest = hex::encode(Sha256::digest(bytes));
    assert_eq!(view["sha256"], digest);
    ensure!(
        view["token"]
            .as_str()
            .is_some_and(|token| !token.is_empty())
    );
    let message = view["message"].as_str().unwrap();
    ensure!(message.contains("正式版备份") && message.contains(&digest));
    assert_eq!(view.get("pending"), Some(&Value::Null));
    assert_eq!(view["receipt"], "none");
    assert_eq!(view["source"]["root"], view["target"]["root"]);
    assert_ne!(view["source"]["epoch"], view["target"]["epoch"]);
    assert!(!files.join(VAULT).try_exists()?);
    Ok(view)
}

#[test]
fn fresh_requires_unambiguous_state_and_a_readable_request_field() -> Result<()> {
    let private = tempfile::tempdir()?;
    let files = private.path();
    assert_eq!(prepare(files)?["status"], "fresh");
    for request in [
        json!({"op":"prepare","has_history":true,"pending":null}),
        json!({"op":"prepare","pending":1}),
        json!({"op":"prepare"}),
        json!({"op":"prepare","pending":"unresolved"}),
    ] {
        call(files, request, false)?;
    }
    write_new(&files.join("workspace.selected"), b"bad selection")?;
    call(files, json!({"op":"prepare","pending":null}), false)?;
    assert!(!files.join(VAULT).try_exists()?);
    Ok(())
}

#[test]
fn damaged_input_cannot_publish_or_generate_a_backup() -> Result<()> {
    for data in [&b""[..], &b"truncated"[..], &[0u8; 1024][..]] {
        let private = tempfile::tempdir()?;
        let files = private.path();
        write_new(&files.join(INPUT), data)?;
        for request in [
            json!({"op":"import","pending":null}),
            json!({"op":"prepare","pending":null}),
            json!({"op":"backup"}),
        ] {
            call(files, request, false)?;
        }
        assert_eq!(fs::read(files.join(INPUT))?, data);
        for name in [OUTPUT, VAULT, ".mcbtodo/android-handoff"] {
            assert!(!files.join(name).try_exists()?);
        }
    }
    Ok(())
}

#[test]
fn pending_writes_block_backup_and_import_cannot_overwrite_a_live_root() -> Result<()> {
    let private = tempfile::tempdir()?;
    let files = private.path();
    let before = populated(files)?;
    let journal = files.join(".mcbtodo/state/desktop-daily-other-window");
    write_new(&journal, b"pending\n")?;
    let denied = call(files, json!({"op":"backup"}), false)?;
    let mut external = External::default();
    let done = export_archive(files, Flow::Backup, denied, &mut external);
    assert_eq!(
        done.action,
        Action::Failed(Problem::Owner(OwnerFailure::Pending))
    );
    assert!(external.opens.is_empty());
    assert_eq!(fs::read(&journal)?, b"pending\n");
    assert!(!files.join(OUTPUT).try_exists()?);
    fs::remove_file(journal)?;
    let bytes = snapshot(files)?;
    write_new(&files.join(INPUT), &bytes)?;
    call(files, json!({"op":"import","pending":null}), false)?;
    assert_eq!(board(files, json!({"op":"list"}))?, before);
    assert_eq!(fs::read(files.join(INPUT))?, bytes);
    Ok(())
}

#[test]
fn same_version_restore_binds_approval_and_keeps_only_confirmed_history() -> Result<()> {
    let source = tempfile::tempdir()?;
    let before = populated(source.path())?;
    let bytes = snapshot(source.path())?;
    let dest = tempfile::tempdir()?;
    let files = dest.path();
    // A restart may find the private input before the picker calls import.
    write_new(&files.join(INPUT), &bytes)?;
    let first = prepare(files)?;
    assert_eq!(first["status"], "review");
    assert_eq!(first["sha256"], hex::encode(Sha256::digest(&bytes)));
    assert_eq!(prepare(files)?, first);
    assert!(!files.join(VAULT).try_exists()?);
    let cancelled = call(files, json!({"op":"cancel","token":first["token"]}), true)?;
    assert_eq!(cancelled["status"], "fresh");
    assert!(!files.join(INPUT).try_exists()?);
    assert_eq!(prepare(files)?["status"], "fresh");
    assert!(!files.join(".mcbtodo/android-handoff").try_exists()?);
    let view = stage(files, &bytes)?;
    assert_eq!(view["history_count"], 0);
    assert_ne!(view["token"], first["token"]);
    assert_eq!(
        view["source"],
        serde_json::from_str::<Value>(before["cursor"].as_str().unwrap())?
    );
    let confirm =
        |v: &Value, pending: Value| json!({"op":"confirm","token":v["token"],"pending":pending});
    call(files, confirm(&first, Value::Null), false)?;
    call(files, confirm(&view, json!("unresolved")), false)?;
    let mut changed = confirm(&view, Value::Null);
    changed["has_history"] = json!(true);
    call(files, changed, false)?;
    assert_eq!(prepare(files)?, view);
    assert_eq!(call(files, json!({"op":"review"}), true)?, view);
    assert!(!files.join(VAULT).try_exists()?);
    assert_eq!(
        call(files, confirm(&view, Value::Null), true)?["status"],
        "ready"
    );
    call(files, json!({"op":"cancel","token":view["token"]}), false)?;
    for _ in 0..2 {
        assert_eq!(prepare(files)?["status"], "ready");
    }
    let approved = call(files, json!({"op":"review"}), true)?;
    assert_eq!(approved["status"], "ready");
    for key in [
        "token",
        "source",
        "target",
        "sha256",
        "history_count",
        "count",
        "receipt",
        "pending",
    ] {
        assert_eq!(
            approved.get(key),
            view.get(key),
            "{key} changed after approval"
        );
    }
    let restored = board(files, json!({"op":"list"}))?;
    assert_eq!(restored["items"], before["items"]);
    assert_eq!(
        view["target"],
        serde_json::from_str::<Value>(restored["cursor"].as_str().unwrap())?
    );
    let next = tempfile::tempdir()?;
    let again = stage(next.path(), &snapshot(files)?)?;
    assert_eq!(again["history_count"], 1);
    assert_eq!(again["source"], view["target"]);
    assert_eq!(board(source.path(), json!({"op":"list"}))?, before);
    assert_eq!(fs::read(source.path().join(OUTPUT))?, bytes);
    Ok(())
}

#[derive(Default)]
struct External {
    opens: Vec<char>,
    bytes: Vec<u8>,
}

impl Document for External {
    fn read<T>(&mut self, read: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        self.opens.push('r');
        read(&mut self.bytes.as_slice())
    }
    fn write<T>(&mut self, write: impl FnOnce(&mut dyn Write) -> Result<T>) -> Result<T> {
        self.opens.push('w');
        write(&mut self.bytes)
    }
}

#[test]
fn real_owner_archive_reaches_the_backup_panel_and_an_independent_import() -> Result<()> {
    let source = tempfile::tempdir()?;
    let files = source.path();
    let before = populated(files)?;
    let receipt = call(files, json!({"op":"backup"}), true)?;
    let expected = fs::read(files.join(OUTPUT))?;
    let digest = hex::encode(Sha256::digest(&expected));
    let mut external = External::default();
    let done = export_archive(files, Flow::Backup, receipt, &mut external);
    assert_eq!(external.opens, ['r', 'w', 'r']);
    assert_eq!(external.bytes, expected);
    assert!(!files.join(OUTPUT).try_exists()?);
    assert!(!done.cleanup_pending);
    assert_eq!(done.action, Action::Saved(digest.clone(), Some(2)));
    let panel = done.panel(Flow::Backup, false)?;
    assert_eq!(panel.actions, [("完成", Action::Close)]);
    assert!(panel.message.contains(&digest));
    let fresh = tempfile::tempdir()?;
    let review = stage(fresh.path(), &external.bytes)?;
    assert_eq!(review["sha256"], digest);
    assert_eq!(board(files, json!({"op":"list"}))?, before);
    Ok(())
}
