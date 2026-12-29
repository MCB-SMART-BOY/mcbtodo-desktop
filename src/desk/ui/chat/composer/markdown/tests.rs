use super::*;
use std::ops::Range;

#[test]
fn text_shortcuts_win_only_inside_a_chat_field() {
    use gpui_kit::{KeyContext, Keymap, Keystroke};
    let mut keymap = Keymap::default();
    keymap.add_bindings(shortcuts());
    // Registered later, as in the application's top-level keymap.
    keymap.add_bindings([
        KeyBinding::new("ctrl-b", Back, Some("DailyDesk")),
        KeyBinding::new("ctrl-i", NextPage, Some("DailyDesk")),
    ]);
    let editor = ["DailyDesk DailyChat", WRITING, "Input"]
        .map(|context| KeyContext::parse(context).unwrap());
    for key in ["ctrl-b", "ctrl-i", "ctrl-e"] {
        let input = [Keystroke::parse(key).unwrap()];
        let (inner, _) = keymap.bindings_for_input(&input, &editor);
        let (outer, _) = keymap.bindings_for_input(&input, &editor[..1]);
        match key {
            "ctrl-b" => {
                assert!(inner[0].action().partial_eq(&DraftBold));
                assert!(outer[0].action().partial_eq(&Back));
            }
            "ctrl-i" => {
                assert!(inner[0].action().partial_eq(&DraftItalic));
                assert!(outer[0].action().partial_eq(&NextPage));
            }
            _ => {
                assert!(inner[0].action().partial_eq(&DraftSource));
                assert!(outer.is_empty());
            }
        }
    }
}

#[test]
fn the_waiting_menu_only_offers_formats_the_queue_can_save() {
    let message = "请核对字幕";
    let mut waiting = queue::Waiting::<(), u64>::default();
    waiting.push(message.to_owned(), ()).unwrap();
    assert!(menu_formats(false).any(|(_, f)| matches!(f, Format::Quote)));
    let choices: Vec<_> = menu_formats(true).collect();
    assert_eq!(choices.len(), 6);
    for (label, format) in choices {
        let (text, _) = apply(format, message, 0..message.len());
        assert!(waiting.save(1, text).is_ok(), "{label}");
    }
}

#[test]
fn waiting_messages_still_preserve_markdown_and_reject_references() {
    let mut waiting = queue::Waiting::<(), u64>::default();
    let raw = "## 中文\n- [x] **核对**\n```\n/ask --focus\n```";
    waiting.push(raw.into(), ()).unwrap();
    assert_eq!(waiting.find(1).unwrap().text, raw);
    for rejected in ["> 引用", "--focus 说明", "/ask 说明"] {
        assert!(waiting.save(1, rejected.into()).is_err());
        assert_eq!(waiting.find(1).unwrap().text, raw);
    }
}

fn apply(command: Format, text: &str, selected: Range<usize>) -> (String, Range<usize>) {
    let change = command.replace(text, selected);
    let mut output = text.to_owned();
    output.replace_range(change.range, &change.insert);
    assert!(output.get(change.selection.clone()).is_some());
    (output, change.selection)
}

#[test]
fn emphasis_keeps_the_selected_bytes_and_is_reversible() {
    let text = "行首\r\n中文😀和 e\u{301}  \r\n";
    let start = text.find('中').unwrap();
    let end = text.find("  ").unwrap();
    for (cmd, marker) in [
        (Format::Bold, "**"),
        (Format::Italic, "*"),
        (Format::Code, "`"),
    ] {
        let (marked, selected) = apply(cmd, text, start..end);
        assert_eq!(
            marked,
            format!("行首\r\n{marker}中文😀和 e\u{301}{marker}  \r\n")
        );
        assert_eq!(&marked[selected.clone()], &text[start..end]);
        assert_eq!(apply(cmd, &marked, selected), (text.into(), start..end));
    }
    assert_eq!(apply(Format::Bold, "甲乙", 3..3), ("甲****乙".into(), 5..5));
}

#[test]
fn combining_emphasis_or_wrapping_literal_ticks_preserves_the_selection() {
    let (bold, selected) = apply(Format::Bold, "甲", 0..3);
    let (combined, nested) = apply(Format::Italic, &bold, selected.clone());
    assert_eq!(combined, "***甲***");
    assert_eq!(apply(Format::Italic, &combined, nested), (bold, selected));

    for example in ["x`y", "`code`"] {
        let (marked, sel) = apply(Format::Code, example, 0..example.len());
        assert_eq!(&marked[sel.clone()], example);
        assert!(!marked.contains('\n'));
        assert_eq!(
            apply(Format::Code, &marked, sel),
            (example.into(), 0..example.len())
        );
    }
}

#[test]
fn quote_and_list_act_on_whole_touched_lines_only() {
    let original = "一\r\n二\r\n三";
    let end = original.find('三').unwrap();
    for (cmd, marker) in [
        (Format::Quote, "> "),
        (Format::List, "- "),
        (Format::Task, "- [ ] "),
    ] {
        let (text, selected) = apply(cmd, original, 0..end);
        assert_eq!(text, format!("{marker}一\r\n{marker}二\r\n三"));
        assert_eq!(apply(cmd, &text, selected).0, original);
    }
    assert_eq!(apply(Format::Quote, "一\n", 4..4), ("一\n> ".into(), 6..6));
}

#[test]
fn code_blocks_do_not_close_on_their_own_payload() {
    let body = "问\n```rust\nlet value = 2;\n```\n答";
    let end = body.find("\n答").unwrap();
    let (output, selected) = apply(Format::Fence, body, 4..end);
    assert_eq!(output, "问\n````\n```rust\nlet value = 2;\n```\n````\n答");
    assert_eq!(&output[selected], &body[4..end]);
    let (empty, cursor) = apply(Format::Fence, "", 0..0);
    assert_eq!((empty.as_str(), cursor), ("```\n\n```", 4..4));
}

#[test]
fn markdown_stays_literal_in_notes_questions_and_commands() {
    let body = "  **中**  \r\n> 话\r\n- [x] 项\n```\n/done\n```\n";
    assert_eq!(
        routed(body, true, false).unwrap(),
        ComposerInput::Text(body.into())
    );
    assert!(matches!(routed(body, false, false).unwrap(),
        ComposerInput::Question { entered, focus: false, .. } if entered == body));
    let command = format!("/ask {body}");
    assert_eq!(
        routed(&command, false, false).unwrap(),
        ComposerInput::Text(command)
    );
    assert!(routed("--focus **正文**", false, false).is_err());
}
