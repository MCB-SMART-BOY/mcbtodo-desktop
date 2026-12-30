use super::*;
use std::{fs, os::unix::fs::symlink};

#[test]
fn exact_project_selection_obeys_rules_and_revalidates_before_preview() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let root = File::open(base)?;
    for n in ["A", "Z", "node_modules", ".local", "clips"] {
        fs::create_dir(base.join(n))?;
    }
    for n in [
        "draft.txt",
        "main.rs",
        "A/字幕.SRT",
        "A/keep.md",
        "A/not.md",
        "A/memo.txt",
        "A/private.json",
        ".dot.txt",
        "secret.pem",
        "sys\u{202e}.rs",
    ] {
        fs::write(base.join(n), "字幕")?;
    }
    symlink(base.join("main.rs"), base.join("dest.rs"))?;
    symlink(base.join("A"), base.join("alias"))?;
    fs::write(base.join(".gitignore"), "clips/\n*.md\nA/private.json\n")?;
    fs::write(base.join("A/.gitignore"), "!keep.md\n")?;
    fs::write(base.join("A/.ignore"), "memo.txt\n")?;
    let top = Folder::list(&root, Path::new(""))?;
    assert_eq!(
        top.matches("").iter().map(|e| e.name()).collect::<Vec<_>>(),
        ["A", "Z", "draft.txt", "main.rs"]
    );
    assert_eq!(top.matches("A").len(), 3);
    for path in ["alias", "clips", ".local", "../A", "/tmp", "Z/../A"] {
        assert!(Folder::list(&root, Path::new(path)).is_err(), "{path}");
    }
    let a = Folder::list(&root, Path::new("A"))?;
    assert_eq!(a.matches("").len(), 2);
    let pick = a.matches("srt")[0];
    assert_eq!(pick.read(&root)?.as_text(), Some(("字幕.SRT", "字幕")));
    fs::write(base.join("A/.ignore"), "*.SRT\n")?;
    assert!(pick.read(&root).is_err());
    fs::write(base.join("A/.ignore"), "")?;
    fs::rename(base.join("A/字幕.SRT"), base.join("A/before.txt"))?;
    fs::write(base.join("A/字幕.SRT"), "代替")?;
    assert!(pick.read(&root).is_err());
    fs::remove_file(base.join("A/字幕.SRT"))?;
    symlink("before.txt", base.join("A/字幕.SRT"))?;
    assert!(pick.read(&root).is_err());
    Ok(())
}

#[test]
fn per_folder_results_are_capped_after_matching_and_ignore_files_are_bounded() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = File::open(dir.path())?;
    for i in 0..210 {
        fs::write(dir.path().join(format!("片段 {i:03}.vtt")), b"test")?;
    }
    let view = Folder::list(&root, Path::new(""))?;
    assert_eq!(view.matches("").len(), 100);
    assert_eq!(view.matches("209")[0].name(), "片段 209.vtt");
    fs::write(dir.path().join(".gitignore"), "a".repeat(65537))?;
    assert!(Folder::list(&root, Path::new("")).is_err());
    fs::remove_file(dir.path().join(".gitignore"))?;
    symlink("片段 209.vtt", dir.path().join(".gitignore"))?;
    assert!(Folder::list(&root, Path::new("")).is_err());
    Ok(())
}

#[test]
fn mention_path_is_only_a_relative_folder_and_a_name_filter() {
    assert_eq!(
        mention_path("素材/片尾.srt"),
        Some((PathBuf::from("素材"), "片尾.srt".into()))
    );
    assert_eq!(
        mention_path("src/"),
        Some((PathBuf::from("src"), String::new()))
    );
    assert_eq!(mention_path("doc"), Some((PathBuf::new(), "doc".into())));
    for query in [
        "../x",
        "/tmp",
        "/tmp/a",
        "./src",
        "src//",
        "src/.local",
        "target/x",
        "x%2Fy",
        "a\\b",
        "smb://a",
        "a/b/..",
    ] {
        assert!(mention_path(query).is_none(), "{query}");
    }
}
