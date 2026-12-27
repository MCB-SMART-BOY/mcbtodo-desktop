//! Linux integration tests for the same Rust handoff used by the GPUI APK.
//! All operations target temporary copies of explicit synthetic fixtures.
//! Platform picker callbacks, shared-preference I/O, and the live Android
//! Resident are outside this suite. This uses the offline snapshot path.

use anyhow::{Context, Result, ensure};
use mcbtodo_android_owner::handoff;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    io::{Read, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

const VAULT: &str = ".mcbtodo/vault";
const MANIFEST: &str = ".mcb/manifest.toml";
const INPUT: &str = "workspace.in.tar";
const OUTPUT: &str = "workspace.out.tar";
const RECORD: &str = "android-handoff.json";

fn samples(var: &str) -> Result<PathBuf> {
    let path = PathBuf::from(
        env::var_os(var).with_context(|| format!("supply {var} with synthetic history samples"))?,
    );
    ensure!(
        path.is_dir() && path.is_absolute(),
        "{var} must be an absolute sample directory"
    );
    Ok(path)
}
fn read_regular(source: &Path) -> Result<Vec<u8>> {
    ensure!(
        fs::symlink_metadata(source)?.is_file(),
        "non-regular sample"
    );
    Ok(fs::read(source)?)
}
fn write_new(path: &Path, data: &[u8]) -> Result<()> {
    fs::OpenOptions::new()
        .write(true)
        .mode(0o600)
        .create_new(true)
        .open(path)?
        .write_all(data)?;
    Ok(())
}
fn copy_sample(from: &Path, to: &Path) -> Result<()> {
    ensure!(
        fs::symlink_metadata(from)?.is_dir(),
        "not a sample directory"
    );
    fs::DirBuilder::new().mode(0o700).create(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let dest = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_sample(&entry.path(), &dest)?;
        } else {
            write_new(&dest, &read_regular(&entry.path())?)?;
        }
    }
    Ok(())
}
fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn tree(root: &Path) -> Result<BTreeMap<PathBuf, String>> {
    let mut out = BTreeMap::new();
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            out.extend(tree(&entry.path())?);
        } else {
            out.insert(entry.path(), digest(&read_regular(&entry.path())?));
        }
    }
    Ok(out)
}
fn call(files: &Path, request: Value, success: bool) -> Result<Value> {
    let response: Value = serde_json::from_str(&handoff(files, &request.to_string()))?;
    ensure!(
        response["ok"] == success,
        "operation {} expected ok={success}, got {response}",
        request["op"]
    );
    if !success {
        ensure!(response["error"].as_str().is_some_and(|s| !s.is_empty()));
    }
    Ok(response)
}
fn ok(files: &Path, request: Value) -> Result<Value> {
    call(files, request, true)
}
fn reject(files: &Path, request: Value) -> Result<()> {
    call(files, request, false)?;
    Ok(())
}
fn prepare(pending: Option<&str>) -> Value {
    json!({"op":"prepare","pending":pending})
}
fn confirm(review: &Value, pending: Option<&str>) -> Value {
    json!({"op":"confirm","token":review["token"],"pending":pending})
}
fn import() -> Value {
    json!({"op":"import","pending":null})
}
fn report(files: &Path) -> Result<Value> {
    ok(files, json!({"op":"review"}))
}
fn message(view: &Value) -> Result<&str> {
    view["message"].as_str().context("review text absent")
}
fn review(files: &Path, view: &Value, count: u64) -> Result<()> {
    assert_eq!(view["status"], "review");
    assert_eq!(view["count"], count);
    ensure!(
        view["token"]
            .as_str()
            .is_some_and(|token| !token.is_empty())
    );
    ensure!(
        view["source"]["root"].is_string()
            && view["source"]["epoch"].is_string()
            && view["target"]["epoch"].is_string()
    );
    assert_eq!(view["source"]["root"], view["target"]["root"]);
    assert_ne!(view["source"]["epoch"], view["target"]["epoch"]);
    ensure!(!files.join(VAULT).try_exists()?);
    Ok(())
}
fn publish(files: &Path, view: &Value, pending: Option<&str>) -> Result<Value> {
    assert_eq!(ok(files, confirm(view, pending))?["status"], "ready");
    ensure!(files.join(VAULT).join(MANIFEST).is_file());
    for _ in 0..2 {
        assert_eq!(ok(files, prepare(pending))?["status"], "ready");
    }
    let record = report(files)?;
    assert_eq!(record["status"], "ready");
    for key in [
        "token",
        "source",
        "target",
        "pending",
        "receipt",
        "count",
        "sha256",
        "selection",
        "history_count",
    ] {
        assert_eq!(record[key], view[key], "{key} changed after publication");
    }
    Ok(record)
}

