use super::*;

impl Workbench {
    pub(in crate::desk::ui::chat) fn toggle_recap(&mut self, cx: &mut Context<Self>) {
        if self.chat_panels.recap.take().is_none()
            && self.page == Page::Chat
            && !self.parked()
            && !self.read_denied
            && !self.sending
            && !self.routing_chat()
            && self.offline.is_none()
        {
            let rows = rounds(
                &self.shown.messages,
                self.shown.interrupted_prompt().is_some(),
            );
            if rows.is_empty() {
                self.notice = Some(
                    "还没有可以接续的普通问答。命令、已附工作或材料的提问及待核对轮次不会带入。"
                        .into(),
                );
            } else {
                let budget = 3072usize.saturating_sub(self.input.read(cx).value().len());
                self.chat_panels.recap = Some(Review {
                    source: self.shown.clone(),
                    chosen: recent(&rows, budget, true, false),
                    tools: false,
                    compact: true,
                });
            }
        }
        cx.notify();
    }
    pub(in crate::desk::ui::chat) fn recap_toggle(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.sending
            || self.parked()
            || self.read_denied
            || !self
                .shown
                .messages
                .iter()
                .any(|m| !m.user && m.actor.is_some())
        {
            return None;
        }
        Some(
            control("select-recap")
                .child(if self.chat_panels.recap.is_some() {
                    "收起前文"
                } else {
                    "选前文"
                })
                .on_click(cx.listener(|a, _, _, cx| a.toggle_recap(cx))),
        )
    }
    pub(in crate::desk::ui::chat) fn compact_command(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input.update(cx, |s, cx| s.set_value("", w, cx));
        if !self.chat_panels.visible(false, self.viewport_width()) {
            self.toggle_chat_panel(false, w, cx);
        }
        self.chat_panels.recap = None;
        self.toggle_recap(cx);
    }

    fn change_review(&mut self, edit: impl FnOnce(&mut Review), cx: &mut Context<Self>) {
        if self
            .chat_panels
            .recap
            .as_ref()
            .is_some_and(|r| r.current(self))
            && let Some(r) = self.chat_panels.recap.as_mut()
        {
            edit(r);
            cx.notify();
        }
    }

    pub(in crate::desk::ui::chat) fn recap_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let review = self
            .chat_panels
            .recap
            .as_ref()
            .filter(|r| r.current(self))?;
        let rows = review.rows();
        let mut list = column()
            .id("recap-pairs")
            .max_h(px(134.))
            .overflow_y_scroll();
        for (i, item) in rows.iter().enumerate().rev() {
            let selected = review.chosen.contains(&i);
            let name = format!(
                "{} · {}",
                i + 1,
                crate::reading::plain(item.question.lines().next().unwrap_or_default())
                    .chars()
                    .take(38)
                    .collect::<String>()
            );
            let first = item.first;
            list = list.child(
                row()
                    .flex_none()
                    .min_w_0()
                    .child(
                        control(("recap-pair", i))
                            .min_w_0()
                            .flex_1()
                            .justify_start()
                            .child(if selected {
                                icon(Icon::Check, colors().accent)
                            } else {
                                icon(Icon::Chat, colors().muted)
                            })
                            .child(caption(name).min_w_0().flex_1().truncate().text_color(rgb(
                                if selected {
                                    colors().text
                                } else {
                                    colors().subtle
                                },
                            )))
                            .on_click(cx.listener(move |a, _, _, cx| {
                                a.change_review(
                                    |r| {
                                        if r.chosen.contains(&i) {
                                            r.chosen.retain(|v| *v != i)
                                        } else {
                                            r.chosen.push(i)
                                        }
                                    },
                                    cx,
                                )
                            })),
                    )
                    .child(
                        control(("recap-origin", i))
                            .child(icon(Icon::Find, colors().muted))
                            .aria_label("回看原提问")
                            .on_click(cx.listener(move |a, _, w, cx| {
                                if let Some(m) = a.shown.messages.get(first)
                                    && a.chat_panels.recap.as_ref().is_some_and(|r| r.current(a))
                                {
                                    let query = prompt_text(&m.text)
                                        .lines()
                                        .next()
                                        .unwrap_or_default()
                                        .trim()
                                        .chars()
                                        .take(30)
                                        .collect::<String>();
                                    a.dismiss_chat_controls(w, cx);
                                    a.find_at(first, &query, w, cx);
                                }
                            })),
                    ),
            );
        }
        let note = review.note();
        let input = self.input.read(cx).value();
        let bytes =
            note.len() + input.len() + usize::from(!input.is_empty() && !input.ends_with('\n'));
        let oversized = bytes > 4096;
        let count = format!(
            "已选 {} / {} 题 · 共 {bytes} 字节",
            review.chosen.len(),
            rows.len()
        );
        let options =
            row()
                .flex_none()
                .child(control("recent-recap").child("最近").on_click(cx.listener(
                    |a, _, _, cx| {
                        let budget = 3072usize.saturating_sub(a.input.read(cx).value().len());
                        a.change_review(
                            |r| r.chosen = recent(&r.rows(), budget, r.compact, r.tools),
                            cx,
                        );
                    },
                )))
                .child(
                    control("cut-recap")
                        .child(if review.compact {
                            "✓ 摘录"
                        } else {
                            "全文"
                        })
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.change_review(|r| r.compact = !r.compact, cx)
                        })),
                )
                .child(
                    control("tools-recap")
                        .child(if review.tools {
                            "✓ 工具计数"
                        } else {
                            "工具计数"
                        })
                        .on_click(
                            cx.listener(|a, _, _, cx| a.change_review(|r| r.tools = !r.tools, cx)),
                        ),
                );
        let preview = (!note.is_empty()).then(|| {
            let body = if oversized {
                div().child("超过 4096 字节，请减少轮次或选择摘录。")
            } else {
                crate::reading::compact("recap-preview", &crate::reading::written_source(&note))
            };
            column()
                .id("recap-text")
                .min_w_0()
                .flex_none()
                .max_h(px(184.))
                .overflow_y_scroll()
                .bg(rgb(colors().soft))
                .rounded(px(6.))
                .px_2()
                .py_1()
                .child(body.min_w_0().flex_none())
        });
        let actions =
            row()
                .flex_none()
                .when(!oversized && !note.is_empty(), |r| {
                    r.child(outline("recap-add").child("加入草稿").on_click(cx.listener(
                        move |a, _, w, cx| {
                            if a.chat_panels
                                .recap
                                .as_ref()
                                .is_some_and(|r| r.current(a) && r.note() == note)
                            {
                                a.append_chat_note(&note, w, cx);
                            }
                        },
                    )))
                })
                .child(control("cancel-recap").child("收起").on_click(cx.listener(
                    |a, _, _, cx| {
                        a.chat_panels.recap = None;
                        cx.notify();
                    },
                )));
        let hint = "附工作或材料的轮次、命令和未确认结果已略过。摘录保留首尾，点放大镜回看全文。";
        let route = format!(
            "接收方 · {}。只加入草稿，不会立即发送。",
            self.route_label()
        );
        Some(
            column()
                .gap_1()
                .flex_none()
                .min_w_0()
                .child(section("选取已完成的问答"))
                .child(caption(hint).line_height(px(18.)))
                .child(list)
                .child(options)
                .child(caption(count).text_color(rgb(if oversized {
                    colors().red
                } else {
                    colors().subtle
                })))
                .children(preview)
                .child(caption(route).line_height(px(18.)))
                .child(actions)
                .child(rule()),
        )
    }
}
