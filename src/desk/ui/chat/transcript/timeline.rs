//! One projection for the thread and the count beside it. Preserve raw indexes
//! for search, selections, attachment anchoring and branch boundaries.
use super::*;

// Call only after navigation() has matched the command and its SDK reply.
pub(super) fn selects_work(command: &str) -> bool {
    command.split_whitespace().next() == Some("/focus")
}

pub(super) fn rows(
    log: &[Message],
    raw: bool,
) -> impl Iterator<Item = (usize, &Message, Option<&str>)> {
    let mut entries = log.iter().enumerate().peekable();
    std::iter::from_fn(move || {
        let (index, message) = entries.next()?;
        let mut event = None;
        if !raw
            && message.user
            && let Some(&(_, reply)) = entries.peek()
        {
            if !message.text.trim_start().starts_with('/') && reply.is_note_receipt() {
                entries.next();
            } else if !reply.user
                && reply.actor.is_none()
                && reply.plan.is_none()
                && reply.tools.is_empty()
                && let Some(label) = navigation(&message.text, &reply.text)
            {
                event = Some(label);
                entries.next();
            }
        }
        Some((index, message, event))
    })
    // The recipient is already shown in the header and composer. Before
    // the first real message, switching agents should leave a fresh prompt.
    // A later switch is meaningful. Raw mode keeps every original index.
    .skip_while(|(_, message, event)| event.is_some() && !selects_work(&message.text))
}

pub(in crate::desk::ui::chat) fn message_count(log: &[Message]) -> usize {
    rows(log, false)
        .filter(|(_, _, event)| event.is_none())
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(user: bool, text: &str) -> Message {
        Message {
            user,
            text: text.into(),
            actor: None,
            model: None,
            plan: None,
            tools: vec![],
        }
    }

    #[test]
    fn navigation_receipt_and_caption_use_the_same_word_boundaries() {
        let id = Id::new_v4();
        let log = [
            message(true, &format!(" \t/focus\t{id}")),
            message(false, &format!("当前工作 海报 · {id}")),
        ];
        let (_, entry, label) = rows(&log, false).next().unwrap();
        assert_eq!(label, Some("海报"));
        assert!(selects_work(&entry.text));
        assert!(!selects_work("/agent\tlocal"));
        assert!(navigation(&format!("/focus2 {id}"), &log[1].text).is_none());
    }

    #[test]
    fn initial_agent_choices_preserve_the_prompt_screen_and_raw_positions() {
        let mut log = vec![
            message(true, "/agent codex"),
            message(false, "已选择 codex · 主体 owner。"),
            message(true, "/agent pi"),
            message(false, "已选择 pi · 主体 owner。"),
        ];
        assert!(rows(&log, false).next().is_none());
        assert_eq!(rows(&log, true).count(), 4);
        log.extend([
            message(true, "普通问题"),
            message(false, "答复"),
            message(true, "/agent codex"),
            message(false, "已选择 codex · 主体 owner。"),
        ]);
        assert_eq!(
            rows(&log, false).map(|(i, _, _)| i).collect::<Vec<_>>(),
            [4, 5, 6]
        );
        assert_eq!(message_count(&log), 2);
        // An unsuccessful choice, AI reply or literal question stays visible.
        log[1].actor = Some("pi".into());
        assert_eq!(rows(&log, false).next().unwrap().0, 0);
        log[1].actor = None;
        log[0].text = "/ask /agent codex".into();
        assert_eq!(rows(&log, false).next().unwrap().0, 0);
        log[0].text = "/agent unknown".into();
        assert_eq!(rows(&log, false).next().unwrap().0, 0);
    }

    #[test]
    fn a_note_is_one_visible_message_and_switches_are_not_conversation() {
        let receipt = "已记在本次会话，未发送给模型。用 /add 标题 新建工作，或输入 下一步。";
        let mut log = vec![
            message(true, "第一段记录"),
            message(false, receipt),
            message(true, "第二段记录"),
            message(false, receipt),
        ];
        assert!(log[1].is_note_receipt());
        assert_eq!(message_count(&log), 2);
        log.extend([
            message(true, "/agent codex"),
            message(false, "已选择 codex · 主体 owner。"),
            message(true, "/ask 再核对一遍"),
            message(false, "收到"),
        ]);
        assert_eq!(message_count(&log), 4);
        assert_eq!(log.len(), 8);
        assert_eq!(rows(&log, true).count(), 8);
        assert_eq!(
            rows(&log, false).map(|(i, _, _)| i).collect::<Vec<_>>(),
            [0, 2, 4, 6, 7]
        );
        // Trimming may leave a leading, unpaired record visible.
        assert_eq!(message_count(&log[1..]), 4);
        // No grouping of a literal command, an Agent echo, or a partial pair.
        log[4].text = "/ask /agent codex".into();
        log[1].actor = Some("codex".into());
        assert_eq!(message_count(&log), 7);
        assert_eq!(message_count(&log[..1]), 1);
        assert_eq!(message_count(&[]), 0);
    }
}