// The released-owner fixture generator writes exactly one pending string.
// This reader does not implement the app's runtime preference policy.
fn fixture(files: &Path, version: &str, outcome: &str) -> Result<String> {
    let source = samples("MCB_ANDROID_DEVICE_SAMPLES")?.join(format!("{version}-{outcome}"));
    let xml = read_regular(&source.join("shared_prefs/decisions.xml"))?;
    let document = roxmltree::Document::parse(std::str::from_utf8(&xml)?)?;
    ensure!(document.root_element().has_tag_name("map"));
    let mut strings = document
        .root_element()
        .children()
        .filter(|n| n.is_element());
    let first = strings.next().context("missing sample preference")?;
    ensure!(
        first.has_tag_name("string")
            && first.attribute("name") == Some("pending")
            && strings.next().is_none()
    );
    let pending = first.text().context("empty sample request")?.to_owned();
    let request: Value = serde_json::from_str(&pending)?;
    ensure!(request["op"] == "add" && request["request_id"].is_string());
    copy_sample(&source.join("files/workspace"), &files.join("workspace"))?;
    Ok(pending)
}
fn native(files: &Path, version: &str, matched: bool) -> Result<Value> {
    let outcome = if matched { "matched" } else { "missing" };
    let pending = fixture(files, version, outcome)?;
    let request: Value = serde_json::from_str(&pending)?;
    let original = files.join("workspace");
    let before = tree(&original)?;
    let view = ok(files, prepare(Some(&pending)))?;
    review(files, &view, if matched { 2 } else { 1 })?;
    assert_eq!(view["imported"], false);
    assert_eq!(view["receipt"][outcome], request["request_id"]);
    assert_eq!(view["pending"], pending);
    assert!(message(&view)?.contains(&pending));
    assert!(message(&view)?.contains(if matched {
        "与回执相符"
    } else {
        "未查到请求"
    }));
    assert_eq!(ok(files, prepare(Some(&pending)))?, view);
    let record = publish(files, &view, Some(&pending))?;
    assert_eq!(tree(&original)?, before);
    Ok(record)
}

#[test]
fn fresh_declines_missing_history_invalid_pending_and_bad_selection() -> Result<()> {
    let private = tempfile::tempdir()?;
    let files = private.path();
    assert_eq!(ok(files, prepare(None))?["status"], "fresh");
    reject(
        files,
        json!({"op":"prepare","has_history":true,"pending":null}),
    )?;
    reject(files, json!({"op":"prepare","pending":1}))?;
    reject(files, json!({"op":"prepare"}))?;
    reject(files, prepare(Some("old request without a workspace")))?;
    write_new(&files.join("workspace.selected"), b"bad selection")?;
    reject(files, prepare(None))?;
    assert!(!files.join(VAULT).try_exists()?);
    Ok(())
}

