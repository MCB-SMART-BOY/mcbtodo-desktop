use super::*;

/// A branch is an explicit quote in a new editor. Do not copy the source
/// channel, its attachments, permissions, pending messages or tool results.
pub(super) struct Branch {
    reader: Observation,
    from: Id,
    title: String,
    quote: String,
    previous: HashSet<Id>,
}

impl Branch {
    fn accepts(&self, next: &Desk) -> bool {
        let id = next.conversation_id();
        self.reader.same_scope(next)
            && self.from != id
            && !self.previous.contains(&id)
            && next.messages.is_empty()
            && next
                .conversations()
                .iter()
                .any(|c| c.id == id && c.title == self.title)
    }
}

impl Workbench {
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
            self.quote_chat(&branch.quote, w, cx);
        }
    }
}
