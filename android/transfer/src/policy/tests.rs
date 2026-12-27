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
    let p = panel(Action::Failed("invalid".into()), Flow::Gate, true).unwrap();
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
    corrupt: bool,
}
impl Document for Provider {
    fn read<T>(&mut self, f: impl FnOnce(&mut dyn Read) -> Result<T>) -> Result<T> {
        self.opens.push('r');
        let value = f(&mut self.bytes.as_slice())?;
        ensure!(!self.read_close_error, "read close failed");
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
    assert!(send(&out, &mut ok, "mismatch").is_err());
    assert!(ok.opens.is_empty());
    send(&out, &mut ok, &hash).unwrap();
    assert_eq!(ok.opens, ['r', 'w', 'r']);
    assert_eq!(ok.bytes, source);
    let mut existing = Provider {
        bytes: vec![42],
        ..Default::default()
    };
    assert!(send(&out, &mut existing, &hash).is_err());
    assert_eq!(existing.opens, ['r']);
    assert_eq!(existing.bytes, [42]);
    for corrupt in [true, false] {
        let mut failed = Provider {
            corrupt,
            close_error: !corrupt,
            ..Default::default()
        };
        assert!(send(&out, &mut failed, &hash).is_err());
        assert_eq!(failed.opens.len(), if corrupt { 3 } else { 2 });
        assert_eq!(fs::read(&out).unwrap(), source);
    }
    assert!(
        panel(Action::Failed("failure".into()), Flow::Backup, false)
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
            export_text(&mut p, text, || true, || true).unwrap(),
            hex::encode(Sha256::digest(text.as_bytes()))
        );
        assert_eq!(p.bytes, text.as_bytes());
        assert_eq!(p.opens, ['r', 'w', 'r']);
    }
    let mut p = Provider {
        bytes: vec![7],
        ..Default::default()
    };
    assert!(export_text(&mut p, "source", || true, || true).is_err());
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
        assert!(export_text(&mut failed, "source", || true, || true).is_err());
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
    assert!(export_text(&mut destination, "private", || true, || granted.get()).is_err());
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
            true
        },
    );
    assert!(result.is_err());
    assert_eq!(destination.opens, ['r', 'w']);
    assert!(destination.bytes.is_empty());
}
