use super::*;

pub(in crate::desk::ui::chat) struct Preview {
    reader: Observation,
    chat: Id,
    work: Id,
    data: std::result::Result<Brief, String>,
    hint: Option<&'static str>,
}

impl Preview {
    pub(super) fn new(desk: &Desk, data: Brief) -> Self {
        Self {
            reader: Observation::capture(desk),
            chat: desk.conversation_id(),
            work: data.item,
            data: Ok(data),
            hint: None,
        }
    }
    pub(super) fn replace(&mut self, desk: &Desk, raw: &str) {
        self.data = Brief::parse(desk, raw).map_err(|e| e.to_string());
        self.hint = Some("工作与轮次一致。请核对附加内容。");
    }
    pub(super) fn material(&self) -> Option<&Brief> {
        self.data.as_ref().ok()
    }
    pub(in crate::desk::ui::chat) fn current(&self, app: &Workbench) -> bool {
        !app.read_denied
            && app.page == Page::Chat
            && app.offline.is_none()
            && self.reader.is_current(&app.shown)
            && self.chat == app.shown.conversation_id()
            && Some(self.work) == app.shown.focus
    }
}

impl Workbench {
    #[cfg(feature = "team")]
    pub(in crate::desk::ui::chat) fn chat_attempt(
        &self,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let link = RunLink::from_row(row)?;
        let seen = Observation::capture(&self.shown);
        let chat = self.shown.conversation_id();
        let n = row.item.execution.runs.len();
        let color = run_ink(link.status);
        let button = control("chat-run-detail")
            .px(px(3.))
            .gap(px(7.))
            .flex_none()
            .child(icons::icon_at(run_icon(link.status), color, 14.))
            .child(
                caption(format!("第 {n} 次执行 · {}", team::status(link.status)))
                    .text_color(rgb(color))
                    .flex_1(),
            )
            .child(icon(Icon::Right, colors().muted));
        Some(button.on_click(cx.listener(move |app, _, w, cx| {
            if app.page != Page::Chat || app.read_denied || app.input.read(cx).is_composing() {
                return;
            }
            if let Some(key) = link.current(&app.shown)
                && chat == app.shown.conversation_id()
                && seen.is_current(&app.shown)
                && app.offline.is_none()
            {
                app.open_chat_attempt(key, w, cx)
            } else {
                app.error = Some("执行记录已有变化，请在当前工作重新核对。".into());
                cx.notify();
            }
        })))
    }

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
                        app.chat_panels.handoff = Some(Preview::new(&app.shown, data));
                    }
                    cx.notify();
                })),
        )
    }

    fn handoff_preview(&self) -> Option<&Preview> {
        self.chat_panels
            .handoff
            .as_ref()
            .filter(|p| p.current(self))
    }
    pub(super) fn preview_brief(&self) -> Option<&Brief> {
        self.handoff_preview()?.material()
    }
    fn paste_brief(&mut self, cx: &mut Context<Self>) {
        if self.handoff_preview().is_none() {
            return;
        }
        let raw = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default();
        if let Some(preview) = self.chat_panels.handoff.as_mut() {
            preview.replace(&self.shown, &raw);
        }
        cx.notify();
    }

    pub(in crate::desk::ui::chat) fn handoff_panel(
        &self,
        r: &Row,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let preview = self.handoff_preview()?;
        let data = match &preview.data {
            Ok(data) => data,
            Err(message) => {
                return Some(
                    column()
                        .flex_none()
                        .gap_2()
                        .child(section("未导入交接单"))
                        .child(
                            caption(message.clone())
                                .text_color(rgb(colors().red))
                                .whitespace_normal(),
                        )
                        .child(
                            row()
                                .child(
                                    control("brief-retry")
                                        .child("重新粘贴")
                                        .on_click(cx.listener(|app, _, _, cx| app.paste_brief(cx))),
                                )
                                .child(control("brief-reset").child("从当前工作生成").on_click(
                                    cx.listener(|app, _, _, cx| {
                                        if app.handoff_preview().is_some()
                                            && let Some(row) = app.selected()
                                            && let Ok(data) = Brief::new(&app.shown, row)
                                        {
                                            app.chat_panels.handoff =
                                                Some(Preview::new(&app.shown, data));
                                        }
                                        cx.notify();
                                    }),
                                )),
                        ),
                );
            }
        };
        let mut panel = column()
            .flex_none()
            .min_w_0()
            .gap(px(6.))
            .child(section("工作交接"))
            .child(
                caption(preview.hint.unwrap_or("只交接资料和编号，不转交权限。"))
                    .whitespace_normal(),
            )
            .child(
                column()
                    .id("brief-scroll")
                    .max_h(px(176.))
                    .overflow_y_scroll()
                    .bg(rgb(colors().soft))
                    .rounded(px(6.))
                    .px(px(8.))
                    .py(px(6.))
                    .child(data.preview()),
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
                                preview.hint = None;
                                let Ok(data) = &mut preview.data else { return };
                                if data.evidence {
                                    data.evidence = false;
                                    data.result = None;
                                    data.feedback = None;
                                } else if let Err(e) = data.include_result(&row) {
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
                                                if let Some(preview) =
                                                    app.chat_panels.handoff.as_mut()
                                                {
                                                    preview.hint = Some("已复制，含完整编号。");
                                                }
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
                                .on_click(cx.listener(|app, _, _, cx| app.paste_brief(cx))),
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
                )
                .children(self.followup_work(r, cx)),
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
        self.flash(FeedbackLine::Info("已加入草稿，请核对接收方"), cx);
        true
    }
}
