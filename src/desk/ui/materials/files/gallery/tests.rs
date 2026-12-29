use super::*;

#[test]
fn attachment_preview_has_its_own_bounds_before_the_note_action() {
    use super::super::view::thumbnail_box;
    assert_eq!(thumbnail_box((128, 128), 390., 844.), (128., 128.));
    for (width, height) in [(390., 844.), (480., 380.), (1440., 900.)] {
        for (x, y) in [(1, 512), (4000, 1), (4000, 2000), (512, 512), (128, 128)] {
            let (w, h) = thumbnail_box((x, y), width, height);
            assert!(w >= 1. && h >= 1.);
            assert!(w <= (width - 80.).min(360.) && h <= (height - 296.).clamp(64., 240.));
            assert!(w <= x as f32 && h <= y as f32);
        }
    }
}

#[test]
fn native_image_zoom_is_relative_to_physical_pixels() {
    let large = Frame::on_display((128, 128), (640., 380.), 2.);
    let mid = Frame::on_display((750, 600), (640., 380.), 1.5);
    assert_eq!(large.image, (64., 64.));
    assert_eq!(mid.image, (500., 400.));
    assert_eq!(Camera::default().scale(mid), 0.95);
}

#[test]
fn loaded_project_previews_keep_the_relative_location_only_in_the_inspector() {
    let file = FilePart::new(TurnAttachment::text("片尾.txt", "幕落").unwrap());
    let offered = Offer::Project("终稿/片尾.txt".to_owned());
    assert_eq!(offered.inspector_label(Some(&file)), "终稿/片尾.txt");
    assert_eq!(file.label(), "片尾.txt");
}

#[test]
fn delivery_markdown_uses_the_loaded_file_and_keeps_the_original_snapshot() {
    let source = "## 片尾\n[链接](file:///missing)\n\n`/review`";
    let file = FilePart::new(TurnAttachment::text("报告.md", source).unwrap());
    assert!(file.is_markdown());
    assert_eq!(file.data.as_text(), Some(("报告.md", source)));
    let log = FilePart::new(TurnAttachment::text("报告.log", source).unwrap());
    assert!(!log.is_markdown());
}

#[test]
fn offers_ignore_fences_quotes_of_code_web_and_ambiguous_paths() {
    let source = "
[字幕](字幕文件/终审片尾.srt) ![](预览.png)
![再次](预览.png) ![预览](data:image/png;base64,AAAA)
[网址](https://example.org/test.png) [用户](~/.secret)
[绝对](/private/file.png) [越界](../other.png)
[编码](%2e%2e/out.png) [参数](a.md?file=x.md) [锚点](a.md#foo.md)
[隐藏](foo/.secrets/keys.txt) [盘符](C:/win.txt)
[脚本](data:image/svg+xml,foo) [姓名](a//b.log)
[空格](<测试 case.txt>)
`[字面](bad.log)`
```
[示范](sample.md)
```
";
    let found = offers(source);
    assert_eq!(found.len(), 4);
    assert_eq!(found[0].name(), "字幕文件/终审片尾.srt");
    assert_eq!(found[1].name(), "预览.png");
    assert!(found[2].name().contains("内嵌"));
    assert_eq!(found[3].name(), "测试 case.txt");
    assert!(found[2].load(&crate::desk::tests::desk()).is_err());
    assert!(offers(&"![a](image.png)".repeat(40_000)).is_empty());
    let many = (0..30)
        .map(|i| format!("[片段]({i}.srt) "))
        .collect::<String>();
    assert_eq!(offers(&many).len(), LIMIT);
}

#[test]
fn a_markdown_reference_never_reads_an_ignored_or_linked_file() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let root = File::open(dir.path()).unwrap();
    std::fs::write(dir.path().join(".gitignore"), "notes.txt\n").unwrap();
    let safe = dir.path().join("safe.txt");
    std::fs::write(&safe, "字节快照").unwrap();
    std::fs::write(dir.path().join("notes.txt"), "忽略").unwrap();
    symlink(&safe, dir.path().join("redirect.txt")).unwrap();
    let file = project::delivery(&root, Path::new("safe.txt")).unwrap();
    std::fs::write(&safe, "已替换").unwrap();
    assert_eq!(file.as_text().unwrap().1, "字节快照");
    for name in [
        ".gitignore",
        "notes.txt",
        "redirect.txt",
        "../safe.txt",
        "/proc/self/environ",
    ] {
        assert!(project::delivery(&root, Path::new(name)).is_err());
    }
}

#[test]
fn fit_pan_zoom_and_resize_keep_the_picture_reachable() {
    use gpui_kit::{point, px};
    let wide = Frame::new((960, 640), (480., 380.));
    let mut camera = Camera::default();
    assert_eq!(camera.scale(wide), 0.5);
    camera.pan_by(wide, point(px(55.), px(-44.)));
    assert_eq!(camera.offset(wide), point(px(0.), px(0.)));
    camera.zoom_to(wide, Some(1.));
    camera.pan_by(wide, point(px(6000.), px(-9000.)));
    assert_eq!(camera.offset(wide), point(px(240.), px(-130.)));
    assert_eq!(
        camera.offset(Frame::new((960, 640), (1200., 900.))),
        point(px(0.), px(0.))
    );
    camera.zoom_to(wide, Some(16.));
    assert_eq!(camera.scale(wide), 8.);
    camera.zoom_to(wide, None);
    assert_eq!(camera.offset(wide), point(px(0.), px(0.)));
    assert_eq!(camera.scale(Frame::new((80, 90), (320., 400.))), 1.);
}
