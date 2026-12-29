use super::*;

#[test]
fn reads_bounded_regular_files_and_preserves_only_the_captured_text() {
    use std::{fs, os::unix::fs::symlink};
    // Keep the random parent private; only an explicit file is read.
    let dir = tempfile::Builder::new()
        .prefix("mcb-qa-")
        .tempdir()
        .unwrap();
    let file = dir.path().join("提纲.md");
    fs::write(&file, "/done\r\n\n校对字幕").unwrap();
    let item = load(&file).unwrap();
    fs::write(&file, "改过").unwrap();
    assert_eq!(item.as_text(), Some(("提纲.md", "/done\r\n\n校对字幕")));
    for name in [
        "link.txt",
        ".env",
        "secret.key",
        "invalid.txt",
        "huge.txt",
        "private.pem",
    ] {
        let path = dir.path().join(name);
        match name {
            "link.txt" => symlink(&file, &path).unwrap(),
            "invalid.txt" => fs::write(&path, [0xff, 0xfe]).unwrap(),
            "huge.txt" => fs::write(&path, "a".repeat(49153)).unwrap(),
            _ => fs::write(&path, "sk-secret").unwrap(),
        }
        assert!(load(&path).is_err(), "{name}");
    }
    let through = dir.path().join("redirect");
    symlink(dir.path(), &through).unwrap();
    assert!(load(&through.join("提纲.md")).is_err());
    assert!(load(dir.path()).is_err());
    assert!(load(Path::new("README.md")).is_err());
}

#[test]
fn an_image_is_a_pixel_snapshot_without_a_disk_reference() {
    let dir = tempfile::Builder::new()
        .prefix("png-qa-")
        .tempdir()
        .unwrap();
    let path = dir.path().join("名字不外发.png");
    image::RgbImage::new(230, 110).save(&path).unwrap();
    let data = load(&path).unwrap();
    assert_eq!(data.dimensions(), Some((230, 110)));
    assert!(data.as_text().is_none());
    assert!(!format!("{data:?}").contains("名字"));
}

#[test]
fn a_file_cannot_fall_back_to_a_local_note_or_invoke_a_command() {
    assert!(file_question("核对文字", "codex").is_ok());
    assert!(file_question("核对文字", "local").is_err());
    assert!(file_question(" /ask --focus hello", "codex").is_err());
    assert!(file_question("/add 新工作", "local").is_err());
    assert!(file_question("  ", "codex").is_err());
}

#[test]
fn unpublished_files_stay_with_the_same_chat_and_only_until_a_definite_receipt() {
    let desk = crate::desk::tests::desk();
    let mut other = desk.clone();
    other.scope = Id::new_v4();
    let text = TurnAttachment::text("文档.txt", "留在这里").unwrap();
    for (progress, unknown, keep) in [
        (QuestionProgress::NotSent, false, true),
        (QuestionProgress::NotSent, true, false),
        (QuestionProgress::Received, false, false),
        (QuestionProgress::Unknown, false, false),
    ] {
        let mut turn = TurnState {
            progress,
            ..Default::default()
        };
        turn.hold_files(&desk, std::slice::from_ref(&text));
        turn.settle_files(unknown);
        assert_eq!(turn.recovery.is_some(), keep);
        if keep {
            let f = turn.recovery.unwrap();
            assert_eq!(f.files[0], text);
            assert!(f.recipient == Recipient::current(&desk));
            assert!(f.recipient != Recipient::current(&other));
        }
    }
}

#[test]
fn only_explicit_markdown_snapshots_have_a_formatted_preview() {
    for name in ["计划.md", "README.MARKDOWN", "demo.Md"] {
        assert!(view::markdown_file(name));
    }
    for name in [
        "log",
        "log.md.rs",
        "agent.log",
        "dial.srt",
        "hello.py",
        "data.txt",
        "args.json",
    ] {
        assert!(!view::markdown_file(name));
    }
}
