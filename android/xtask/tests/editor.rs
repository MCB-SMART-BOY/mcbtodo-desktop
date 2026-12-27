//! Exercise the same reducer that observes Android's Editable in NativeActivity.
#[path = "../../gpui-mobile/src/android/editor_diff.rs"]
mod editor_diff;
use editor_diff::Text;
type Change = (i32, String, usize, usize);
fn edits(text: &mut Text, value: &str, start: i32, end: i32, cursor: usize) -> Vec<Change> {
    selection(text, value, start, end, cursor, cursor)
}
fn selection(
    text: &mut Text,
    value: &str,
    start: i32,
    end: i32,
    anchor: usize,
    cursor: usize,
) -> Vec<Change> {
    let mut events = Vec::new();
    text.observe(
        value,
        start,
        end,
        anchor,
        cursor,
        |kind, value, start, end| events.push((kind, value, start, end)),
    );
    events
}

#[test]
fn preedit_then_commit_once() {
    let mut t = Text::default();
    let v = "安卓排程验证🙂";
    assert_eq!(edits(&mut t, v, 0, 8, 8), [(0, v.into(), 8, 8)]);
    assert!(edits(&mut t, v, 0, 8, 8).is_empty());
    assert_eq!(edits(&mut t, v, -1, -1, 8), [(1, v.into(), 0, 0)]);
    assert!(edits(&mut t, v, -1, -1, 8).is_empty());
}
#[test]
fn prefix_uses_utf16_and_deletion_uses_code_points() {
    let mut t = Text::default();
    assert_eq!(
        edits(&mut t, "🙂我", 2, 3, 3),
        [(1, "🙂".into(), 0, 0), (0, "我".into(), 1, 1)]
    );
    assert_eq!(edits(&mut t, "🙂", -1, -1, 2), [(1, "".into(), 0, 0)]);
    assert_eq!(edits(&mut t, "", -1, -1, 0), [(3, "".into(), 1, 0)]);
}
#[test]
fn repeated_confirmations_append_without_replaying_old_prefix() {
    let mut t = Text::default();
    let v = "测试🙂";
    assert_eq!(edits(&mut t, v, -1, -1, 4), [(1, v.into(), 0, 0)]);
    assert_eq!(
        edits(&mut t, "测试🙂测试🙂", -1, -1, 8),
        [(1, v.into(), 0, 0)]
    );
}
#[test]
fn replace_preview_then_cancel() {
    let mut t = Text::default();
    assert_eq!(edits(&mut t, "ni", 0, 2, 1), [(0, "ni".into(), 1, 1)]);
    assert_eq!(edits(&mut t, "你", 0, 1, 1), [(0, "你".into(), 1, 1)]);
    assert_eq!(edits(&mut t, "", -1, -1, 0), [(1, "".into(), 0, 0)]);
    assert!(edits(&mut t, "", -1, -1, 0).is_empty());
}
#[test]
fn edit_committed_suffix() {
    let mut t = Text::default();
    let _ = edits(&mut t, "A🙂B", -1, -1, 4);
    assert_eq!(
        edits(&mut t, "A改", -1, -1, 2),
        [(3, "".into(), 2, 0), (1, "改".into(), 0, 0)]
    );
}

#[test]
fn changing_only_the_anchor_updates_the_marked_range() {
    let mut t = Text::default();
    assert_eq!(edits(&mut t, "你🙂", 0, 3, 3), [(0, "你🙂".into(), 3, 3)]);
    assert_eq!(
        selection(&mut t, "你🙂", 0, 3, 0, 3),
        [(0, "你🙂".into(), 0, 3)]
    );
    assert!(selection(&mut t, "你🙂", 0, 3, 0, 3).is_empty());
    assert_eq!(
        selection(&mut t, "你🙂", 0, 3, 3, 2),
        [(0, "你🙂".into(), 1, 3)]
    );
    assert_eq!(edits(&mut t, "你🙂", 0, 3, 2), [(0, "你🙂".into(), 1, 1)]);
}

#[test]
fn composing_inside_the_editable_does_not_commit_the_suffix() {
    let mut t = Text::default();
    assert_eq!(edits(&mut t, "abc", 0, 2, 2), [(0, "abc".into(), 2, 2)]);
    assert_eq!(edits(&mut t, "你c", 0, 1, 1), [(0, "你c".into(), 1, 1)]);
    assert_eq!(edits(&mut t, "你c", -1, -1, 1), [(1, "你c".into(), 0, 0)]);
    let mut t = Text::default();
    assert_eq!(
        selection(&mut t, "🙂我好", 2, 3, 2, 3),
        [(1, "🙂".into(), 0, 0), (0, "我好".into(), 0, 1)]
    );
    assert_eq!(
        edits(&mut t, "🙂我好", -1, -1, 3),
        [(1, "我好".into(), 0, 0)]
    );
}

#[test]
fn done_is_emitted_once_after_the_outer_commit() {
    let mut t = Text::default();
    let _ = edits(&mut t, "ni", 0, 2, 2);
    t.begin();
    t.begin();
    t.done();
    t.done();
    assert!(edits(&mut t, "你", -1, -1, 1).is_empty());
    t.end();
    assert!(edits(&mut t, "你", -1, -1, 1).is_empty());
    t.end();
    assert_eq!(
        edits(&mut t, "你", -1, -1, 1),
        [(1, "你".into(), 0, 0), (4, "".into(), 0, 0)]
    );
    t.end();
    assert!(edits(&mut t, "你", -1, -1, 1).is_empty());
}

#[test]
fn replacing_a_connection_discards_its_batch_and_dismissal() {
    let mut t = Text::default();
    let _ = edits(&mut t, "ni", 0, 2, 2);
    t.begin();
    t.done();
    t.restart_input();
    assert!(!t.editing());
    assert!(edits(&mut t, "ni", 0, 2, 2).is_empty());
    assert_eq!(edits(&mut t, "你", -1, -1, 1), [(1, "你".into(), 0, 0)]);
}
