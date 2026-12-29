//! Explain the actual scope of one question. The public SDK exposes the
//! applicable policy, not a final packet or a guarantee of provider history.
use super::*;

impl TurnReceipt {
    /// A prior success is secondary to a warning on the current draft.
    /// Never hide uncertain outcomes or an action the user may still need.
    pub(in crate::desk) fn visible_with_feedback(&self, warning: bool) -> bool {
        #[cfg(feature = "team")]
        if self.state.timing.is_some() {
            return true;
        }
        !warning
            || !self.delivered
            || self.needs_check()
            || self.state.progress != QuestionProgress::Received
            || self.copy_text.is_some()
            || self.prompt.is_some()
    }

    pub(in crate::desk) fn needs_check(&self) -> bool {
        let uncertain = self.state.progress == QuestionProgress::Unknown;
        #[cfg(feature = "team")]
        let uncertain =
            uncertain
                || self.state.timing.as_ref().is_some_and(|t| {
                    !matches!(t.stage, team::Stage::Review | team::Stage::NotSent)
                });
        self.only_here || self.plan_unknown || uncertain
    }

    pub(in crate::desk) fn copy_for(prompt: &str, reply: Option<&Message>) -> Option<String> {
        // This SDK return belongs to the worker that handled the question.
        // Never search history, even when two prompts are byte-for-byte equal.
        let message = reply.filter(|m| !m.user && !m.text.trim().is_empty())?;
        Some(format!("{}\n\n{}", prompt_text(prompt), message.text))
    }

    pub(in crate::desk) fn copy_at(&self, id: Id, read_denied: bool) -> Option<&str> {
        if read_denied || self.id != id || self.state.progress != QuestionProgress::Received {
            return None;
        }
        self.copy_text.as_deref()
    }

    fn reply_status(&self) -> &'static str {
        use std::sync::atomic::Ordering;
        match (
            self.state.progress,
            self.state.cancel.load(Ordering::Acquire),
        ) {
            (QuestionProgress::Received, true) => "已请求停止，仍收到程序返回",
            (QuestionProgress::Received, false) if self.delivered => "上一轮已回复",
            (QuestionProgress::Received, false) => "已收到程序返回",
            (QuestionProgress::NotSent, _) => "未发送提问",
            (QuestionProgress::Unknown, true) => "已请求停止 · 程序终态待核对",
            (QuestionProgress::Unknown, false) => "整轮结果未确认，请先核对，勿重发",
        }
    }
}