#[test]
#[ignore = "run cargo xtask test-upgrade with both sample roots"]
fn all_three_released_owners_keep_matched_and_missing_receipts() -> Result<()> {
    let mut requests = BTreeSet::new();
    for version in ["0.1.0", "0.2.0", "0.2.1"] {
        for matched in [true, false] {
            let private = tempfile::tempdir()?;
            let record = native(private.path(), version, matched)
                .with_context(|| format!("android-v{version}, matched={matched}"))?;
            ensure!(
                requests.insert(
                    record["pending"]
                        .as_str()
                        .context("missing pending")?
                        .to_owned()
                ),
                "duplicate owner sample at {version} matched={matched}"
            );
            println!(
                "android-v{version} matched={matched}, {} work items, retained original and two reopen checks",
                record["count"]
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "run cargo xtask test-upgrade with both sample roots"]
fn approval_is_bound_to_the_exact_reviewed_request() -> Result<()> {
    let private = tempfile::tempdir()?;
    let files = private.path();
    let pending = fixture(files, "0.2.1", "matched")?;
    let original = tree(&files.join("workspace"))?;
    let view = ok(files, prepare(Some(&pending)))?;
    let mut edited: Value = serde_json::from_str(&pending)?;
    edited["title"] = json!("换过内容");
    reject(files, confirm(&view, Some(&edited.to_string())))?;
    reject(files, confirm(&view, None))?;
    assert_eq!(report(files)?, view);
    assert_eq!(tree(&files.join("workspace"))?, original);
    review(files, &view, 2)?;
    publish(files, &view, Some(&pending))?;
    Ok(())
}

fn header(bytes: &[u8]) -> Result<Value> {
    let mut archive = tar::Archive::new(bytes);
    let mut entries = archive.entries()?;
    let mut first = entries.next().context("no migration record")??;
    ensure!(first.path()?.as_ref() == Path::new(RECORD) && first.header().entry_type().is_file());
    let mut data = Vec::new();
    first.read_to_end(&mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
fn exported(files: &Path, op: &str, count: u64) -> Result<Vec<u8>> {
    let result = ok(files, json!({"op":op}))?;
    let bytes = read_regular(&files.join(OUTPUT))?;
    assert_eq!(result["count"], count);
    assert_eq!(result["sha256"], digest(&bytes));
    assert!(!bytes.is_empty());
    Ok(bytes)
}
fn import_review(files: &Path, bytes: &[u8], count: u64) -> Result<Value> {
    write_new(&files.join(INPUT), bytes)?;
    let view = ok(files, import())?;
    review(files, &view, count)?;
    let sha = digest(bytes);
    assert_eq!(view["sha256"], sha);
    assert_eq!(view["imported"], true);
    assert!(message(&view)?.contains(&sha));
    // Model the shell disposing of its private incoming copy after staging.
    // No platform file picker, provider or user document is involved.
    fs::remove_file(files.join(INPUT))?;
    assert_eq!(ok(files, prepare(None))?, view);
    Ok(view)
}

#[test]
#[ignore = "run cargo xtask test-upgrade with both sample roots"]
fn lab_export_resume_cancel_and_retry_reject_previous_approval() -> Result<()> {
    let lab = tempfile::tempdir()?;
    let files = lab.path();
    assert_eq!(ok(files, prepare(None))?["status"], "fresh");
    let source = samples("MCB_ANDROID_DEVICE_SAMPLES")?.join("0.2.1-matched/files/workspace");
    copy_sample(&source, &files.join(VAULT))?;
    let prior = tree(&files.join(VAULT))?;
    let bytes = exported(files, "export_lab", 2)?;
    assert_eq!(header(&bytes)?["source"]["package"], "lab");
    let target = tempfile::tempdir()?;
    let dest = target.path();
    write_new(&dest.join(INPUT), &bytes)?;
    let first = ok(dest, prepare(None))?;
    review(dest, &first, 2)?;
    assert_eq!(first["sha256"], digest(&bytes));
    assert_eq!(ok(dest, prepare(None))?, first);
    let cancelled = ok(dest, json!({"op":"cancel","token":first["token"]}))?;
    assert_eq!(cancelled["status"], "fresh");
    assert!(!dest.join(INPUT).try_exists()?);
    assert!(!dest.join(VAULT).try_exists()?);
    let second = import_review(dest, &bytes, 2)?;
    assert!(message(&second)?.contains(".desktop.lab"));
    assert_ne!(first["token"], second["token"]);
    reject(dest, confirm(&first, None))?;
    assert!(!dest.join(VAULT).try_exists()?);
    publish(dest, &second, None)?;
    assert_eq!(tree(&files.join(VAULT))?, prior);
    Ok(())
}

#[test]
#[ignore = "run cargo xtask test-upgrade with both sample roots"]
fn two_historical_preview_owners_keep_selected_copy_and_matching_receipt() -> Result<()> {
    let mut digests = BTreeSet::new();
    for version in ["phase3", "phase4"] {
        let private = tempfile::tempdir()?;
        let files = private.path();
        let bytes =
            read_regular(&samples("MCB_PREVIEW_SAMPLES")?.join(format!("{version}-handoff.tar")))?;
        let metadata = header(&bytes)?;
        ensure!(digests.insert(digest(&bytes)), "duplicate preview archive");
        let source = &metadata["source"];
        assert_eq!(source["package"], "preview");
        let pending = source["decisions"]["pending"]
            .as_str()
            .context("preview request absent")?;
        let request: Value = serde_json::from_str(pending)?;
        ensure!(request["request_id"].is_string());
        let view = import_review(files, &bytes, 2)?;
        assert_eq!(view["pending"], pending);
        assert_eq!(view["receipt"]["matched"], request["request_id"]);
        assert!(message(&view)?.contains(".preview") && message(&view)?.contains("与回执相符"));
        assert_eq!(view["selection"], source["selection"]);
        assert!(view["selection"]["current"]["Copy"].is_string());
        assert_eq!(view["selection"]["history"][0], "Initial");
        publish(files, &view, None)?;
        println!(
            "{version} retained selected copy, history and receipt, sha256={}",
            digest(&bytes)
        );
    }
    Ok(())
}

#[test]
#[ignore = "run cargo xtask test-upgrade with both sample roots"]
fn formal_cold_backup_restores_only_to_fresh_and_reexports_read_only_history() -> Result<()> {
    let first = tempfile::tempdir()?;
    let files = first.path();
    let record = native(files, "0.2.1", true)?;
    let bytes = exported(files, "backup", 2)?;
    let prior = read_regular(&files.join(VAULT).join(MANIFEST))?;
    write_new(&files.join(INPUT), &bytes)?;
    reject(files, import())?;
    assert_eq!(read_regular(&files.join(VAULT).join(MANIFEST))?, prior);
    fs::remove_file(files.join(INPUT))?;
    let second = tempfile::tempdir()?;
    let dest = second.path();
    let view = import_review(dest, &bytes, 2)?;
    assert!(message(&view)?.contains("正式版备份"));
    assert_eq!(view["history_count"], 1);
    assert!(view["pending"].is_null());
    assert_eq!(view["source"], record["target"]);
    publish(dest, &view, None)?;
    let repeated = header(&exported(dest, "backup", 2)?)?;
    let source = &repeated["source"];
    assert_eq!(source["package"], "gpui");
    assert!(source["decisions"]["pending"].is_null());
    let chain = source["history"]
        .as_array()
        .context("missing read-only history")?;
    assert_eq!(chain.len(), 2);
    assert_eq!(chain[0]["package"], "native");
    assert_eq!(chain[0]["decisions"]["pending"], record["pending"]);
    assert_eq!(chain[0]["receipt"], record["receipt"]);
    assert_eq!(chain[1]["package"], "gpui");
    assert_eq!(chain[1]["sha256"], digest(&bytes));
    Ok(())
}

#[test]
fn damaged_archives_cannot_publish_or_generate_a_successful_backup() -> Result<()> {
    for data in [&b""[..], &b"truncated"[..], &[0u8; 1024][..]] {
        let private = tempfile::tempdir()?;
        let files = private.path();
        write_new(&files.join(INPUT), data)?;
        reject(files, import())?;
        reject(files, prepare(None))?;
        reject(files, json!({"op":"backup"}))?;
        reject(files, json!({"op":"export_lab"}))?;
        assert!(!files.join(OUTPUT).try_exists()?);
        assert!(!files.join(VAULT).try_exists()?);
        assert!(!files.join(".mcbtodo/android-handoff").try_exists()?);
    }
    Ok(())
}
