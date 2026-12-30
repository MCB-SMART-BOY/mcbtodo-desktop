use super::*;
impl Workbench {
    pub(in crate::desk::ui::chat) fn chat_suggestions(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let mode = &self.chat_panels.composer.suggest;
        mode.painted.take();
        let menu = self.suggestion_menu(cx)?;
        let n = menu.rows.len();
        let selected = mode.position(&menu.rows);
        // One compact line leaves the entire submit row reachable in the
        // smallest desktop window, even with selected material.
        let small = width < 490. && (height >= 380. || width < 324.);
        let row_h = if small { 44. } else { 33. };
        let limit = if height < 420. {
            1.
        } else if height < 610. {
            2.
        } else if height < 800. {
            4.
        } else {
            5.
        };
        let c = colors();
        let mut panel = column()
            .min_w_0()
            .flex_none()
            .w_full()
            .rounded_md()
            .border_1()
            .border_color(rgb(c.rule))
            .bg(rgb(c.panel))
            .p_1()
            .gap_0();
        let mut list = column()
            .flex_none()
            .min_w_0()
            .w_full()
            .id("draft-options")
            .track_scroll(&mode.scroll)
            .overflow_y_scroll()
            .gap_0()
            .h(px(row_h * (n as f32).min(limit)));
        let version = self.input_version;
        let cursor = self.input.read(cx).cursor();
        let recipient = std::rc::Rc::new(Recipient::current(&self.shown));
        if let Some(item) = selected.and_then(|i| menu.rows.get(i)) {
            mode.painted.replace(Some(Painted {
                version,
                caret: cursor,
                recipient: recipient.clone(),
                item: item.clone(),
                enter: menu.enter,
            }));
        }
        for (i, item) in menu.rows.into_iter().enumerate() {
            let recipient = recipient.clone();
            let active = Some(i) == selected;
            let title = div()
                .text_size(px(13.))
                .min_w_0()
                .truncate()
                .child(item.title.clone());
            let note = caption(item.detail.clone()).min_w_0().truncate();
            let full = format!("{}\n{}", item.title, item.detail);
            let content = if small {
                column().gap_0().child(title).child(note)
            } else {
                row()
                    .min_w_0()
                    .gap_3()
                    .child(title.max_w(px((width * 0.53).max(130.))).min_w(px(105.)))
                    .child(note.flex_1())
            };
            let entry = control(("draft-option", i))
                .on_mouse_down(gpui_kit::MouseButton::Left, |_, w, _| w.prevent_default())
                .w_full()
                .h(px(row_h))
                .flex_none()
                .min_w_0()
                .justify_start()
                .gap_1()
                .px_2()
                .rounded(px(5.))
                .when(active, |d| d.bg(rgb(c.select)))
                .child(content.min_w_0().flex_1())
                .tooltip(move |w, cx| calendar::hover_note(&full).build(w, cx))
                .when(active, |d| {
                    d.child(caption("Tab").text_color(rgb(c.accent)).flex_none())
                })
                .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                    if e.click_count() != 1
                        || version != app.input_version
                        || *recipient != Recipient::current(&app.shown)
                        || cursor != app.input.read(cx).cursor()
                        || app.chat_drawer(w).is_some()
                    {
                        return;
                    }
                    // Recompute after a tab, inventory or permission update. Never
                    // reinterpret a stale row number as a new file or command.
                    if app
                        .suggestion_menu(cx)
                        .is_some_and(|m| m.rows.contains(&item))
                    {
                        app.take_suggestion(item.action.clone(), w, cx);
                    }
                }));
            list = list.child(entry);
        }
        if n > 0 {
            panel = panel.child(list)
        }
        if (n > 1 && height > 425.) || menu.hint.is_some() || (n > 0 && selected.is_none()) {
            let index = if n > 1 {
                selected
                    .map(|i| format!("{} / {n}", i + 1))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let hint = if selected.is_none() && n > 0 {
                "候选已更新，请重新选择".to_owned()
            } else {
                menu.hint.unwrap_or_else(|| {
                    if menu.enter && !self.chat_options.ctrl_enter {
                        "↑ ↓ 选择     Tab 或回车补全     Esc 收起"
                    } else {
                        "↑ ↓ 选择     Tab 补全     Esc 收起"
                    }
                    .into()
                })
            };
            panel = panel.child(
                row()
                    .w_full()
                    .min_w_0()
                    .px_2()
                    .gap_1()
                    .child(
                        caption(hint)
                            .text_size(px(12.))
                            .line_height(px(19.))
                            .flex_1()
                            .min_w_0(),
                    )
                    .child(caption(index).text_size(px(11.)).flex_none()),
            );
        }
        Some(panel)
    }
}
