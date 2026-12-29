use super::*;

pub(in crate::desk::ui::chat) struct Preview {
    reader: Observation,
    chat: Id,
    data: Brief,
}

impl Preview {
    pub(in crate::desk::ui::chat) fn current(&self, app: &Workbench) -> bool {
        !app.read_denied
            && app.page == Page::Chat
            && app.offline.is_none()
            && self.reader.is_current(&app.shown)
            && self.chat == app.shown.conversation_id()
            && Some(self.data.item) == app.shown.focus
    }
}

impl Workbench {
    pub(in crate::desk::ui::chat) fn handoff_toggle(
        &self,
        r: &Row,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        if self.read_denied || self.offline.is_some() || r.item.home != self.shown.scope {
            return None;
        }
        let work = r.item.id;
        let obs = Observation::capture(&self.shown);
        let chat = self.shown.conversation_id();
        Some(
            control("chat-handoff")
                .px(px(6.))
                .child("交接")
                .text_color(rgb(colors().info))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.chat_panels.handoff.take().is_none()
                        && obs.is_current(&app.shown)
                        && app.page == Page::Chat
                        && chat == app.shown.conversation_id()
                        && let Some(row) = app.selected().filter(|r| r.item.id == work)
                        && let Ok(data) = Brief::new(&app.shown, row)
                    {
                        app.chat_panels.handoff = Some(Preview {
                            reader: obs.clone(),
                            chat,
                            data,
                        });
                    }
                    cx.notify();
                })),
        )
    }

    fn preview_brief(&self) -> Option<&Brief> {
        self.chat_panels
            .handoff
            .as_ref()
            .filter(|p| p.current(self))
            .map(|p| &p.data)
    }

    pub(in crate::desk::ui::chat) fn handoff_panel(
        &self,
        r: &Row,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let data = self.preview_brief()?;
        let mut panel = column()
            .flex_none()
            .min_w_0()
            .gap(px(6.))
            .child(section("工作交接"))
            .child(caption(
                "仅复制下面的资料与工作标识。不会分配工作或沿用授权。",
            ))
            .child(
                column()
                    .id("brief-scroll")
                    .max_h(px(176.))
                    .overflow_y_scroll()
                    .bg(rgb(colors().soft))
                    .rounded(px(6.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(
                        data.note()
                            .lines()
                            .map(|s| s.strip_prefix("> ").unwrap_or(s))
                            .collect::<Vec<_>>()
                            .join("\n"),
                    ),
            );
        if let Some(hint) = &data.role {
            panel = panel.child(caption(if hint.matches(&self.shown) {
                "当前接收方与建议一致。请核对角色说明，原权限不变。"
            } else if self.shown.agent_name() == "local" {
                "将作为本机记录。若要发送，请手动选择建议的程序和模型。"
            } else {
                "当前程序或模型与建议不同，请先切换接收方。"
            }));
        }
        if r.item.execution.runs.last().is_some_and(|last| {
            last.status != RunStatus::Running
                && last.agent_delivery != Some(AgentDelivery::ReceiptOnly)
        }) {
            panel = panel.child(
                row().flex_none().child(
                    control("brief-report")
                        .child(if data.evidence {
                            "去掉成果与复核意见"
                        } else {
                            "附上成果与复核意见"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(row) = app.selected().cloned()
                                && app.preview_brief().is_some()
                                && let Some(preview) = app.chat_panels.handoff.as_mut()
                            {
                                if preview.data.evidence {
                                    preview.data.evidence = false;
                                    preview.data.result = None;
                                    preview.data.feedback = None;
                                } else if let Err(e) = preview.data.include_result(&row) {
                                    app.error = Some(e.to_string());
                                }
                                cx.notify();
                            }
                        })),
                ),
            );
        }
        Some(
            panel
                .child(
                    row()
                        .flex_none()
                        .child(
                            control("brief-copy")
                                .child("复制交接单")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    if let Some(data) = app.preview_brief() {
                                        match data.encode() {
                                            Ok(text) => {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    text,
                                                ));
                                                app.notice = Some(
                                                "交接单已复制，可在绑定项目中用 check-brief 核对。"
                                                    .into(),
                                            );
                                            }
                                            Err(error) => app.error = Some(error.to_string()),
                                        }
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(
                            control("brief-import")
                                .child("粘贴核对")
                                .on_click(cx.listener(|app, _, _, cx| {
                                    if app.preview_brief().is_none() {
                                        return;
                                    }
                                    let text = cx
                                        .read_from_clipboard()
                                        .and_then(|item| item.text())
                                        .unwrap_or_default();
                                    match Brief::parse(&app.shown, &text) {
                                        Ok(data) => {
                                            if let Some(p) = app.chat_panels.handoff.as_mut() {
                                                p.data = data;
                                            }
                                            app.notice =
                                                Some("工作与轮次一致。请核对附加内容。".into());
                                        }
                                        Err(error) => app.error = Some(error.to_string()),
                                    }
                                    cx.notify();
                                })),
                        ),
                )
                .child(
                    row()
                        .flex_none()
                        .child(
                            outline("brief-insert")
                                .child("加入草稿")
                                .on_click(cx.listener(|app, _, w, cx| {
                                    if let Some(data) = app.preview_brief() {
                                        app.append_chat_note(&data.note(), w, cx);
                                    }
                                })),
                        )
                        .child(control("brief-close").child("收起").on_click(cx.listener(
                            |app, _, _, cx| {
                                app.chat_panels.handoff = None;
                                cx.notify();
                            },
                        ))),
                ),
        )
    }

    // Insert only as literal material, after (never over) existing draft text.
    pub(in crate::desk::ui::chat) fn append_chat_note(
        &mut self,
        note: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let field = self.input.read(cx);
        if self.read_denied
            || self.offline.is_some()
            || self.page != Page::Chat
            || field.is_composing()
            || self.shown.confirm
            || self.routing_chat()
            || note.is_empty()
        {
            return false;
        }
        let text = field.value();
        if self.shown.agent_name() != "local"
            && let Err(e) = check_reference(&self.shown, note, self.shown.agent_access().focus)
        {
            self.error = Some(e);
            cx.notify();
            return false;
        }
        let newline = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        if text.trim_start().starts_with('/')
            || text.len() + newline.len() + note.len() > 4096
            || note.contains('\0')
        {
            self.error =
                Some("请在普通消息中加入较短材料，合计最多 4096 字节。原草稿已保留。".into());
            cx.notify();
            return false;
        }
        let at = text.len();
        self.dismiss_chat_controls(w, cx);
        self.input.update(cx, |field, cx| {
            field.set_selected_range(at..at, cx);
            field.insert(format!("{newline}{note}"), w, cx);
            field.focus(w, cx);
        });
        self.notice = Some("已加入草稿。请核对接收方和内容后再发送。".into());
        cx.notify();
        true
    }
}
