use super::*;
use gpui_kit::{MouseButton, component::tooltip::Tooltip};

impl Workbench {
    pub(in crate::desk::ui::chat) fn chat_tabs(
        &self,
        compact: bool,
        sessions: &[Conversation],
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let book = self.current_book()?;
        if compact || book.tabs.open.len() <= 1 || self.chat_rename.is_some() {
            return None;
        }
        let scope = self.shown.scope;
        let active = self.shown.conversation_id();
        let c = colors();
        let mut strip = row()
            .flex_1()
            .min_w_0()
            .gap_1()
            .id("chat-tabs")
            .overflow_x_scroll()
            .track_scroll(&book.tab_scroll);
        for &id in &book.tabs.open {
            let Some(s) = sessions.iter().find(|s| s.id == id) else {
                continue;
            };
            let selected = id == active;
            let title = s.title.clone();
            let info = title.clone();
            let state = self.chat_badge(id);
            let entry = clickable(format!("chat-tab-{id}"))
                .min_w_0()
                .max_w(px(180.))
                .h(px(31.))
                .gap_1()
                .pl(px(10.))
                .pr_1()
                .aria_label(info.clone())
                .aria_selected(selected)
                .text_size(px(13.))
                .text_color(rgb(if selected { c.text } else { c.subtle }))
                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                .child(
                    div()
                        .truncate()
                        .min_w_0()
                        .child(crate::reading::inline(&title)),
                )
                .children(state.map(|(label, ink)| caption(label).flex_none().text_color(rgb(ink))))
                .tooltip(move |w, cx| Tooltip::new(info.clone()).build(w, cx))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |a, _, w, cx| {
                        if a.shown.scope == scope && a.shown.conversation_id() == active {
                            a.close_tab(id, false, w, cx)
                        }
                    }),
                )
                .on_click(cx.listener(move |a, _, w, cx| {
                    if a.shown.conversation_id() == active {
                        a.select_conversation(scope, id, w, cx)
                    }
                }));
            let close = control(format!("close-tab-{id}"))
                .aria_label("关闭会话标签")
                .size(px(25.))
                .px_0()
                .child(icons::icon_at(Icon::Close, c.muted, 12.))
                .tooltip(|w, cx| Tooltip::new("关闭标签，保留会话与运行状态").build(w, cx))
                .on_click(cx.listener(move |a, _, w, cx| {
                    if a.shown.scope == scope && a.shown.conversation_id() == active {
                        a.close_tab(id, false, w, cx)
                    }
                }));
            strip = strip.child(
                row()
                    .flex_none()
                    .gap_0()
                    .rounded(px(7.))
                    .pr(px(2.))
                    .when(selected, |d| d.bg(rgb(c.select)))
                    .when(!selected, |d| d.hover(|h| h.bg(rgb(c.hover))))
                    .child(entry)
                    .child(close),
            );
        }
        Some(row().min_w_0().flex_1().child(strip))
    }
}