impl Workbench {
    pub(super) fn turn_receipt(&self, cx: &mut Context<Self>) -> Option<Div> {
        let receipt = self
            .last_turn
            .as_ref()
            .filter(|r| r.visible_with_feedback(self.error.is_some() || self.offline.is_some()))?;
        let key = receipt.id;
        let mut status = vec![receipt.reply_status()];
        if receipt.plan_unknown {
            status.push("计划回执待核对 · 请勿重复提问");
        }
        if receipt.only_here {
            status.push("本机留存未确认，请先复制可见内容");
        }
        #[cfg(feature = "team")]
        let observed = receipt.state.timing.as_ref().and_then(|timing| {
            self.shown
                .view
                .rows
                .iter()
                .find(|r| r.item.id == timing.item && r.item.home == timing.scope)?
                .item
                .execution
                .runs
                .iter()
                .find(|r| r.id == timing.run && r.started_by == self.shown.user_id())
        });
        #[cfg(feature = "team")]
        if let Some(timing) = &receipt.state.timing {
            use mcbtodo_client::desk::AgentDelivery;
            status.push(match observed.and_then(|r| r.agent_delivery) {
                Some(AgentDelivery::Shared) => "已共享核对后的摘要 · 对话未附上",
                Some(AgentDelivery::ReceiptOnly) => "仅共享收件与起止时间 · 未共享成果",
                None => timing.label(),
            });
        }
        let mut card = row()
            .flex_none()
            .flex_wrap()
            .rounded_md()
            .px_2()
            .py_1()
            .bg(rgb(colors().panel))
            .child(
                caption(status.join("　·　"))
                    .text_color(rgb(if receipt.needs_check() {
                        colors().amber
                    } else {
                        colors().muted
                    }))
                    .flex_1()
                    .min_w(px(130.))
                    .line_height(px(19.)),
            );
        #[cfg(feature = "team")]
        if let Some(timing) = &receipt.state.timing
            && !self.sending
        {
            let (scope, item, run) = (timing.scope, timing.item, timing.run);
            let known = observed.is_some();
            if self.shown.scope == scope
                && self.can_write()
                && self.shown.can_write_work()
                && self.offline.is_none()
                && !self.read_denied
                && !self.shown.confirm
                && !self.team_panel.editing()
                && let Some(update) =
                    observed.and_then(|r| timing.repair_receipt(r, self.shown.user_id()))
            {
                let seen = Observation::capture(&self.shown);
                card = card.child(
                    control("timed-receive")
                        .child("仅补记收件")
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                            if ev.click_count() == 1
                                && app.can_write()
                                && app.shown.can_write_work()
                                && app.offline.is_none()
                                && !app.read_denied
                                && !app.shown.confirm
                                && !app.team_panel.editing()
                                && app.last_turn.as_ref().is_some_and(|last| last.id == key)
                                && Observation::capture(&app.shown) == seen
                            {
                                app.submit(Source::Runs(vec![update.clone()]), w, cx);
                            }
                        })),
                );
            }
            if self.shown.scope == scope
                && self.can_write()
                && self.shown.can_write_work()
                && self.offline.is_none()
                && !self.read_denied
                && !self.shown.confirm
                && observed.is_some_and(|r| r.can_deliver(self.shown.user_id()))
            {
                let seen = Observation::capture(&self.shown);
                card = card.child(
                    control("timed-deliver")
                        .child("核对并交付")
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                            if ev.click_count() == 1
                                && !app.sending
                                && !app.read_denied
                                && app.last_turn.as_ref().is_some_and(|last| last.id == key)
                                && Observation::capture(&app.shown) == seen
                            {
                                app.open_run(scope, item, run, w, cx);
                                app.open_delivery(item, run, w, cx);
                            }
                        })),
                );
            }
            card = card.child(
                control("timed-result")
                    .child(if known {
                        "查看执行"
                    } else {
                        "核对记录"
                    })
                    .text_color(rgb(colors().accent))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.last_turn.as_ref().is_some_and(|last| last.id == key) {
                            if known {
                                app.open_run(scope, item, run, w, cx);
                            } else {
                                app.open_center(w, cx);
                            }
                        }
                    })),
            );
        }
        if receipt.copy_at(key, self.read_denied).is_some() {
            card = card.child(
                control("copy-turn")
                    .child("复制本轮")
                    .text_color(rgb(colors().accent))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(text) = app
                            .last_turn
                            .as_ref()
                            .and_then(|last| last.copy_at(key, app.read_denied))
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                            app.flash(FeedbackLine::Done("已复制本轮可见内容"), cx);
                        }
                    })),
            );
        }
        #[cfg(mcb_chat_history)]
        if !receipt.needs_check() {
            card = card.children(self.usage_badge(key, cx));
        }
        if receipt.prompt.is_some() && !receipt.state.can_recover(receipt.plan_unknown) {
            card = card.child(
                control("copy-original-question")
                    .child("复制提问文字")
                    .text_color(rgb(colors().accent))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !app.read_denied
                            && !app.sending
                            && let Some(last) = app.last_turn.as_ref().filter(|last| last.id == key)
                            && let Some(prompt) = last.prompt.as_deref()
                        {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                prompt_text(prompt).to_owned(),
                            ));
                            app.flash(FeedbackLine::Info("已复制提问，不含工作或材料"), cx);
                        }
                    })),
            );
        }
        if receipt.plan_unknown && !self.sending {
            card = card.child(open_page(
                "turn-plan",
                "查计划",
                Icon::Plan,
                Page::Review,
                cx,
            ));
        }
        Some(
            card.child(
                control("clear-turn-receipt")
                    .children(
                        receipt
                            .needs_check()
                            .then(|| caption("已核对").text_color(rgb(colors().accent))),
                    )
                    .children((!receipt.needs_check()).then(|| icon(Icon::Close, colors().muted)))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.last_turn.as_ref().is_some_and(|last| last.id == key) {
                            app.last_turn = None;
                            cx.notify();
                        }
                    })),
            ),
        )
    }

    pub(super) fn turn_preview(&self, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let agent = desk.agent_name();
        let line = self.input.read(cx).value();
        let local = agent == "local";
        let slash = line.trim_start().starts_with('/');
        let ask = line.split_whitespace().next() == Some("/ask");
        let mut card = column()
            .gap_2()
            .flex_none()
            .child(section(if self.live.is_some() {
                "正在处理的提问"
            } else if slash && !ask {
                "工作台命令"
            } else if local {
                "本机记录"
            } else {
                "本轮发送范围"
            }));
        if self.live.is_none() && (local || slash && !ask) {
            return card.child(
                caption(if ask {
                    "先选择接收提问的 Agent，当前不会发送。"
                } else if slash {
                    "命令由工作台解释，可能更改数据。请先核对命令和当前选择。"
                } else if desk.conversation_warning().is_some() {
                    "本机档案不可用。记录可能只在本窗口可见。"
                } else {
                    "普通文字记在本机会话。以 / 开头的命令按其操作处理。"
                })
                .line_height(px(20.)),
            );
        }
        let attached = self.live.as_ref().map_or_else(
            || {
                if ask {
                    Desk::shares_focus(&line)
                } else {
                    self.chat_share.is_some()
                }
            },
            |live| live.attached,
        );
        let access = desk.agent_access();
        let model = desk.active_model();
        card = card
            .child(rule())
            .child(section("接收方"))
            .child(caption(agent_label(agent)).text_color(rgb(colors().subtle)));
        if let Some((name, _)) = model {
            card = card.child(caption(picker::display_name(name).to_owned()).line_height(px(19.)));
        }
        if let Some(project) = desk.agent_project() {
            card = card
                .child(caption(format!("本机项目 · {}", project.path().display())))
                .child(caption(format!("程序 · {}", project.program().display())));
        }
        let connection = match model {
            Some((_, true)) => "已有配置 · 最终上游由外部配置决定，可能联网、计费。",
            Some((_, false)) if desk.active_service_id().is_some() => {
                "已选择本机服务 · 地址已隐藏。程序与模型匹配仍需核验。"
            }
            Some((_, false)) if desk.active_endpoint().is_some() => {
                "本机模型配置 · 实际连接由程序启动时核验。"
            }
            Some((_, false)) => "模型由程序配置，实际服务需核实，可能联网、计费。",
            None => "由程序配置决定 · 未核验最终模型与上游。",
        };
        card = card.child(caption(connection).line_height(px(20.)));
        #[cfg(target_os = "linux")]
        let protocol = self.agents.protocol(agent);
        #[cfg(not(target_os = "linux"))]
        let protocol: Option<&str> = None;
        let text_only = !desk.accepts_focus_edits();
        let protocol_status = match protocol {
            _ if desk.agent_project().is_some() => "使用原生配置和登录。项目切换后重新选择。",
            Some("pi") => "已发现 Pi · 本轮仅文字",
            Some("text") => "已发现文字程序 · 本轮仅文字",
            Some("json") => "已发现自定义 JSON 程序",
            Some("cli") => "命令行 · 隔离的单轮请求",
            Some("acp") => "ACP · 仅在程序声明支持时尝试续接会话",
            Some("codex" | "opencode") => "已发现程序 · 握手与模型仍需核验",
            _ if !cfg!(target_os = "linux") => "此平台不支持外部提问",
            _ => "程序状态未核验 · 请查看连接设置",
        };
        card = card.child(caption(protocol_status).line_height(px(20.)));
        if let Some(reason) = access.blocked(attached) {
            card = card.child(caption(reason).text_color(rgb(colors().amber)));
        }
        card = card.child(rule()).child(section("将发送的材料")).child(
            caption(if attached {
                format!(
                    "提问、{} · {}、工作标题、计划时段、截止日和就绪状态。",
                    desk.view.date, desk.zone
                )
            } else {
                "本轮提问，不主动附工作字段。".into()
            })
            .line_height(px(20.)),
        );
        #[cfg(all(feature = "team", target_os = "linux"))]
        {
            let names = self.live.as_ref().map_or_else(
                || {
                    self.agents
                        .chat
                        .iter()
                        .map(|s| s.name.as_str())
                        .collect::<Vec<_>>()
                },
                |l| l.skills.iter().map(String::as_str).collect(),
            );
            if !names.is_empty() {
                card = card.child(
                    caption(format!("附上所选技能全文 · {}", names.join("、")))
                        .line_height(px(20.)),
                );
            }
        }
        let history = if composer::MODEL_EDITORS.contains(&agent) || protocol == Some("acp") {
            "程序可能附加说明、尝试复用历史。界面记录与程序历史独立，未确认是否恢复。"
        } else {
            "程序可能附加说明。外部历史与转发由程序决定。"
        };
        let tools = if desk.agent_project().is_some() {
            "以你的系统账号工作。原程序可以访问账号可见的文件、配置和工具，可能修改文件或联网。请核对原程序和工作台显示的审批请求。"
        } else if !access.tools {
            "当前程序、连接或权限未开放工作台工具。"
        } else if protocol == Some("acp") {
            "ACP 工具请求需逐次核对。工作台不提供 Vault 根目录或原生 CLI。"
        } else if !composer::cli_eligible(desk) {
            "可请求工具审批，当前范围或身份不提供原生 CLI。"
        } else if attached {
            "可请求工具审批。若已授权原生 CLI，本轮仅可查询。"
        } else {
            "可请求工具审批。若已单独授权原生 CLI，也可能逐次请求写入。"
        };
        let draft = if !attached || text_only || protocol.is_none() || !access.draft {
            "本轮不提供附件转共享草案。"
        } else {
            "仅能为所附工作建议标题、截止日和时段等修改，最多 3 项。建议进入当前范围的计划，具备该计划查看权限的成员可读。"
        };
        card.child(caption(history).line_height(px(20.)))
            .child(rule())
            .child(section("还可能访问"))
            .child(caption(tools).line_height(px(20.)))
            .child(
                caption(
                    if desk.agent_project().is_some() {
                        "项目目录仅决定启动位置。工作台不传递私有会话票据。停止请求不会回滚文件更改。"
                    } else {
                        "目录与 CLI 需另核授权。独立 MCP 与自定义程序可能依照自身配置访问其他内容。"
                    },
                )
                .line_height(px(20.)),
            )
            .child(rule())
            .child(section("记录去向"))
            .child(caption(draft).line_height(px(20.)))
            .child(
                caption("会话留在本机，可能只含差异摘要。计时会把起止与收件写给工作读者。成果摘要由发起人单独核对、提交。")
                    .line_height(px(20.)),
            )
            .child(rule())
            .child(section("其他入口"))
            .child(caption("后台仅接收文字，结果写入共享工作，工作读者可见。独立 MCP 按其授权可起草最多 24 行计划，包括新工作和依赖。").line_height(px(20.)))
    }
}

