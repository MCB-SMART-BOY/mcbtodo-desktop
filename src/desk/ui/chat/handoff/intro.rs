//! The open handoff occupies the otherwise empty conversation. Use only the
//! freshly checked object, never turn an old textual quote into a live link.
use super::*;

fn passage(id: &'static str, kind: &'static str, body: &str, secondary: bool) -> Div {
    let c = colors();
    let limit = if secondary { 120 } else { 240 };
    // Each passage has its own parser. An unclosed fence in the bounded
    // introduction can never consume another passage or its source label.
    let snippet;
    let body = if let Some((end, _)) = body.char_indices().nth(limit) {
        snippet = format!("{}…", &body[..end]);
        snippet.as_str()
    } else {
        body
    };
    let content = if secondary {
        crate::reading::compact(id, body)
    } else {
        crate::reading::body(id, body)
    };
    column()
        .min_w_0()
        .flex_none()
        .gap(px(6.))
        .child(caption(kind))
        .child(
            content
                .min_w_0()
                .flex_none()
                .text_size(px(if secondary { 13. } else { 15. }))
                .line_height(px(if secondary { 22. } else { 26. }))
                .text_color(rgb(if secondary { c.subtle } else { c.text })),
        )
}

impl Workbench {
    pub(in crate::desk::ui::chat) fn handoff_intro(
        &self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let brief = self.preview_brief()?;
        if self.shown.drafting()
            || !self.input.read(cx).value().trim().is_empty()
            || self.chat_share.is_some()
        {
            return None;
        }
        let c = colors();
        let mut header = row()
            .flex_none()
            .gap(px(8.))
            .child(icon(Icon::File, c.muted))
            .child(caption("工作交接"))
            .child(caption("·"))
            .child(
                caption(brief.stage_label())
                    .min_w_0()
                    .text_color(rgb(match brief.stage {
                        Stage::Review | Stage::Blocked => c.amber,
                        Stage::Ready => c.positive,
                        _ => c.subtle,
                    })),
            );
        if let Some(day) = brief.due {
            header = header.flex_wrap().child(caption(format!("{day} 截止")));
        }
        let mut page = column()
            .flex_none()
            .min_w_0()
            .pt(px(if compact { 8. } else { 42. }))
            .gap(px(if compact { 14. } else { 22. }))
            .child(
                column().gap(px(9.)).child(header).child(
                    div()
                        .whitespace_normal()
                        .font_weight(FontWeight::SEMIBOLD)
                        .line_height(px(31.))
                        .text_size(px(if compact { 20. } else { 23. }))
                        .child(crate::reading::inline(&brief.title)),
                ),
            );
        for (id, label, value) in [
            ("intro-result", "共享成果", &brief.result),
            ("intro-feedback", "复核意见", &brief.feedback),
        ] {
            if let Some(body) = value.as_deref().filter(|s| !s.trim().is_empty()) {
                page = page.child(passage(id, label, body, false));
            }
        }
        if let Some(guide) = brief.role.as_ref().and_then(role::Hint::guidance) {
            page = page.child(passage("intro-guide", "角色说明 · 待核实", guide, true));
        }
        if let Some(first) = brief.facts.first() {
            page = page.child(passage("intro-fact", "项目笔记 · 待核实", first, true));
            if brief.facts.len() > 1 {
                page = page.child(caption(format!(
                    "另有 {} 条笔记，可在交接原文里核对",
                    brief.facts.len() - 1
                )));
            }
        }
        if !self.chat_panel(false, self.viewport_width()) {
            page = page.child(
                row().child(
                    outline("open-handoff")
                        .h(px(40.))
                        .child(icon(Icon::OpenDetails, c.subtle))
                        .child("核对接收方与材料")
                        .on_click(cx.listener(|app, _, w, cx| {
                            if app.preview_brief().is_some()
                                && !app.chat_panel(false, app.viewport_width())
                            {
                                app.toggle_chat_panel(false, w, cx);
                            }
                        })),
                ),
            );
        } else {
            #[cfg(feature = "team")]
            if let Some(button) = self
                .selected()
                .and_then(|r| self.attempt_control(r, true, cx))
            {
                page = page.child(rule()).child(row().child(button.w(px(174.))));
            }
        }
        Some(page)
    }
}
