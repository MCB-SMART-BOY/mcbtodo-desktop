//! Synchronous Wayland keyboard bursts. No timers or data shared by windows.
//! Keep shortcuts, IME edits and punctuation with editor semantics separate.
pub(crate) fn plain_character(text: &str) -> bool {
    let mut chars = text.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_alphanumeric() || matches!(ch, '，' | '。' | '、' | '！' | '？'))
        && chars.next().is_none()
}

// The caller drains the run before leaving dispatch_pending, even for one key.
pub(crate) fn push<F: Eq>(pending: &mut Option<(F, String)>, focus: F, text: &str) -> bool {
    if pending.as_ref().is_some_and(|(old, _)| *old != focus) {
        return false;
    }
    let (_, run) = pending.get_or_insert_with(|| (focus, String::new()));
    run.push_str(text);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_keeps_utf8_and_order_at_dispatch_boundaries() {
        let input = "中文输入法测试，A1。"
            .chars()
            .cycle()
            .take(1353)
            .collect::<String>();
        for packet in [1, 7, 64, 1353] {
            let mut pending = None;
            let mut edits = Vec::new();
            for (i, ch) in input.chars().enumerate() {
                let s = ch.to_string();
                assert!(plain_character(&s));
                assert!(push(&mut pending, 1, &s));
                if (i + 1) % packet == 0 {
                    edits.push(pending.take().unwrap().1);
                }
            }
            if let Some((_, tail)) = pending.take() {
                edits.push(tail);
            }
            assert_eq!(edits.len(), 1353usize.div_ceil(packet));
            assert_eq!(edits.concat(), input);
        }
    }

    #[test]
    fn focus_changes_and_editor_actions_cannot_join_a_run() {
        let mut pending = None;
        assert!(push(&mut pending, 1, "你"));
        assert!(!push(&mut pending, 2, "好"));
        assert_eq!(pending.take(), Some((1, "你".into())));
        for boundary in ["", "\n", "\t", " ", "/", "@", "(", "`", "你好", "e\u{301}"] {
            assert!(!plain_character(boundary));
        }
    }
}