#[cfg(all(feature = "team", target_os = "linux"))]
mod timing {
    use super::*;
    use mcbtodo_client::desk::VaultSkill;

    #[derive(PartialEq, Eq)]
    pub(in crate::desk::ui::chat) struct Confirmation {
        at: DraftContext,
        chat: Id,
        version: u64,
        skills: Vec<VaultSkill>,
        prompt: String,
    }

    impl Confirmation {
        fn current(&self, app: &Workbench, cx: &App) -> bool {
            self.at == DraftContext::new(&app.shown)
                && self.chat == app.shown.conversation_id()
                && self.version == app.input_version
                && self.skills == app.agents.chat
                && self.prompt == app.input.read(cx).value().as_str()
                && !app.attachment_is_stale()
        }
    }

    impl Workbench {
        pub(in crate::desk::ui::chat) fn time_choice(
            &self,
            item: Id,
            cx: &mut Context<Self>,
        ) -> Div {
            let active = self
                .chat_panels
                .confirm_time
                .as_ref()
                .is_some_and(|c| c.current(self, cx));
            let mut buttons = row().gap_2().flex_none().flex_wrap();
            if active {
                buttons = buttons.child(control("cancel-timing").child("取消").on_click(
                    cx.listener(|app, _, _, cx| {
                        app.chat_panels.confirm_time = None;
                        cx.notify();
                    }),
                ));
            }
            buttons
                .child(
                    control(if active {
                        "start-timed-turn"
                    } else {
                        "time-and-send"
                    })
                    .bg(rgb(colors().select))
                    .text_color(rgb(colors().accent))
                    .child(if active {
                        "确认开始并发送"
                    } else {
                        "发送并计时"
                    })
                    .on_click(cx.listener(
                        move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                            if ev.click_count() > 1
                                || app.sending
                                || app.shown.focus != Some(item)
                                || app.chat_input_composing(cx)
                            {
                                return;
                            }
                            if active {
                                if app
                                    .chat_panels
                                    .confirm_time
                                    .take()
                                    .is_some_and(|c| c.current(app, cx))
                                {
                                    let text = app.input.read(cx).value().to_string();
                                    app.submit_chat_as(
                                        text,
                                        Some((item, app.shown.agent_name().into())),
                                        w,
                                        cx,
                                    );
                                } else {
                                    app.error = Some(
                                        "工作、提问、技能或模型已变化，请重新核对后再计时。".into(),
                                    );
                                }
                            } else {
                                app.chat_panels.confirm_time = Some(Box::new(Confirmation {
                                    at: DraftContext::new(&app.shown),
                                    chat: app.shown.conversation_id(),
                                    version: app.input_version,
                                    skills: app.agents.chat.clone(),
                                    prompt: app.input.read(cx).value().to_string(),
                                }));
                            }
                            cx.notify();
                        },
                    )),
                )
                .child(
                    caption(if active {
                        "核验通过后写共享开始。能读此工作的人可看计时与收件。成果由你核对后另行共享。"
                    } else {
                        "工作读者可见计时与收件，成果另行共享。普通发送不计时。"
                    })
                    .line_height(px(18.))
                    .flex_1()
                    .min_w(px(130.)),
                )
        }
    }
}
#[cfg(all(feature = "team", target_os = "linux"))]
pub(super) use timing::Confirmation;
