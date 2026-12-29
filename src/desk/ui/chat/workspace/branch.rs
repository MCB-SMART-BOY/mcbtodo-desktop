use super::*;

#[cfg(any(mcb_chat_history, test))]
fn boundary(index: usize, user: bool, raw: &str) -> (usize, Option<&str>) {
    if !user {
        return (index + 1, None);
    }
    // Expanded attachments, commands and focus flags have no automatic
    // meaning in the new conversation. Keep only editable question text.
    let text = prompt_text(raw).trim();
    let text = if text.ends_with(" · 原件不随消息保存〕") {
        text.rsplit_once("\n〔本轮附件 · ").map_or(text, |(q, _)| q)
    } else {
        text
    };
    (
        index,
        (!text.is_empty()
            && text.len() <= 4096
            && !text.contains('\0')
            && !text.contains("\n\n【")
            && !text.starts_with('/'))
        .then_some(text),
    )
}

#[cfg(test)]
#[test]
fn a_branch_retains_whole_turns_and_never_loads_a_command_as_an_edit() {
    assert_eq!(
        boundary(0, true, "/ask --focus 核对字幕"),
        (0, Some("核对字幕"))
    );
    assert_eq!(boundary(1, false, "输出"), (2, None));
    assert_eq!(boundary(2, true, "/done"), (2, None));
    assert_eq!(boundary(4, true, "/ask /done"), (4, None));
    assert_eq!(boundary(6, true, "/ask 思考"), (6, Some("思考")));
    assert_eq!(
        boundary(
            8,
            true,
            "/ask 片尾\n〔本轮附件 · 文本 1 份 · 原件不随消息保存〕"
        ),
        (8, Some("片尾"))
    );
    assert_eq!(
        boundary(10, true, "/ask 片尾\n〔本轮附件 · 我的备注〕"),
        (10, Some("片尾\n〔本轮附件 · 我的备注〕"))
    );
    assert_eq!(boundary(8, true, &"字".repeat(1555)), (8, None));
}

/// Separate selected excerpts from whole-turn branches. Both get a clean lane.
pub(super) struct Branch {
    reader: Observation,
    from: Id,
    title: String,
    quote: String,
    prefix: usize,
    edit: bool,
    previous: HashSet<Id>,
}

impl Branch {
    fn accepts(&self, next: &Desk) -> bool {
        let id = next.conversation_id();
        self.reader.same_scope(next)
            && self.from != id
            && !self.previous.contains(&id)
            && next.messages.len() == self.prefix
            && next
                .conversations()
                .iter()
                .any(|c| c.id == id && c.title == self.title)
    }
}

impl Workbench {
    #[cfg(mcb_chat_history)]
    pub(in crate::desk::ui::chat) fn fork_history(
        &mut self,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_route_chat()
            || self.live.is_some()
            || self.page != Page::Chat
            || self.input.read(cx).is_composing()
            || self.parked()
        {
            self.error = Some("请先核对当前编辑和正在进行的请求。".into());
            cx.notify();
            return;
        }
        let Some(msg) = self.shown.messages.get(index) else {
            return;
        };
        let (prefix, edit) = boundary(index, msg.user, &msg.text);
        let from = self.shown.conversation_id();
        let inventory = self.chat_catalog();
        let Some(parent) = inventory.iter().find(|c| c.id == from) else {
            return;
        };
        let title = format!(
            "分支 · {}",
            parent.title.chars().take(72).collect::<String>()
        );
        self.chat_panels.workspace.branch = Some(Branch {
            reader: Observation::capture(&self.shown),
            from,
            title: title.clone(),
            quote: edit.unwrap_or("").to_owned(),
            prefix,
            edit: true,
            previous: inventory.into_iter().map(|c| c.id).collect(),
        });
        self.submit(Source::Fork(Arc::clone(&self.shown), prefix, title), w, cx);
        if !self.sending {
            self.chat_panels.workspace.branch = None;
        }
    }

    pub(in crate::desk::ui::chat) fn branch_chat(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_route_chat()
            || self.page != Page::Chat
            || self.parked()
            || self.input.read(cx).is_composing()
            || text.trim().is_empty()
        {
            return;
        }
        // The transcript has revalidated the exact message and its selection.
        if text.contains('\0') || text.len() + text.split('\n').count() * 2 + 2 > 4096 {
            self.error = Some("请选择短一些的段落再创建分支。原会话和草稿已保留。".into());
            cx.notify();
            return;
        }
        let from = self.shown.conversation_id();
        let inventory = self.chat_catalog();
        let Some(parent) = inventory.iter().find(|c| c.id == from) else {
            return;
        };
        let title = format!(
            "分支 · {}",
            parent.title.chars().take(72).collect::<String>()
        );
        self.chat_panels.workspace.branch = Some(Branch {
            reader: Observation::capture(&self.shown),
            from,
            title: title.clone(),
            quote: text.to_owned(),
            prefix: 0,
            edit: false,
            previous: inventory.into_iter().map(|c| c.id).collect(),
        });
        self.submit(Source::Button(DeskAction::NewChat(title)), w, cx);
        if !self.routing_chat() && (!self.sending || self.live.is_some()) {
            self.chat_panels.workspace.branch = None;
        }
    }

    pub(in crate::desk) fn finish_branch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(branch) = self.chat_panels.workspace.branch.as_ref() else {
            return;
        };
        if branch.from == self.shown.conversation_id() {
            return;
        }
        let branch = self.chat_panels.workspace.branch.take().unwrap();
        if branch.accepts(&self.shown)
            && self.page == Page::Chat
            && !self.read_denied
            && self.input.read(cx).value().is_empty()
        {
            if branch.edit {
                if !branch.quote.is_empty() {
                    self.append_chat_note(&branch.quote, w, cx);
                }
                self.notice = Some(format!(
                    "已保留 {} 条本机记录。另选接收方后，可在上下文中挑选要带走的前文。",
                    branch.prefix
                ));
            } else {
                self.quote_chat(&branch.quote, None, w, cx);
            }
        }
    }
}
