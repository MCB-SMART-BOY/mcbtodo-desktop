//! Explain the actual scope of one question. The public SDK exposes the
//! applicable policy, not a final packet or a guarantee of provider history.
use super::*;
use crate::desk::session::Interruption;

impl TurnReceipt {
    pub(in crate::desk) const CHECK_FIRST: &'static str =
        "请先核对上一轮记录，必要时复制内容，再点“已核对”。";

    // Do not clear a later receipt or an unrelated failure that appeared
    // while the user was reading this turn. No queue or draft is involved.
    fn acknowledge(slot: &mut Option<Self>, key: Id, error: &mut Option<String>) -> bool {
        let Some(last) = slot.as_ref().filter(|r| r.id == key) else {
            return false;
        };
        if last.needs_check() && error.as_deref() == Some(Self::CHECK_FIRST) {
            *error = None;
        }
        *slot = None;
        true
    }

    pub(super) fn matches_plain_interruption(&self, desk: &Desk) -> bool {
        #[cfg(feature = "team")]
        if self.state.timing.is_some() {
            return false;
        }
        !self.plan_unknown
            && !self.only_here
            && !self.delivered
            && self.state.progress == QuestionProgress::Unknown
            && !self.state.cancel.load(std::sync::atomic::Ordering::Acquire)
            && self.state.interruption.is_some_and(|reason| {
                reason.check_connection()
                    || matches!(
                        reason,
                        Interruption::Limit
                            | Interruption::Stopped
                            | Interruption::Quota
                            | Interruption::RateLimit
                            | Interruption::Refusal
                            | Interruption::ContextWindow
                    )
            })
            && self
                .state
                .plain_question
                .as_ref()
                .zip(self.prompt.as_deref())
                .is_some_and(|(original, prompt)| original.matches(desk, prompt))
    }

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
        let uncertain = self.state.progress == QuestionProgress::Unknown
            || self.state.interruption == Some(Interruption::WriteUnconfirmed);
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
        if self.state.interruption == Some(Interruption::WriteUnconfirmed) {
            return Interruption::WriteUnconfirmed.hint();
        }
        match (
            self.state.progress,
            self.state.cancel.load(Ordering::Acquire),
        ) {
            (QuestionProgress::Received, true) => "已请求停止，仍收到程序返回",
            (QuestionProgress::Received, false) if self.delivered => "上一轮已回复",
            (QuestionProgress::Received, false) => "已收到程序返回",
            (QuestionProgress::NotSent, true) => "已取消，提问未发出",
            (QuestionProgress::NotSent, false) => "未发送提问",
            (QuestionProgress::Unknown, true) => match self.state.interruption {
                Some(
                    reason
                    @ (Interruption::InterruptConfirmed | Interruption::InterruptUnconfirmed),
                ) => reason.hint(),
                _ => "已请求停止。请先核对程序记录，已执行的操作不会自动撤回。",
            },
            (QuestionProgress::Unknown, _) if self.plan_unknown => "提问可能已发出，未自动重发。",
            (QuestionProgress::Unknown, _) => self
                .state
                .interruption
                .unwrap_or(Interruption::Unknown)
                .hint(),
        }
    }
}

impl Workbench {
    pub(super) fn turn_receipt(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.inline_receipt(cx) {
            return None;
        }
        self.turn_receipt_card(cx)
    }

