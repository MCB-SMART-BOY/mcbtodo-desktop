use super::*;
use std::{fs, io};
use tempfile::tempdir;

#[test]
fn fresh_choices_never_skip_review_or_overwrite_history() {
    let buttons = panel(Action::Choose, Flow::Gate, false).unwrap().actions;
    assert_eq!(buttons[0].1, Action::Open(true));
    assert_eq!(buttons[1].1, Action::Pick);
    assert_eq!(buttons[2].1, Action::Close);
    for other in [Flow::Backup, Flow::Lab] {
        assert!(panel(Action::Choose, other, false).is_err());
    }
    for op in [Op::Import, Op::Cancel, Op::Backup, Op::Lab] {
        assert!(check_reply(op, json!({"ok":true,"status":"ready"}), None).is_err());
    }
    let error = check_reply(
        Op::Prepare,
        json!({"ok":false,"error":"retain pending","status":"fresh"}),
        None,
    )
    .unwrap();
    let screen = panel(error, Flow::Gate, false).unwrap();
    assert!(
        screen
            .actions
            .iter()
            .all(|(_, a)| !matches!(a, Action::Open(_) | Action::Discard | Action::Pick))
    );
}

#[test]
fn pending_bytes_and_challenge_are_preserved_without_automatic_retry() {
    let pending = " { \"命令\": \"请核对🙂\" } \n";
    for op in [Op::Prepare, Op::Import, Op::Confirm] {
        let token = (op == Op::Confirm).then_some("abc");
        let req: Value =
            serde_json::from_str(&op.request(token, Some(pending), true).unwrap()).unwrap();
        assert_eq!(req["pending"], pending);
        assert_eq!(req["has_history"], true);
        assert_eq!(req["token"].as_str(), token);
    }
    for op in [Op::Confirm, Op::Cancel] {
        assert!(op.request(None, None, false).is_err());
        assert!(op.request(Some(""), None, false).is_err());
    }
    assert!(Op::Prepare.request(Some("stale"), None, false).is_err());
    for op in [Op::Backup, Op::Lab] {
        let req = op.request(None, Some(pending), true).unwrap();
        assert!(!req.contains("pending"));
    }
}

#[test]
fn import_requires_matching_digest_and_review_token() {
    let mut reply = json!({"ok":true,"status":"review","token":"a","message":"核对","imported":true,"sha256":"file"});
    for digest in [None, Some("other")] {
        assert!(check_reply(Op::Import, reply.clone(), digest).is_err());
    }
    let action = check_reply(Op::Import, reply.clone(), Some("file")).unwrap();
    let buttons = panel(action, Flow::Gate, false).unwrap().actions;
    assert_eq!(buttons[0].1, Action::Check(Op::Confirm, Some("a".into())));
    assert_eq!(buttons[1].1, Action::Close);
    assert_eq!(buttons[2].1, Action::Check(Op::Cancel, Some("a".into())));
    reply["imported"] = json!(false);
    assert!(check_reply(Op::Import, reply.clone(), Some("file")).is_err());
    let legacy = check_reply(Op::Prepare, reply.clone(), None).unwrap();
    assert_eq!(panel(legacy, Flow::Gate, true).unwrap().actions.len(), 2);
    reply["token"] = json!("");
    assert!(check_reply(Op::Prepare, reply, None).is_err());
}

#[test]
fn malformed_preferences_cannot_masquerade_as_an_empty_store() {
    for good in [
        "<map />",
        "<?xml version='1.0' encoding='utf-8' standalone='yes' ?>\n<map>\n</map>\n",
    ] {
        verify_empty_map(good).unwrap();
    }
    for bad in [
        "",
        "<map>",
        "<map><string name='pending'>x</string></map>",
        "<map><!--lost--></map>",
        "<map>pending</map>",
        "<map hidden='true'/>",
        "<map xmlns='invalid'/>",
        "<other/>",
        "<map/><map/>",
    ] {
        assert!(verify_empty_map(bad).is_err(), "{bad}");
    }
}

