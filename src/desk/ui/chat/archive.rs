//! Search the already-authorized conversation snapshot. No new index on disk.
use super::*;

pub(super) const LOOKUP: &str = if cfg!(mcb_chat_history) {
    "查找标题、分组或正文，含已隐藏"
} else {
    "查找标题或分组，含已隐藏"
};

pub(super) struct Jump {
    reader: Observation,
    chat: Id,
    query: String,
}

/// Return only visible prose. Never search approval parameters, draft text,
/// material bodies expanded by a command or hidden command receipts.
fn hit(messages: &[Message], query: &str) -> Option<(usize, String)> {
    let query = query.trim();
    if query.is_empty() || query.len() > 512 {
        return None;
    }
    let query = query.to_ascii_lowercase();
    let fold = query.bytes().any(|b| b.is_ascii_lowercase());
    messages.iter().enumerate().find_map(|(index, msg)| {
        let line = if msg.user {
            let line = prompt_text(&msg.text);
            if line.trim_start().starts_with('/') {
                return None;
            }
            line.split_once("\n\n【").map_or(line, |(p, _)| p)
        } else {
            if msg.actor.is_none() || msg.is_note_receipt() {
                return None;
            }
            reply_text(msg.actor.as_deref(), &msg.text)
        };
        let pos = if fold {
            line.to_ascii_lowercase().find(&query)
        } else {
            line.find(&query)
        }?;
        Some((index, transcript::excerpt(line, pos)))
    })
}

impl Workbench {
    pub(super) fn visible_log(&self, id: Id) -> Option<&[Message]> {
        if self.read_denied || self.page != Page::Chat {
            return None;
        }
        if self.shown.conversation_id() == id {
            Some(&self.shown.messages[..])
        } else {
            #[cfg(mcb_chat_history)]
            {
                self.shown.archived_messages(id)
            }
            #[cfg(not(mcb_chat_history))]
            {
                None
            }
        }
    }
    fn archive_hit(&self, id: Id, query: &str) -> Option<(usize, String)> {
        if !cfg!(mcb_chat_history) {
            return None;
        }
        hit(self.visible_log(id)?, query)
    }
    pub(super) fn archive_preview(&self, id: Id, cx: &Context<Self>) -> Option<String> {
        let query = self.chat_panels.search.as_ref()?.read(cx).value();
        self.archive_hit(id, &query).map(|(_, s)| s)
    }
    pub(super) fn remember_jump(&mut self, chat: Id, cx: &Context<Self>) {
        self.chat_panels.jump = self.archive_preview(chat, cx).and_then(|_| {
            Some(Jump {
                reader: Observation::capture(&self.shown),
                chat,
                query: self
                    .chat_panels
                    .search
                    .as_ref()?
                    .read(cx)
                    .value()
                    .trim()
                    .into(),
            })
        });
    }
    pub(in crate::desk) fn finish_archive_jump(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(jump) = self.chat_panels.jump.take() else {
            return;
        };
        if jump.reader.same_scope(&self.shown)
            && self.shown.conversation_id() == jump.chat
            && !self.parked()
            && let Some((i, _)) = self.archive_hit(jump.chat, &jump.query)
        {
            self.find_at(i, &jump.query, w, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msg(user: bool, text: &str) -> Message {
        Message {
            user,
            text: text.into(),
            actor: (!user).then(|| "codex".into()),
            model: None,
            plan: None,
            tools: vec![],
        }
    }

    #[test]
    fn search_skips_commands_but_finds_mixed_case_questions_and_replies() {
        let messages = [
            msg(true, "/agent --save-model http://localhost:7 hidden"),
            msg(true, "/ask --focus 把片尾 SRT 对齐"),
            msg(false, "codex · 帧率 24 fps。\n第 42 条需要往前。"),
        ];
        assert!(hit(&messages, "hidden").is_none());
        assert!(hit(&messages, "--focus").is_none());
        assert!(hit(&messages, "codex").is_none());
        assert!(hit(&messages, "   ").is_none());
        assert_eq!(
            hit(&messages, "srT").unwrap(),
            (1, "把片尾 SRT 对齐".into())
        );
        assert_eq!(hit(&messages, " 42 ").unwrap().0, 2);
    }

    #[test]
    fn search_snippet_includes_late_hit_but_never_copies_the_full_document() {
        let long = format!("{}命中{}", "字幕".repeat(10000), "帧".repeat(10000));
        let (_, body) = hit(&[msg(false, &long)], "命中").unwrap();
        assert!(body.contains("命中"));
        assert!(body.chars().count() < 75);
    }
}
