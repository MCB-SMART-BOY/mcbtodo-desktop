use super::*;

pub(in crate::desk::ui::chat) struct Preview {
    reader: Observation,
    chat: Id,
    work: Id,
    data: std::result::Result<Brief, String>,
    #[cfg(target_os = "linux")]
    targets: Option<Vec<role::Target>>,
    hint: Option<&'static str>,
    show_access: bool,
    show_note: bool,
    show_source: bool,
}

impl Preview {
    pub(super) fn new(desk: &Desk, data: Brief) -> Self {
        Self {
            reader: Observation::capture(desk),
            chat: desk.conversation_id(),
            work: data.item,
            data: Ok(data),
            #[cfg(target_os = "linux")]
            targets: None,
            hint: None,
            show_access: false,
            show_note: false,
            show_source: false,
        }
    }
    pub(super) fn replace(&mut self, desk: &Desk, raw: &str) {
        self.show_access = false;
        self.show_note = false;
        self.show_source = false;
        #[cfg(target_os = "linux")]
        {
            self.targets = None;
        }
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
        self.attempt_control(row, false, cx)
    }

    #[cfg(feature = "team")]
    pub(super) fn attempt_control(
        &self,
        row: &Row,
        detailed: bool,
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
                caption(
                    if link.receipt_only && link.status == RunStatus::PendingReview {
                        format!("查看第 {n} 次收件回执")
                    } else if detailed && link.status == RunStatus::PendingReview {
                        format!("查看第 {n} 次交付")
                    } else {
                        format!("第 {n} 次执行 · {}", team::status(link.status))
                    },
                )
                .text_color(rgb(color))
                .flex_1(),
            )
            .child(icon(Icon::Right, colors().muted));
        Some(button.on_click(cx.listener(move |app, _, w, cx| {
            if app.page != Page::Chat || app.read_denied || app.chat_input_composing(cx) {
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
        if self.read_denied
            || self.offline.is_some()
            || r.item.home != self.shown.scope
            || r.item.inbox
        {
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

    // Switching a recipient must keep the work and the handoff on screen.
    // Commands, active turns and local projects retain the full disclosure.
    pub(in crate::desk::ui::chat) fn brief_disclosure(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let preview = self.handoff_preview()?;
        preview.material()?;
        let desk = &self.shown;
        if self.live.is_some()
            || desk.agent_project().is_some()
            || self.input.read(cx).value().trim_start().starts_with('/')
        {
            return None;
        }
        let open = preview.show_access;
        let name = agent_label(desk.agent_name());
        let label = match desk.active_model() {
            Some((model, _)) => format!("{name} · {}", picker::display_name(model)),
            None => name.to_owned(),
        };
        let header = control("brief-access")
            .w_full()
            .min_w_0()
            .flex_none()
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(caption(if desk.agent_name() == "local" {
                "保存范围"
            } else {
                "发送范围"
            }))
            .child(icon(
                if open { Icon::Down } else { Icon::Right },
                colors().muted,
            ))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.handoff_preview().is_some()
                    && let Some(panel) = app.chat_panels.handoff.as_mut()
                {
                    panel.show_access = !open;
                    cx.notify();
                }
            }));
        let mut group = column().flex_none().min_w_0().child(header);
        if open {
            group = group.child(self.turn_preview(cx));
        } else if desk.agent_name() != "local" {
            let access = desk.agent_access();
            let warning = access.blocked(self.chat_share.is_some());
            group = group.child(
                caption(warning.unwrap_or(if access.tools {
                    "可能联网、计费及请求工具审批。"
                } else {
                    "可能联网、计费。工作台工具已关闭。"
                }))
                .whitespace_normal()
                .text_color(rgb(if warning.is_some() {
                    colors().amber
                } else {
                    colors().muted
                })),
            );
        }
        Some(group)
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
        let local = self.shown.agent_name() == "local";
        let wrong = data
            .role
            .as_ref()
            .is_some_and(|hint| !hint.matches(&self.shown));
        let c = colors();
        let mut panel = column().flex_none().min_w_0().gap(px(10.));
        let mut summary = column().flex_none().min_w_0().gap(px(4.));
        if self.viewport_width() <= FLOATING_CONTEXT_MAX
            || !self.shown.messages.is_empty()
            || !self.input.read(cx).value().is_empty()
            || self.chat_share.is_some()
            || self.shown.drafting()
        {
            summary = summary
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .whitespace_normal()
                        .child(crate::reading::inline(&data.title)),
                )
                .child(caption(data.stage_label()).whitespace_normal());
            #[cfg(feature = "team")]
            {
                summary = summary.children(self.chat_attempt(r, cx));
            }
        }
        // Keep the actual recipient separate from the suggested one. An open
        // project, command or running turn always gets the full disclosure.
        let access = self
            .brief_disclosure(cx)
            .unwrap_or_else(|| self.turn_preview(cx));
        panel = panel.child(summary).child(section("接收方")).child(access);
        if let Some(hint) = &data.role
            && wrong
        {
            panel = panel.child(
                caption(hint.suggestion(&self.shown))
                    .text_color(rgb(c.subtle))
                    .whitespace_normal(),
            );
            #[cfg(target_os = "linux")]
            if let Some(program) = hint.registered(self)
                && self.offer_handoff_choice(cx)
            {
                panel = panel.child(self.handoff_options(program, preview.targets.as_deref(), cx));
            } else if !local {
                panel =
                    panel.child(caption("请先核对程序与模型，再加入草稿。").whitespace_normal());
            }
            #[cfg(not(target_os = "linux"))]
            if !local {
                panel =
                    panel.child(caption("请先核对程序与模型，再加入草稿。").whitespace_normal());
            }
        }
        let mut included = vec!["进度".to_owned()];
        if data.evidence {
            included.push("成果及复核".into());
        }
        if data.role.is_some() {
            included.push("角色".into());
        }
        if !data.facts.is_empty() {
            included.push(format!("{} 条笔记", data.facts.len()));
        }
        let detail = preview.show_note;
        let toggle = control("brief-show-text")
            .px_0()
            .h(px(28.))
            .gap_1()
            .text_color(rgb(c.info))
            .child(if detail {
                "收起交接单"
            } else {
                "查看交接单"
            })
            .child(icon(if detail { Icon::Down } else { Icon::Right }, c.muted))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.handoff_preview().is_some()
                    && let Some(p) = app.chat_panels.handoff.as_mut()
                {
                    p.show_note = !detail;
                    cx.notify();
                }
            }));
        panel = panel
            .child(rule())
            .child(
                row()
                    .flex_none()
                    .child(section("交接内容"))
                    .child(div().flex_1())
                    .child(toggle),
            )
            .child(
                caption(included.join("、"))
                    .whitespace_normal()
                    .text_color(rgb(c.subtle)),
            );
        if data.role.is_some() || !data.facts.is_empty() {
            panel = panel.child(caption("请核实外来说明。权限不随交接转移。").whitespace_normal());
        }
        if detail {
            let source = preview.show_source;
            let switch = control("brief-read-mode")
                .px_0()
                .text_color(rgb(c.info))
                .child(if source {
                    "阅读交接单"
                } else {
                    "核对草稿原文"
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.handoff_preview().is_some()
                        && let Some(p) = app.chat_panels.handoff.as_mut()
                    {
                        p.show_source = !source;
                        cx.notify();
                    }
                }));
            let mut paper = column()
                .min_w_0()
                .flex_none()
                .gap_1()
                .whitespace_normal()
                .px(px(8.))
                .py(px(6.))
                .border_l_2()
                .border_color(rgb(c.edge))
                .child(row().flex_none().child(switch));
            if source {
                // The exact same quote, including full run ID and freshness
                // marker, that the separate "add to draft" button inserts.
                paper = paper.child(div().min_w_0().flex_none().child(data.note()));
            } else {
                let view = data.reading();
                paper = paper
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::reading::inline(&view.title)),
                    )
                    .child(
                        caption(view.details.join("\n"))
                            .whitespace_normal()
                            .flex_none(),
                    );
                for (i, (label, body)) in view.passages.iter().enumerate() {
                    paper = paper
                        .child(caption(*label).mt_1().flex_none())
                        .child(crate::reading::compact(("brief-passage", i), body).flex_none());
                }
            }
            panel = panel.child(paper);
        }
        if let Some(line) = preview.hint {
            panel = panel.child(caption(line).text_color(rgb(c.info)).whitespace_normal());
        }
        if r.item.execution.runs.last().is_some_and(|last| {
            last.status != RunStatus::Running
                && last.agent_delivery != Some(AgentDelivery::ReceiptOnly)
        }) {
            panel = panel.child(
                row().flex_none().child(
                    control("brief-report")
                        .px_0()
                        .h(px(26.))
                        .text_color(rgb(c.info))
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
        if !wrong || local {
            let insert = if wrong {
                outline("brief-insert").child("加入本机草稿")
            } else {
                crate::components::primary_button("brief-insert", "加入草稿")
            };
            panel = panel.child(insert.w_full().on_click(cx.listener(|app, _, w, cx| {
                if let Some(data) = app.preview_brief() {
                    app.append_chat_note(&data.note(), w, cx);
                }
            })));
        }
        Some(
            panel
                .child(
                    row()
                        .flex_none()
                        .child(control("brief-copy").px_0().child("复制交接单").on_click(
                            cx.listener(|app, _, _, cx| {
                                if let Some(data) = app.preview_brief() {
                                    match data.encode() {
                                        Ok(text) => {
                                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                                            if let Some(preview) = app.chat_panels.handoff.as_mut()
                                            {
                                                preview.hint = Some("已复制，含完整编号。");
                                            }
                                        }
                                        Err(error) => app.error = Some(error.to_string()),
                                    }
                                    cx.notify();
                                }
                            }),
                        ))
                        .child(div().flex_1())
                        .child(
                            control("brief-import")
                                .px_0()
                                .child("粘贴核对")
                                .on_click(cx.listener(|app, _, _, cx| app.paste_brief(cx))),
                        ),
                )
                .child(rule())
                .children(self.followup_work(r, cx)),
        )
    }

    #[cfg(target_os = "linux")]
    fn offer_handoff_choice(&self, cx: &App) -> bool {
        !self.sending
            && !self.parked()
            && !self.routing_chat()
            && !self.shown.confirm
            && self.shown.agent_project().is_none()
            && self.settings.is_none()
            && self.model_picker.is_none()
            && self.form.is_none()
            && !self.chat_input_composing(cx)
    }

    #[cfg(target_os = "linux")]
    fn handoff_options(
        &self,
        program: &str,
        targets: Option<&[role::Target]>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut group = column().gap_1().flex_none();
        if let Some(targets) = targets {
            group = group.child(
                caption(if targets.is_empty() {
                    "本机没有完全匹配的已存连接。请在输入框下方手动选择。"
                } else if self.chat_share.is_some() {
                    "切换将移除工作附件。保留文字，不会发送。"
                } else {
                    "仅切换当前会话，不发送，不改默认连接。"
                })
                .whitespace_normal(),
            );
            for (index, target) in targets.iter().cloned().enumerate() {
                let service = &target.service;
                let detail =
                    if service.endpoint.strip_prefix("http://") == Some(service.name.as_str()) {
                        format!(
                            "{} · {}\n{}",
                            agent_label(program),
                            service.model,
                            service.endpoint
                        )
                    } else {
                        format!("{} · {}\n{}", service.name, service.model, service.endpoint)
                    };
                group = group.child(
                    column()
                        .gap(px(3.))
                        .flex_none()
                        .child(
                            caption(detail)
                                .whitespace_normal()
                                .text_color(rgb(colors().text)),
                        )
                        .child(
                            crate::components::primary_button(
                                ("brief-use", index),
                                format!("切换到 {}", agent_label(program)),
                            )
                            .on_click(cx.listener(
                                move |app, _, w, cx| {
                                    app.use_brief_target(target.clone(), w, cx);
                                },
                            )),
                        ),
                );
            }
        }
        let label = if targets.is_some() {
            "收起接收方".to_string()
        } else {
            format!("核对 {} 连接", agent_label(program))
        };
        group.child(
            (if targets.is_some() {
                control("brief-check-target").child(label)
            } else {
                crate::components::primary_button("brief-check-target", label)
            })
            .on_click(cx.listener(|app, _, _, cx| {
                if !app.offer_handoff_choice(cx) {
                    return;
                }
                let options = app
                    .preview_brief()
                    .and_then(|data| data.role.as_ref())
                    .and_then(|hint| hint.destinations(app));
                if let Some(brief) = app.chat_panels.handoff.as_mut() {
                    if brief.targets.take().is_none() {
                        brief.targets = Some(options.unwrap_or_default());
                    }
                    cx.notify();
                }
            })),
        )
    }

    #[cfg(target_os = "linux")]
    fn use_brief_target(&mut self, target: role::Target, w: &mut Window, cx: &mut Context<Self>) {
        if !self.offer_handoff_choice(cx) {
            return;
        }
        // Read again only on click. A service removed and recreated at the
        // same URL or a new role revision must be reviewed again.
        let current = self
            .handoff_preview()
            .filter(|p| {
                p.targets
                    .as_ref()
                    .is_some_and(|rows| rows.contains(&target))
            })
            .and_then(|p| p.material()?.role.as_ref())
            .filter(|hint| !hint.matches(&self.shown))
            .and_then(|hint| hint.destinations(self));
        if let Some(p) = self.chat_panels.handoff.as_mut() {
            p.targets = None;
        }
        if !current.is_some_and(|rows| rows.contains(&target)) {
            self.error = Some("交接单或本机连接已有变化，请重新核对接收方。".into());
            cx.notify();
            return;
        }
        self.submit(Source::Button(DeskAction::Agent(target.select())), w, cx);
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
            || self.chat_input_composing(cx)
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
        self.flash(FeedbackLine::DRAFT, cx);
        true
    }
}