#[test]
fn interrupted_staging_never_replaces_existing_files() {
    let dir = tempdir().unwrap();
    let f = dir.path().join(INPUT);
    assert!(stage(dir.path(), &mut Provider::default()).is_err());
    assert!(!f.exists());
    let original = b"original";
    let sha = stage(
        dir.path(),
        &mut Provider {
            bytes: original.to_vec(),
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(sha, hex::encode(Sha256::digest(original)));
    assert!(
        stage(
            dir.path(),
            &mut Provider {
                bytes: b"replacement".to_vec(),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert_eq!(fs::read(f).unwrap(), original);
    let p = panel(Action::Failed(Problem::Local), Flow::Gate, true).unwrap();
    assert_eq!(p.actions[2].1, Action::DiscardQuestion);
    assert!(panel(Action::DiscardQuestion, Flow::Gate, false).is_err());
    let p = panel(Action::DiscardQuestion, Flow::Gate, true).unwrap();
    assert_eq!(p.actions[1].1, Action::Close);
}

#[cfg(unix)]
#[test]
fn staging_rejects_dangling_links() {
    let dir = tempdir().unwrap();
    let link = dir.path().join(INPUT);
    let dest = dir.path().join("other");
    std::os::unix::fs::symlink(&dest, link).unwrap();
    assert!(
        stage(
            dir.path(),
            &mut Provider {
                bytes: b"input".to_vec(),
                ..Default::default()
            }
        )
        .is_err()
    );
    assert!(!dest.exists());
}

#[test]
fn streaming_limit_includes_the_last_byte_but_rejects_overflow_and_empty_input() {
    assert_eq!(LIMIT, 256 * 1024 * 1024);
    let limit = 32769;
    let mut sink = Vec::new();
    copy_hash(io::repeat(1).take(limit), &mut sink, limit).unwrap();
    assert_eq!(sink.len(), limit as usize);
    assert!(copy_hash(io::repeat(1).take(limit + 1), io::sink(), limit).is_err());
    assert!(copy_hash(io::empty(), io::sink(), limit).is_err());
}

#[derive(Default)]
struct Provider {
    bytes: Vec<u8>,
    opens: Vec<char>,
    close_error: bool,
    read_close_error: bool,
    readback_close_error: bool,
    corrupt: bool,
}
impl Document for Provider {
    fn read<T>(&mut self, f: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        self.opens.push('r');
        let value = f(&mut self.bytes.as_slice())?;
        ensure!(
            !self.read_close_error && !(self.readback_close_error && self.opens.len() == 3),
            "read close failed: content://private/SECRET"
        );
        Ok(value)
    }
    fn write<T>(&mut self, f: impl FnOnce(&mut dyn Write) -> Result<T>) -> Result<T> {
        self.opens.push('w');
        let value = f(&mut self.bytes)?;
        if self.close_error {
            bail!("close failed")
        }
        if self.corrupt {
            self.bytes.pop();
        }
        Ok(value)
    }
}

#[test]
fn provider_must_be_empty_and_acknowledge_close_and_identical_readback() {
    let dir = tempdir().unwrap();
    let out = dir.path().join(OUTPUT);
    let source = b"original";
    fs::write(&out, source).unwrap();
    let hash = hex::encode(Sha256::digest(source));
    let mut ok = Provider::default();
    assert_eq!(
        send(&fs::File::open(&out).unwrap(), &mut ok, "mismatch")
            .unwrap_err()
            .issue,
        FileIssue::Source
    );
    assert!(ok.opens.is_empty());
    send(&fs::File::open(&out).unwrap(), &mut ok, &hash).unwrap();
    assert_eq!(ok.opens, ['r', 'w', 'r']);
    assert_eq!(ok.bytes, source);
    let mut unclosed = Provider {
        readback_close_error: true,
        ..Default::default()
    };
    let failed = send(&fs::File::open(&out).unwrap(), &mut unclosed, &hash).unwrap_err();
    assert_eq!(failed.issue, FileIssue::Unconfirmed);
    assert!(!format!("{failed:?} {failed}").contains("SECRET"));
    assert_eq!(unclosed.bytes, source);
    assert_eq!(unclosed.opens, ['r', 'w', 'r']);
    let mut existing = Provider {
        bytes: vec![42],
        ..Default::default()
    };
    assert!(send(&fs::File::open(&out).unwrap(), &mut existing, &hash).is_err());
    assert_eq!(existing.opens, ['r']);
    assert_eq!(existing.bytes, [42]);
    for corrupt in [true, false] {
        let mut failed = Provider {
            corrupt,
            close_error: !corrupt,
            ..Default::default()
        };
        assert!(send(&fs::File::open(&out).unwrap(), &mut failed, &hash).is_err());
        assert_eq!(failed.opens.len(), if corrupt { 3 } else { 2 });
        assert_eq!(fs::read(&out).unwrap(), source);
    }
    assert!(
        panel(
            Action::Failed(Problem::File(FileIssue::Unconfirmed)),
            Flow::Backup,
            false
        )
        .unwrap()
        .message
        .contains("不要使用未核对的文件")
    );
}

#[test]
fn backup_needs_a_valid_digest_count_and_informed_user_choice() {
    let mut reply = json!({"ok":true,"sha256":"a".repeat(64)});
    assert!(export_receipt(&reply, Flow::Backup).is_err());
    assert_eq!(export_receipt(&reply, Flow::Lab).unwrap().1, None);
    reply["count"] = json!(0);
    assert_eq!(export_receipt(&reply, Flow::Backup).unwrap().1, Some(0));
    for bad in ["a".repeat(63), "z".repeat(64), "A".repeat(64)] {
        reply["sha256"] = json!(bad);
        assert!(export_receipt(&reply, Flow::Backup).is_err());
    }
    let p = panel(Action::Prompt, Flow::Backup, false).unwrap();
    for detail in [
        "未加密",
        "未提交的界面草稿",
        "旧请求原文",
        "不会重发",
        "256 MiB",
        "回读",
    ] {
        assert!(p.message.contains(detail));
    }
    assert_eq!(p.actions[1].1, Action::Close);
    assert!(panel(Action::Saved("bad".into(), None), Flow::Backup, false).is_err());
}

#[test]
fn imported_files_preserve_names_and_cannot_escape_their_private_directory() {
    for name in [".", "..", ""] {
        assert_eq!(attachment_name(name), "attachment");
    }
    assert_eq!(attachment_name("头像🙂.png"), "头像🙂.png");
    assert_eq!(attachment_name("../x\\b\0.md"), ".._x_b_.md");
}

#[test]
fn read_close_error_does_not_leave_an_approvable_import() {
    let dir = tempdir().unwrap();
    let mut provider = Provider {
        bytes: b"complete bytes".to_vec(),
        read_close_error: true,
        ..Default::default()
    };
    assert!(stage(dir.path(), &mut provider).is_err());
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
    provider.read_close_error = false;
    stage(dir.path(), &mut provider).unwrap();
    assert_eq!(fs::read(dir.path().join(INPUT)).unwrap(), provider.bytes);
}

#[test]
fn document_export_including_empty_and_unicode_requires_verified_fresh_output() {
    for text in ["", "# 事务\r\n中文🙂\n", "abc"] {
        let mut p = Provider::default();
        assert_eq!(
            export_text(&mut p, text, || true, || Ok(())).unwrap(),
            hex::encode(Sha256::digest(text.as_bytes()))
        );
        assert_eq!(p.bytes, text.as_bytes());
        assert_eq!(p.opens, ['r', 'w', 'r']);
    }
    let mut p = Provider {
        bytes: vec![7],
        ..Default::default()
    };
    assert!(export_text(&mut p, "source", || true, || Ok(())).is_err());
    assert_eq!(p.bytes, [7]);
    assert_eq!(p.opens, ['r']);
    for mut failed in [
        Provider {
            close_error: true,
            ..Default::default()
        },
        Provider {
            corrupt: true,
            ..Default::default()
        },
        Provider {
            read_close_error: true,
            ..Default::default()
        },
    ] {
        assert!(export_text(&mut failed, "source", || true, || Ok(())).is_err());
    }
}

#[test]
fn closing_the_activity_during_document_preflight_cancels_before_write() {
    let mut destination = Provider::default();
    assert!(export_text(&mut destination, "secret", || false, || panic!("inactive")).is_err());
    assert_eq!(destination.opens, ['r']);
    assert!(destination.bytes.is_empty());
}

#[test]
fn attachment_limit_is_shared_across_the_selection() {
    let mut limit = 3;
    copy_attachment(&mut &b"ab"[..], &mut io::sink(), &mut limit).unwrap();
    assert_eq!(limit, 1);
    assert!(copy_attachment(&mut &b"ab"[..], &mut io::sink(), &mut limit).is_err());
}

#[cfg(unix)]
#[test]
fn cache_cleanup_does_not_follow_links_or_remove_unrelated_files() {
    let dir = tempdir().unwrap();
    let root = dir.path();
    let retained = root.join("keep");
    let old = root.join("gpui-import-stale");
    fs::create_dir(&retained).unwrap();
    fs::create_dir(&old).unwrap();
    std::os::unix::fs::symlink(&retained, root.join("gpui-import-link")).unwrap();
    fs::write(root.join("gpui-import-regular"), "retained").unwrap();
    fs::write(old.join("copy"), "staged").unwrap();
    fs::write(retained.join("original"), "original").unwrap();
    clean_picker_cache(root).unwrap();
    assert!(!old.exists());
    assert_eq!(fs::read(retained.join("original")).unwrap(), b"original");
    assert!(root.join("gpui-import-link").is_symlink());
    assert!(root.join("gpui-import-regular").is_file());
}

#[test]
fn authorization_runs_after_provider_open_and_before_the_first_byte() {
    use std::cell::Cell;
    struct Delayed<'a>(&'a Cell<bool>, Vec<u8>);
    impl Document for Delayed<'_> {
        fn read<T>(&mut self, f: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
            f(&mut self.1.as_slice())
        }
        fn write<T>(&mut self, f: impl FnOnce(&mut dyn Write) -> Result<T>) -> Result<T> {
            self.0.set(false);
            f(&mut self.1)
        }
    }
    let granted = Cell::new(true);
    let mut destination = Delayed(&granted, vec![]);
    assert!(
        export_text(
            &mut destination,
            "private",
            || true,
            || granted.get().then_some(()).ok_or(Access::Changed)
        )
        .is_err()
    );
    assert!(!granted.get());
    assert!(destination.1.is_empty());
}

#[test]
fn activity_must_still_be_current_when_the_live_check_returns() {
    use std::cell::Cell;
    let active = Cell::new(true);
    let mut destination = Provider::default();
    let result = export_text(
        &mut destination,
        "private",
        || active.get(),
        || {
            active.set(false);
            Ok(())
        },
    );
    assert!(result.is_err());
    assert_eq!(destination.opens, ['r', 'w']);
    assert!(destination.bytes.is_empty());
}

#[cfg(unix)]
#[test]
fn backup_result_is_independent_of_private_cleanup() -> Result<()> {
    use FileIssue::*;
    use std::os::unix::fs::PermissionsExt;
    const DATA: &[u8] = b"synthetic-private-archive-v1";
    let digest = hex::encode(Sha256::digest(DATA));
    // Independent provider traces and contents: even a complete write is
    // unconfirmed if the close failed. A cleanup retry must touch no URI.
    for (failure, opens, expected) in [
        (Some(Occupied), "r", &[42][..]),
        (Some(Unconfirmed), "rw", DATA),
        (Some(Mismatch), "rwr", &DATA[..27]),
        (None, "rwr", DATA),
    ] {
        for denied in [false, true] {
            let dir = tempdir()?;
            let root = dir.path();
            let path = root.join(OUTPUT);
            fs::write(&path, DATA)?;
            let mut doc = Provider {
                bytes: if failure == Some(Occupied) {
                    vec![42]
                } else {
                    vec![]
                },
                close_error: failure == Some(Unconfirmed),
                corrupt: failure == Some(Mismatch),
                ..Default::default()
            };
            let mut reply = json!({"ok":true,"count":2,"sha256":digest});
            if denied {
                fs::set_permissions(root, fs::Permissions::from_mode(0o500))?;
            }
            // Root and some filesystems ignore directory permissions. Use
            // the independent owner cleanup warning in that environment.
            let privileged = denied && fs::write(root.join("probe"), []).is_ok();
            if privileged {
                reply["warning"] = json!("private_cleanup");
            }
            let mut done = export_archive(root, Flow::Backup, reply, &mut doc);
            fs::set_permissions(root, fs::Permissions::from_mode(0o700))?;
            assert_eq!(done.cleanup_pending, denied);
            assert_eq!(done.retry.is_some(), denied && !privileged);
            assert_eq!(path.try_exists()?, denied && !privileged);
            let expected_action = match failure {
                Some(issue) => Action::Failed(Problem::File(issue)),
                None => Action::Saved(digest.clone(), Some(2)),
            };
            assert_eq!(done.action, expected_action);
            let retry = done.retry.take();
            let screen = done.panel(Flow::Backup, false)?;
            assert_eq!(screen.message.contains("临时文件待清理"), denied);
            assert_eq!(screen.message.contains(&digest), failure.is_none());
            assert_eq!(screen.message.contains("共 2 项工作"), failure.is_none());
            if failure.is_none() {
                assert_eq!(screen.actions, [("完成", Action::Close)]);
            } else if failure != Some(Occupied) {
                assert_eq!(screen.actions, [("关闭", Action::Close)]);
            }
            if let Some(copy) = retry {
                assert_eq!(fs::read(&path)?, DATA);
                copy.remove(root)?;
            }
            assert!(!path.try_exists()?);
            assert_eq!(doc.opens.iter().collect::<String>(), opens);
            assert_eq!(doc.bytes, expected);
            println!(
                "failure={failure:?} cleanup_warning={denied} privileged={privileged} opens={opens} bytes={} title={} action={}",
                doc.bytes.len(),
                screen.title,
                screen.actions[0].0
            );
        }
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn only_the_same_private_file_is_eligible_for_cleanup() -> Result<()> {
    let dir = tempdir()?;
    let root = dir.path();
    let path = root.join(INPUT);
    fs::write(&path, b"original")?;
    let review = Action::Review {
        message: "核对".into(),
        token: "token".into(),
        imported: true,
    };
    // A symlink is never a private input, even if its target is readable.
    fs::rename(&path, root.join("retained"))?;
    std::os::unix::fs::symlink("retained", &path)?;
    let done = Completion::from(review.clone()).cleanup_input(root);
    assert_eq!(done.action, review);
    assert!(done.cleanup_pending && done.retry.is_none());
    let screen = done.panel(Flow::Gate, true)?;
    assert!(screen.message.contains("临时文件待清理"));
    assert!(!screen.message.contains("token"));
    assert_eq!(
        screen.actions[0].1,
        Action::Check(Op::Confirm, Some("token".into()))
    );
    assert!(path.is_symlink());
    assert_eq!(fs::read(root.join("retained"))?, b"original");
    Ok(())
}

#[test]
fn denied_and_malformed_handoffs_never_touch_external_or_previous_files() -> Result<()> {
    use OwnerFailure::*;
    let dir = tempdir()?;
    let path = dir.path().join(OUTPUT);
    fs::write(&path, b"previous")?;
    let mut provider = Provider::default();
    for (code, stage, expected) in [
        ("busy", "setup", SetupBusy),
        ("busy", "owner", OwnerBusy),
        ("busy", "verify", VerificationBusy),
        ("poisoned", "owner", Poisoned),
        ("pending", "ledger", Pending),
        ("state_unreadable", "setup", SetupUnreadable),
        ("state_unreadable", "ledger", LedgerUnreadable),
        ("owner_unavailable", "owner", Disconnected),
        ("recovery_required", "owner", RecoveryRequired),
        ("workspace_changed", "setup", RootChanged),
        ("workspace_changed", "verify", HistoryChanged),
        ("identity_denied", "identity", IdentityDenied),
        ("identity_unavailable", "identity", IdentityUnavailable),
        ("snapshot_failed", "snapshot", Snapshot),
        ("archive_failed", "archive", Archive),
        ("verification_failed", "verify", Verification),
        ("publish_failed", "publish", Publish),
        ("migration_failed", "migration", Migration),
        ("invalid_request", "request", InvalidRequest),
        ("internal", "handoff", Internal),
        ("sync_failed", "owner", Unknown),
        ("pending", "unknown", Unknown),
        ("token=SECRET", "request", Unknown),
    ] {
        let reply = json!({"ok":false, "code":code, "stage":stage, "warning":"private_cleanup",
                           "error":"content://private/SECRET", "message":"SECRET", "status":"fresh"});
        let done = export_archive(dir.path(), Flow::Backup, reply.clone(), &mut provider);
        assert!(done.cleanup_pending && done.retry.is_none());
        assert_eq!(done.action, Action::Failed(Problem::Owner(expected)));
        assert_eq!(check_reply(Op::Prepare, reply, None)?, done.action);
        let screen = done.panel(Flow::Backup, false)?;
        assert_eq!(screen.title, "未写入备份内容");
        assert_eq!(screen.actions, [("关闭", Action::Close)]);
        assert!(screen.message.contains("临时文件待清理"));
        assert!(!screen.message.contains("SECRET"));
        if matches!(expected, Pending | RecoveryRequired) {
            assert!(screen.message.contains("不要重复提交"));
        }
    }
    for reply in [
        json!({"ok":true, "sha256":"invalid"}),
        json!({"ok":false, "code":"sync_failed"}),
        json!({"ok":true,"count":1,"stage":"owner","code":"busy","sha256":hex::encode(Sha256::digest(b"previous"))}),
        json!(null),
    ] {
        let done = export_archive(dir.path(), Flow::Backup, reply, &mut provider);
        assert_eq!(done.action, Action::Failed(Problem::Owner(Unknown)));
    }
    assert!(provider.opens.is_empty());
    assert_eq!(fs::read(path)?, b"previous");
    Ok(())
}

#[cfg(unix)]
#[test]
fn sync_failure_and_owner_cleanup_both_preserve_the_primary_outcome() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join(OUTPUT);
    let mut doc = Provider::default();
    fs::write(&path, b"new")?;
    let reply = json!({"ok":false,"code":"sync_failed","stage":"sync","warning":"private_cleanup"});
    let done = export_archive(dir.path(), Flow::Backup, reply, &mut doc);
    assert_eq!(
        done.action,
        Action::Failed(Problem::Owner(OwnerFailure::Sync))
    );
    assert!(done.cleanup_pending && done.retry.is_none());
    assert!(!path.try_exists()?);
    assert!(doc.opens.is_empty());
    let digest = hex::encode(Sha256::digest(b"new"));
    for flow in [Flow::Backup, Flow::Lab] {
        fs::write(&path, b"new")?;
        let reply = json!({"ok":true,"sha256":digest,"count":0,"warning":"private_cleanup"});
        let done = export_archive(dir.path(), flow, reply, &mut Provider::default());
        assert_eq!(
            done.action,
            Action::Saved(digest.clone(), (flow == Flow::Backup).then_some(0))
        );
        assert!(!path.try_exists()?);
        let screen = done.panel(flow, false)?;
        assert!(screen.message.contains("临时文件待清理") && screen.message.contains(&digest));
    }
    Ok(())
}

#[test]
fn text_export_preserves_rejection_and_readback_causes() {
    for reason in [Access::Changed, Access::Unavailable] {
        let mut doc = Provider::default();
        let err = export_text(&mut doc, "secret", || true, || Err(reason)).unwrap_err();
        assert_eq!(err.issue, FileIssue::Access(reason));
        assert_eq!(doc.opens, ['r', 'w']);
        assert!(doc.bytes.is_empty());
    }
    for (mut doc, expected) in [
        (
            Provider {
                bytes: vec![1],
                ..Default::default()
            },
            FileIssue::Occupied,
        ),
        (
            Provider {
                read_close_error: true,
                ..Default::default()
            },
            FileIssue::Unreadable,
        ),
        (
            Provider {
                close_error: true,
                ..Default::default()
            },
            FileIssue::Unconfirmed,
        ),
        (
            Provider {
                corrupt: true,
                ..Default::default()
            },
            FileIssue::Mismatch,
        ),
    ] {
        let err = export_text(&mut doc, "secret", || true, || Ok(())).unwrap_err();
        assert_eq!(err.issue, expected);
        if matches!(expected, FileIssue::Unreadable | FileIssue::Unconfirmed) {
            assert!(std::error::Error::source(&err).is_some());
        }
        let shown = format!("{err} {err:?}");
        assert!(
            !shown.contains("close failed")
                && !shown.contains("secret")
                && !shown.contains("SECRET")
        );
    }
}