    pub(super) fn turn_receipt_card(&self, cx: &mut Context<Self>) -> Option<Div> {
        let receipt = self
            .last_turn
            .as_ref()
            .filter(|r| r.visible_with_feedback(self.error.is_some() || self.offline.is_some()))?;
        let key = receipt.id;
        // The answer itself is the success acknowledgement. Keep the usage
        // shortcut when available and never remove unsettled actions.
        // A failed turn can still carry a provider duration and retry count.
        // The badge checks the exact receipt and access before showing either.
        let usage = if !receipt.needs_check() || self.inline_receipt(cx) {
            self.usage_badge(key, cx)
        } else {
            None
        };
        if !receipt.visible_with_feedback(true) && usage.is_none() {
            return None;
        }
        let mut status = vec![receipt.reply_status()];
        if receipt.state.progress == QuestionProgress::NotSent
            && let Some(reason) = receipt.state.interruption
        {
            status.push(reason.hint());
        }
        if receipt.plan_unknown {
            status.push("计划变更未确认，请先查计划，勿重复提问");
        }
        if receipt.only_here {
            status.push("未确认对话已保存，请先复制可见内容");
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
                    .whitespace_normal()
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
        card = card.children(usage);
        if receipt.prompt.is_some() && !receipt.state.can_recover(receipt.plan_unknown) {
            card = card.child(
                control("copy-original-question")
                    .child("复制提问")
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
        if cfg!(target_os = "linux")
            && !self.sending
            && !self.read_denied
            && !receipt.plan_unknown
            && (receipt.state.progress == QuestionProgress::Unknown
                || (receipt.state.progress == QuestionProgress::NotSent
                    && receipt.state.interruption.is_some()))
            && !receipt
                .state
                .cancel
                .load(std::sync::atomic::Ordering::Acquire)
            && receipt
                .state
                .interruption
                .unwrap_or(Interruption::Unknown)
                .check_connection()
        {
            card = card.child(
                control("check-turn-connection")
                    .child("连接设置")
                    .text_color(rgb(colors().accent))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if !app.sending
                            && !app.read_denied
                            && app.last_turn.as_ref().is_some_and(|last| last.id == key)
                        {
                            app.open_agent_settings(w, cx);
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
                        if TurnReceipt::acknowledge(&mut app.last_turn, key, &mut app.error) {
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
        let live = self.live.as_ref();
        let aside = live.is_none() && line.split_whitespace().next() == Some("/btw");
        let mut card = column()
            .gap_1()
            .flex_none()
            .child(section(if live.is_some() {
                "正在处理的提问"
            } else if aside {
                "另问一句"
            } else if slash && !ask {
                "工作台命令"
            } else if local {
                "本机记录"
            } else {
                "本轮发送范围"
            }));
        if aside {
            return card.child(
                caption(
                    if desk.active_service_id().is_some() && desk.agent_project().is_none() {
                        "仅发送旁问文字，不附工作或历史，不启用工具，不写入本机会话。"
                    } else {
                        "旁问需先选择已保存的受限模型服务。"
                    },
                )
                .line_height(px(20.)),
            );
        }
        if live.is_none() && (local || slash && !ask) {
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
        let attached = live.map_or_else(
            || {
                if ask {
                    Desk::shares_focus(&line)
                } else {
                    self.chat_share.is_some()
                }
            },
            |live| live.attached,
        );
        let materials = live.map_or_else(|| !self.materials.is_empty(), |live| live.has_materials);
        let access = desk.agent_access();
        let model = desk.active_model();
        let project = desk.agent_project();
        let chat = desk.conversation_id();
        let expanded = self.chat_panels.transcript.access_for == Some(chat);
        let receiver = model.map_or_else(
            || agent_label(agent).to_string(),
            |(name, _)| format!("{} · {}", agent_label(agent), picker::display_name(name)),
        );
        let connection = match model {
            _ if project.is_some() => "本机项目",
            Some((_, true)) => "已有配置",
            _ if desk.active_endpoint().is_some() => "本机服务",
            _ => "程序配置",
        };
        let mut parts = vec![connection, "提问文字"];
        if attached {
            parts.push("所选工作");
        }
        if materials {
            parts.push("所附材料");
        }
        card = card
            .child(
                caption(receiver)
                    .line_height(px(19.))
                    .text_color(rgb(colors().text)),
            )
            .child(caption(parts.join(" · ")).line_height(px(19.)));
        #[cfg(all(feature = "team", target_os = "linux"))]
        {
            let names = live.map_or_else(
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
                    caption(format!("附技能全文 · {}", names.join("、"))).line_height(px(19.)),
                );
            }
        }
        #[cfg(target_os = "linux")]
        let detected = self.agents.protocol(agent).is_some();
        #[cfg(not(target_os = "linux"))]
        let detected = false;
        let blocked = access.blocked(attached || materials);
        let draft = blocked.is_none() && attached && desk.accepts_focus_edits() && access.draft;
        let amber = |text: &'static str| {
            caption(text)
                .text_color(rgb(colors().amber))
                .line_height(px(19.))
        };
        if let Some(reason) = blocked {
            card = card.child(amber(reason));
        } else if project.is_some() && !access.tools {
            card = card.child(amber("本机项目需要工具权限，请先核对权限设置。"));
        } else if project.is_some() {
            card = card.child(amber("使用你的系统账号，可改文件和联网。停止不会回滚。"));
        } else if !detected {
            card = card.child(amber(if cfg!(target_os = "linux") {
                "程序状态待核对，请检查连接设置。"
            } else {
                "此平台不支持外部提问。"
            }));
        } else if desk.active_endpoint().is_none() {
            card = card.child(amber("上游由程序配置决定，可能联网、计费。"));
        }
        if draft {
            card = card.child(caption("可为所附工作起草最多 3 项共享修改。").line_height(px(19.)));
        }
        card = card.child(
            control("turn-permissions")
                .aria_expanded(expanded)
                .child(icon(
                    if expanded { Icon::Down } else { Icon::Right },
                    colors().muted,
                ))
                .child("权限与记录")
                .on_click(cx.listener(move |app, _, _, cx| {
                    if !app.read_denied && app.shown.conversation_id() == chat {
                        app.chat_panels.transcript.access_for = (!expanded).then_some(chat);
                        cx.notify();
                    }
                })),
        );
        if !expanded {
            return card;
        }

        let note = |s: &'static str| caption(s).line_height(px(19.));
        if attached {
            card = card.child(
                caption(format!(
                    "附工作标题、时段、截止日、就绪状态和工作日 {} · {}。",
                    desk.view.date, desk.zone
                ))
                .line_height(px(19.)),
            );
        }
        if let Some(project) = project {
            card = card
                .child(caption(format!("项目 · {}", project.path().display())))
                .child(caption(format!("程序 · {}", project.program().display())))
                .child(note("目录只决定启动位置。程序可使用账号可见的文件、配置和工具，请逐项核对审批。工作台不传递私有会话票据。"));
        } else if blocked.is_none() {
            if composer::vault_eligible(desk) {
                card = card.child(note("若已信任 Vault，未附工作时也可读取普通文件，内容可能发往模型。在「权限」核对目录与授权。"));
            }
            if access.tools {
                card = card.child(note(if !composer::cli_eligible(desk) {
                    "程序可请求工具审批，需逐次核对。"
                } else if attached {
                    "工具请求需逐次核对。若已授权 CLI，本轮仅可查询。"
                } else {
                    "工具请求需逐次核对。CLI 另行授权，写入须逐次批准。"
                }));
            }
        }
        if draft {
            card = card.child(note("草稿进入当前范围的计划，有计划查看权限的成员可读。"));
        }
        card.child(note(
            "会话记录保存在本机。程序的上下文、历史与上游转发由其配置决定。",
        ))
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

#[cfg(test)]
mod interrupted_turn {
    use super::*;

    fn unknown() -> TurnReceipt {
        TurnReceipt {
            id: Id::new_v4(),
            state: TurnState {
                progress: QuestionProgress::Unknown,
                ..Default::default()
            },
            delivered: false,
            only_here: false,
            plan_unknown: false,
            prompt: Some("普通问题".into()),
            copy_text: None,
        }
    }

    #[test]
    fn acknowledgement_clears_only_the_matching_turn_and_its_own_warning() {
        let original = unknown();
        let key = original.id;
        let mut receipt = Some(original);
        let mut notice = Some(TurnReceipt::CHECK_FIRST.to_owned());
        assert!(!TurnReceipt::acknowledge(
            &mut receipt,
            Id::new_v4(),
            &mut notice
        ));
        assert!(notice.is_some() && receipt.is_some());
        assert!(TurnReceipt::acknowledge(&mut receipt, key, &mut notice));
        assert!(notice.is_none() && receipt.is_none());
        let new = unknown();
        let mut other = Some("另一次请求待核对".into());
        let id = new.id;
        assert!(TurnReceipt::acknowledge(&mut Some(new), id, &mut other));
        assert_eq!(other.as_deref(), Some("另一次请求待核对"));
    }

    #[test]
    fn a_failed_greeting_keeps_its_diagnosis_and_never_authorizes_replay() {
        let mut r = unknown();
        r.prompt = Some("/ask 你好".into());
        for reason in [
            Interruption::ProviderUnknown,
            Interruption::Authentication,
            Interruption::RateLimit,
            Interruption::Quota,
            Interruption::Service,
            Interruption::Refusal,
            Interruption::ContextWindow,
        ] {
            r.state.interruption = Some(reason);
            assert!(r.needs_check() && !r.state.can_recover(false));
            assert_eq!(r.reply_status(), reason.hint());
            for unrelated in ["工具", "计划", "已发送", "未发送"] {
                assert!(!r.reply_status().contains(unrelated));
            }
        }
    }

    #[test]
    fn stop_or_plan_warnings_do_not_mask_an_unconfirmed_write() {
        let mut r = unknown();
        r.state.interruption = Some(Interruption::WriteUnconfirmed);
        r.state
            .cancel
            .store(true, std::sync::atomic::Ordering::Release);
        for plan in [false, true] {
            r.plan_unknown = plan;
            assert!(r.needs_check());
            assert!(r.reply_status().contains("工作区写入回执"));
            assert!(!r.state.can_recover(plan));
        }
    }

    #[test]
    fn stopped_turn_needs_matching_confirmation_and_never_allows_replay() {
        let mut receipt = unknown();
        receipt
            .state
            .cancel
            .store(true, std::sync::atomic::Ordering::Release);
        assert!(!receipt.reply_status().contains("已确认停止"));
        for reason in [
            Interruption::InterruptConfirmed,
            Interruption::InterruptUnconfirmed,
        ] {
            receipt.state.interruption = Some(reason);
            assert_eq!(receipt.reply_status(), reason.hint());
            assert!(receipt.needs_check() && !receipt.state.can_recover(false));
        }
        receipt.state.progress = QuestionProgress::Received;
        assert!(receipt.reply_status().contains("仍收到"));
    }

    #[test]
    fn diagnostics_never_enable_retry_or_override_stop_and_plan_warnings() {
        let mut r = unknown();
        for reason in [
            Interruption::Denied,
            Interruption::ToolAccess,
            Interruption::ToolOutcome,
            Interruption::ProgramExit,
            Interruption::Incomplete,
        ] {
            r.state.interruption = Some(reason);
            assert_eq!(r.reply_status(), reason.hint());
            assert!(r.needs_check() && !r.state.can_recover(false));
        }
        r.plan_unknown = true;
        assert!(r.reply_status().contains("未自动重发"));
        r.state
            .cancel
            .store(true, std::sync::atomic::Ordering::Release);
        assert!(r.reply_status().contains("已请求停止"));
        r.state.progress = QuestionProgress::Received;
        assert!(r.reply_status().contains("仍收到"));
        r.state.progress = QuestionProgress::NotSent;
        assert_eq!(r.reply_status(), "已取消，提问未发出");
        r.state
            .cancel
            .store(false, std::sync::atomic::Ordering::Release);
        assert_eq!(r.reply_status(), "未发送提问");
    }

    #[test]
    fn plain_unknown_asks_for_a_connection_check_without_promising_delivery() {
        let r = unknown();
        assert!(r.needs_check() && !r.state.can_recover(false));
        let hint = r.reply_status();
        assert!(
            hint.contains("连接") && hint.contains("可能已发出") && hint.contains("未自动重发"),
            "{hint}"
        );
        assert!(!hint.contains("工具") && !hint.contains("计划"));
    }
}
