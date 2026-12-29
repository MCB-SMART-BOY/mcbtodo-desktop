use super::*;

impl Workbench {
    pub(super) fn current_book(&self) -> Option<&Book> {
        self.chat_panels.workspace.book(self.shown.scope)
    }

    pub(in crate::desk::ui::chat) fn chat_mark(&self, id: Id) -> Mark {
        self.current_book()
            .map(|book| book.shelf.get(id))
            .unwrap_or_default()
    }

    pub(in crate::desk) fn parked(&self) -> bool {
        self.current_book().is_some_and(|b| b.tabs.parked)
    }

    pub(in crate::desk::ui::chat) fn shelf_warning(&self) -> bool {
        self.current_book().is_some_and(|b| b.shelf.warning)
    }

    pub(super) fn can_hide_chat(&self, id: Id, _cx: &App) -> bool {
        self.running_chat(id).is_none()
            && self.waiting_in_chat(id) == 0
            && !(id == self.shown.conversation_id() && self.unread_reply)
            && !self
                .current_book()
                .and_then(|b| b.readings.get(&id))
                .is_some_and(|r| r.unread)
    }

    pub(in crate::desk::ui::chat) fn reopen_chat(&mut self, cx: &mut Context<Self>) {
        let id = self.shown.conversation_id();
        let group = self.visible_group(id);
        let book = self.chat_panels.workspace.book_mut(self.shown.scope);
        book.tabs.visit(id);
        book.folded.remove(&group);
        book.restore(id);
        cx.notify()
    }

    pub(super) fn close_tab(&mut self, id: Id, hide: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat
            || self.routing_chat()
            || (id == self.shown.conversation_id() && !self.can_route_chat())
            || self.read_denied
            || self.chat_input_composing(cx)
            || self.session_composing(cx)
            || (hide && !self.can_hide_chat(id, cx))
        {
            return;
        }
        let active = id == self.shown.conversation_id();
        let scope = self.shown.scope;
        if active {
            if let Some(next) = self.current_book().and_then(|b| b.tabs.neighbor(id)) {
                self.chat_panels.workspace.book_mut(scope).closing = Some((id, next, hide));
                self.select_conversation(scope, next, w, cx);
                return;
            }
            self.dismiss_chat_controls(w, cx);
            w.focus(&self.focus, cx);
        }
        self.chat_panels.workspace.book_mut(scope).close(id, hide);
        cx.notify()
    }

    pub(in crate::desk::ui) fn close_current_tab(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.can_change_tab(w, cx) && !self.parked() {
            self.close_tab(self.shown.conversation_id(), false, w, cx);
        }
    }

    fn can_change_tab(&self, w: &Window, cx: &App) -> bool {
        self.page == Page::Chat
            && !self.read_denied
            && self.settings.is_none()
            && self.lookup.is_none()
            && self.model_picker.is_none()
            && self.chat_rename.is_none()
            && self.chat_drawer(w).is_none()
            && !self.panels.drawer
            && !self.chat_input_composing(cx)
    }

    pub(in crate::desk::ui) fn cycle_chat(
        &mut self,
        reverse: bool,
        recent: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_change_tab(w, cx) {
            return;
        }
        let Some(book) = self.current_book() else {
            return;
        };
        let active = self.shown.conversation_id();
        let next = if recent || book.tabs.parked {
            book.tabs
                .recent
                .iter()
                .copied()
                .find(|id| (*id != active || book.tabs.parked) && !book.shelf.get(*id).hidden)
        } else {
            book.tabs.step(active, reverse)
        };
        if let Some(id) = next {
            self.select_conversation(self.shown.scope, id, w, cx)
        }
    }

    pub(in crate::desk::ui::chat) fn parked_chat(&self, cx: &mut Context<Self>) -> Div {
        let scope = self.shown.scope;
        let current = self.shown.conversation_id();
        let mut center = column().flex_1().justify_center().items_center().gap_3();
        if !self.chat_mark(current).hidden {
            let title = self
                .catalog()
                .into_iter()
                .find(|s| s.id == current)
                .map_or("当前会话".into(), |s| s.title);
            center = center
                .child(crate::reading::inline(&title))
                .children(
                    self.chat_badge(current)
                        .map(|(v, c)| caption(v).text_color(rgb(c))),
                )
                .child(
                    primary_button("reopen-conversation", "重新打开会话").on_click(cx.listener(
                        move |a, _, w, cx| {
                            if a.shown.conversation_id() == current {
                                a.select_conversation(scope, current, w, cx)
                            }
                        },
                    )),
                );
        }
        center
            .child(
                row()
                    .child(
                        control("choose-conversation")
                            .child("查找会话")
                            .on_click(cx.listener(|a, _, w, cx| a.search_conversations(w, cx))),
                    )
                    .child(
                        control("start-conversation")
                            .child("新建会话")
                            .on_click(cx.listener(|a, _, w, cx| a.new_conversation(w, cx))),
                    ),
            )
            .children(self.feedback())
    }
}
