//! Own the window's in-flight read, submit, cancellation and reconnect lifecycle.
use super::*;
use gpui_kit::Focusable as _;
mod activity;
mod aside;
mod interruption;
pub(super) use interruption::{Interruption, PlainQuestion, STREAM_INTERRUPTED};
pub(in crate::desk) mod protocol;
mod queue;
mod routes;
mod settle;
use settle::Outcome;
pub(in crate::desk) mod signals;
pub(in crate::desk) mod usage;
pub(super) use queue::QueueSeal;
pub(super) use routes::Turns;
pub(in crate::desk) use routes::watch;

// Known launch failures have an actionable explanation on the matching
// turn. A generic workspace banner would obscure it, including in parked tabs.
fn turn_error(error: &anyhow::Error, turn: Option<&TurnState>) -> Option<String> {
    if turn.is_some_and(|t| t.progress == QuestionProgress::NotSent && t.interruption.is_some()) {
        return None;
    }
    crate::workspace_client::with_receipt(error, turn.map(|t| t.progress))
}

fn draft_matches(
    current: u64,
    submitted: Option<u64>,
    text: &str,
    sent: &str,
    composing: bool,
) -> bool {
    !composing && Some(current) == submitted && text == sent
}

impl Submission {
    // The transcript includes excerpts, but a retry is a new send. Keep only the
    // editor text so material selection and recipient checks have to run again.
    fn recovery_prompt(&self, transcript: &str) -> String {
        self.original.as_deref().unwrap_or(transcript).to_owned()
    }
}

#[test]
fn failed_question_restores_the_editor_text_without_expanding_private_materials() {
    let original = "先看这份资料。\n\n【工作 · 这是我手写的正文】";
    let input = ComposerInput::Question {
        #[cfg(target_os = "linux")]
        files: vec![],
        entered: format!("{original}\n\n【收件 · 邀请】\n私人摘录"),
        focus: true,
        #[cfg(all(feature = "team", target_os = "linux"))]
        skills: vec![],
    };
    let transcript = input.prompt_label().unwrap();
    assert!(transcript.contains("私人摘录"));
    let mut sent = Submission {
        source: Source::Chat(input),
        transcript: true,
        original: Some(original.to_owned()),
    };
    assert_eq!(sent.recovery_prompt(&transcript), original);

    sent.original = None;
    let plain = "/ask --focus 普通提问";
    assert_eq!(sent.recovery_prompt(plain), plain);
}

#[test]
fn matching_text_never_retires_a_newer_draft_or_an_ime_composition() {
    assert!(draft_matches(1, Some(1), "重复", "重复", false));
    assert!(!draft_matches(2, Some(1), "重复", "重复", false));
    assert!(!draft_matches(1, Some(1), "重复", "重复", true));
    assert!(!draft_matches(1, Some(1), "改写", "重复", false));
    assert!(!draft_matches(1, None, "待发", "待发", false));
}

// A model ID may be served by multiple independent endpoints. Keep the
// attachment decision bound to the recipient the user actually reviewed.
#[cfg(all(feature = "team", target_os = "linux"))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct SkillRecipient<'a> {
    user: Id,
    session: Option<Id>,
    scope: Id,
    conversation: Id,
    program: &'a str,
    project: Option<&'a mcbtodo_client::desk::AgentProject>,
    model: Option<(&'a str, bool)>,
    service: Option<Id>,
    endpoint: Option<&'a str>,
}

#[cfg(all(feature = "team", target_os = "linux"))]
impl<'a> SkillRecipient<'a> {
    fn capture(desk: &'a Desk) -> Self {
        Self {
            user: desk.user_id(),
            session: desk.session_id(),
            scope: desk.scope,
            conversation: desk.conversation_id(),
            program: desk.agent_name(),
            project: desk.agent_project(),
            model: desk.active_model(),
            service: desk.active_service_id(),
            endpoint: desk.active_endpoint(),
        }
    }

    // Selecting the same profile again can re-read changed local settings.
    fn keeps_selection(self, next: Self, reselected: bool) -> bool {
        !reselected && self == next
    }
}

impl Workbench {
    // Keep user input for a possible reauthentication, but require all read
    // projections and previews to be rebuilt after a successful new read.
    fn invalidate_reader(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.turns = Turns::default();
        self.clear_session_workspace();
        self.read_denied = true;
        self.nav.ranges = Default::default();
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        if let Some(mail) = self.private_mail.take()
            && mail.busy.is_some()
        {
            self.shown.cancel_agent();
        }
        self.materials = Default::default();
        self.workspace_open = false;
        self.room.invalidate_access();
        self.panels.journal_work = None;
        self.panels.drawer = false;
        self.panels.drawer_focus = None;
        self.last_turn = None;
        self.chat_share = None;
        self.activity_focus = None;
        self.close_ai_search(cx);
        self.lookup = None;
        self.lookup_jump = None;
        self.palette = None;
        self.nav.finding = false;
        self.nav.query.clear();
        self.nav.clear_marks();
        self.search
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.trail = Default::default();
        self.completing = None;
        self.model_picker = None;
        self.scope_picker = false;
        self.review_picker = false;
        self.notice = None;
        self.error = None;
        self.recent_edit = None;
        self.checking = None;
        #[cfg(feature = "team")]
        {
            self.members = Default::default();
            self.background = Default::default();
            self.team_panel = Default::default();
            self.nav.week_executor = None;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        {
            self.account = None;
            self.agents.reset_selection();
        }
    }

    pub(super) fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.offline.is_some() && !self.sending {
            self.reconnect = true;
            self.request(None, window, cx);
        }
    }

    pub(super) fn stop_reply(&mut self, cx: &mut Context<Self>) {
        if let Some(live) = &mut self.live {
            // The background worker may still be checking the selected identity.
            // Retry cancellation in the poller until the turn actually starts.
            live.stop(&self.shown);
            cx.notify();
        }
    }

    // Only collect counts. In particular a signed-out user's names, messages
    // and draft bodies must not be exposed to the current account.
    pub(super) fn unsaved_labels(&self, cx: &App) -> Vec<String> {
        // Count by identity and destination first. Labels are generated only from
        // the current visible scope tree, never from another account's snapshot.
        let current = Some(self.shown.scope);
        let mut counts = std::collections::BTreeMap::new();
        let mut add = |scope: Option<Id>, label: &'static str, count: usize| {
            if count > 0 {
                *counts.entry((scope, label)).or_insert(0usize) += count;
            }
        };
        for scope in self.room.draft_scopes(cx) {
            add(Some(scope), "手账与资料", 1);
        }
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        if let Some(mail) = &self.private_mail {
            add(current, "私人摘录", usize::from(mail.dirty(cx)));
        }
        add(current, "工作与计划表单", usize::from(self.form.is_some()));
        for (&scope, draft) in &self.unsent {
            add(
                Some(scope),
                "工作与计划表单",
                usize::from(draft.form.is_some()),
            );
        }
        #[cfg(feature = "inbox")]
        add(current, "收件材料与回复", usize::from(self.mail.dirty(cx)));
        #[cfg(feature = "inbox")]
        for (&scope, field) in &self.inbox_drafts {
            let state = field.read(cx);
            add(
                Some(scope),
                "收件",
                usize::from(!state.value().is_empty() || state.is_composing()),
            );
        }
        add(None, "后台会话仍在回复", self.turns.active_count());
        add(None, "旁问仍在回复", self.turns.aside_count());
        add(None, "会话待发", self.pending_composer_count());
        add(None, "补充指令待核对", self.pending_supplement_count());
        add(None, "后台会话待核对", self.turns.unresolved());
        for (&(scope, chat), (text, _)) in &self.drafts.0 {
            add(
                Some(scope),
                "会话输入",
                usize::from(!self.saved_input(scope, chat, text)),
            );
        }
        let state = self.input.read(cx);
        add(
            current,
            "会话输入",
            usize::from(
                state.is_composing()
                    || (!state.value().is_empty()
                        && !self.saved_input(
                            self.shown.scope,
                            self.shown.conversation_id(),
                            &state.value(),
                        )),
            ),
        );
        add(current, "会话改名", usize::from(self.chat_rename.is_some()));
        add(
            None,
            "设置 / 未保存的输入",
            self.settings
                .as_ref()
                .map_or(0, |s| s.dirty_connections(cx)),
        );
        if let Some(receipt) = &self.last_turn {
            add(
                current,
                "会话回复，请先复制",
                usize::from(receipt.only_here),
            );
            add(current, "计划回执待核对", usize::from(receipt.plan_unknown));
            add(
                current,
                "回复结果待核对",
                usize::from(receipt.state.progress == QuestionProgress::Unknown),
            );
        }
        #[cfg(feature = "team")]
        {
            add(
                None,
                "任务中心 / 复核与后台",
                usize::from(self.background.has_review_draft(cx)),
            );
            if self.team_panel.has_record_draft(cx) {
                add(self.team_panel.draft_scope(), "工作详情 / 分配与执行", 1);
            }
        }
        #[allow(unused_mut)]
        let mut labels = counts
            .into_iter()
            .map(|((scope, label), count)| {
                let path = match scope {
                    None => "本窗口".to_owned(),
                    Some(id)
                        if !self.read_denied && self.shown.scopes.iter().any(|s| s.id == id) =>
                    {
                        ui::scope_caption(&self.shown, id)
                    }
                    _ => "范围暂不可见".to_owned(),
                };
                format!("{path}  ·  {label}  {count} 份")
            })
            .collect::<Vec<_>>();
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.identities.has_hidden_drafts() {
            labels.push("其他身份也有草稿".to_owned());
        }
        labels
    }

    pub(super) fn can_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.flush_checkpoint(cx);
        // The last view stays alive when the Android task goes to the background.
        #[cfg(target_os = "android")]
        if !self.view.multiple {
            (cx.global::<crate::AndroidHost>().background)();
            return false;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.identities.busy() {
            return false;
        }
        if self.close_focus.is_some() {
            return false;
        }
        if self.routing_chat() {
            self.error = Some("正在切换会话，请稍后关闭窗口。".into());
            cx.notify();
            return false;
        }
        if self.stop_ai_search(cx) {
            self.error = Some("正在取消 AI 搜索，请稍后关闭窗口。".into());
            return false;
        }
        if self.sending && self.live.is_none() {
            self.error = Some("操作尚未结束，请稍后关闭窗口。".into());
            cx.notify();
            return false;
        }
        if !self.unsaved_labels(cx).is_empty() {
            self.completing = None;
            self.close_focus = Some(window.focused(cx).unwrap_or_else(|| self.focus.clone()));
            window.focus(&self.focus, cx);
            cx.notify();
            return false;
        }
        if let Some(live) = &mut self.live {
            live.quit_when_done = true;
            self.stop_reply(cx);
            return false;
        }
        #[cfg(target_os = "android")]
        {
            cx.emit(views::ViewEvent::Close);
            false
        }
        #[cfg(not(target_os = "android"))]
        true
    }

    // Only a routed /ask owns a live stream. Dropping the reply stops
    // sampling immediately, even if another invocation starts on the next frame.
    fn follow_reply(
        &mut self,
        input: &ComposerInput,
        prompt: String,
        has_materials: bool,
        turn: &TurnState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reset_history_motion();
        self.follow_latest = true;
        self.last_turn = None;
        self.begin_question_receipt();
        self.unread_reply = false;
        let id = Id::new_v4();
        self.turns.finished = None;
        let chat = self.shown.conversation_id();
        self.live = Some(LiveReply {
            dialogue: Default::default(),
            id,
            cancel: turn.cancel.clone(),
            attached: input.shares_focus(),
            has_materials,
            #[cfg(all(feature = "team", target_os = "linux"))]
            skills: match input {
                ComposerInput::Question { skills, .. } => {
                    skills.iter().map(|s| s.name.clone()).collect()
                }
                ComposerInput::Text(_) => Vec::new(),
            },
            prompt,
            message: None,
            approval: None,
            stopping: false,
            quit_when_done: false,
            _poll: cx.spawn_in(window, async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    if this
                        .update_in(cx, |app, window, cx| {
                            app.sample_reply(chat, id, window, cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }),
        });
    }

    fn finish_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if (self.form.take().is_some() || self.room.editing()) && self.page != Page::Chat {
            window.focus(&self.focus, cx);
        }
        self.room.finish_edit();
    }

    pub(super) fn request(
        &mut self,
        submission: Option<Submission>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let live_read = submission.is_none() && self.live.is_some();
        let ticket = if live_read {
            if self.read_denied {
                return;
            }
            self.session.begin_live_read(&self.shown)
        } else {
            self.session.begin(&self.shown)
        };
        let Some(ticket) = ticket else {
            // Never let an idle poll swallow Enter. A changed observation
            // invalidates this queued intent before it can be interpreted.
            if submission.is_some() && self.queued.is_none() {
                self.queued = submission;
            }
            return;
        };
        let focus = self.shown.focus;
        let mut desk = Arc::clone(&self.shown);
        let mut turn = TurnState::default();
        if let Some(input) = submission.as_ref().and_then(|s| s.source.chat())
            && let Some(prompt) = input.prompt_label()
        {
            // The submitted question now belongs to the live turn. A fresh
            // editor remains available but never queues another operation.
            #[cfg(target_os = "linux")]
            if let ComposerInput::Question { files, .. } = input {
                turn.hold_files(&desk, files);
            }
            if draft_matches(
                self.input_version,
                self.submitted_version,
                &self.input.read(cx).value(),
                submission
                    .as_ref()
                    .and_then(|s| s.original.as_deref())
                    .unwrap_or_else(|| input.entered()),
                self.input.read(cx).is_composing(),
            ) {
                self.input.update(cx, |s, cx| s.set_value("", window, cx));
                self.flush_checkpoint(cx);
                self.draft = None;
            }
            self.materials = Default::default();
            self.chat_share = None;
            self.input
                .update(cx, |s, cx| s.set_submit_on_enter(false, cx));
            // Keep keyboard input on the same field if this question came
            // from the editor. While busy, Enter can only insert a newline.
            if !self.input.focus_handle(cx).is_focused(window) {
                window.focus(&self.focus, cx);
            }
            // Never derive a temporary tab label from expanded attachments.
            let original = submission
                .as_ref()
                .and_then(|s| s.original.as_deref())
                .unwrap_or(&prompt);
            let title =
                mcbtodo_client::desk::Conversation::suggested_title(original).unwrap_or_default();
            if !title.trim().is_empty() {
                self.turns
                    .titles
                    .insert(self.shown.conversation_id(), title);
            }
            // The submitted text has a separate original exactly when the
            // composer included materials. The new editor is a different draft.
            let has_materials = submission.as_ref().is_some_and(|s| s.original.is_some());
            turn.plain_question = PlainQuestion::capture(&desk, input, has_materials);
            self.follow_reply(input, prompt, has_materials, &turn, window, cx);
        }
        let origin = self
            .running_turn()
            .map(|id| (self.shown.conversation_id(), id));
        let moved_segment = submission.as_ref().and_then(|s| match &s.source {
            Source::Segment(edit) => edit.to,
            _ => None,
        });
        let follow_move = !self.shown.drafting()
            && self.page == Page::Board
            && matches!(self.nav.mode, Mode::Week | Mode::Month)
            && submission.as_ref().is_some_and(|s| {
                moved_segment.is_some()
                    || matches!(
                        s.source,
                        Source::Form(DeskAction::Schedule { .. })
                            | Source::Button(DeskAction::Schedule { .. })
                    )
            });
        let reconnect = submission.is_none() && std::mem::take(&mut self.reconnect);
        cx.spawn_in(window, async move |this, cx| {
            let (mut desk, submission, result, feedback, move_error, turn, _import) = cx
                .background_spawn(async move {
                    let mut import = None;
                    let result = match &submission {
                        None if live_read => Desk::poll_question_board(&mut desk),
                        None if reconnect => {
                            Arc::make_mut(&mut desk).with_feedback(Desk::reconnect)
                        }
                        None => Desk::poll_snapshot(&mut desk),
                        Some(cmd) => {
                            cmd.apply_with(Arc::make_mut(&mut desk), &mut turn, &mut import)
                        }
                    };
                    // Capture a safe reason before foreground and parked tabs diverge.
                    if origin.is_some()
                        && let Err(error) = &result
                    {
                        turn.interruption = match turn.progress {
                            QuestionProgress::Unknown => Some(Interruption::classify(
                                error,
                                desk.agent_project().is_some(),
                            )),
                            QuestionProgress::NotSent => Interruption::before_send(error),
                            QuestionProgress::Received => None,
                        };
                    }
                    // Follow the date of the acknowledged block only. A failed
                    // read must never turn a successful save into a retry.
                    let mut move_error = None;
                    if follow_move
                        && matches!(result, Ok(true))
                        && desk.write_status() == WriteStatus::Ready
                        && !desk.confirm
                        && let Some(block) = desk
                            .view
                            .rows
                            .iter()
                            .find(|r| Some(r.item.id) == focus)
                            .and_then(|r| match moved_segment {
                                Some(b) => r.item.blocks().find(|&next| next == b),
                                None => r.item.block,
                            })
                    {
                        let date = block.start.with_timezone(&desk.zone).date_naive();
                        if date != desk.view.date
                            && Arc::make_mut(&mut desk)
                                .with_feedback(|d| d.set_day(Some(date)))
                                .is_err()
                        {
                            move_error =
                                Some(format!("已保存到 {date}，打开该日期失败。请刷新查看。"));
                        }
                    }
                    let feedback = Arc::get_mut(&mut desk).and_then(Desk::take_feedback);
                    (desk, submission, result, feedback, move_error, turn, import)
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if !live_read
                    && let Some((chat, turn_id)) = origin
                    && app.running_turn_in(chat) == Some(turn_id)
                {
                    app.settle_extra(turn_id, &desk);
                }
                if let Some((chat, turn_id)) = origin
                    && app.running_turn() != Some(turn_id)
                {
                    app.settle_parked(
                        routes::Completion {
                            chat,
                            turn: turn_id,
                            ticket,
                            desk,
                            submission,
                            result,
                            state: turn,
                        },
                        window,
                        cx,
                    );
                    return;
                }
                let accepted = if live_read {
                    app.session.finish_live_read(&ticket)
                } else {
                    app.session.finish(&ticket)
                };
                if !accepted {
                    return;
                }
                let question = !live_read && app.live.is_some();
                let valid = if question {
                    !app.read_denied
                        && app
                            .live
                            .as_ref()
                            .is_some_and(|live| Arc::ptr_eq(&live.cancel, &turn.cancel))
                        && ticket.join_question(&app.shown, Arc::make_mut(&mut desk))
                } else {
                    ticket.valid(&app.shown, &desk)
                };
                if !valid {
                    if live_read {
                        app.stop_reply(cx);
                    } else {
                        app.sending = false;
                        app.queued = None;
                        if app.live.take().is_some() {
                            app.input.update(cx, |s, cx| {
                                s.set_submit_on_enter(!app.chat_options.ctrl_enter, cx)
                            });
                        }
                    }
                    app.invalidate_reader(window, cx);
                    window.focus(&app.focus, cx);
                    app.offline = Some("工作区或身份已变化，请重新打开并核对操作结果。".into());
                    cx.notify();
                    return;
                }
                // The SDK can acknowledge a capture before the inventory refresh
                // succeeds, or on a later poll. Keep both paths bound to its token.
                #[cfg(feature = "inbox")]
                app.mail
                    .observe_import(&desk, _import, desk.last_acknowledged_write());
                let changed = matches!(result, Ok(true));
                let live = if live_read { None } else { app.live.take() };
                if live.is_some() {
                    app.input.update(cx, |s, cx| {
                        s.set_submit_on_enter(!app.chat_options.ctrl_enter, cx)
                    });
                }
                let close_requested = live.as_ref().is_some_and(|reply| reply.quit_when_done);
                // A lookup can succeed even when a subsequent board read fails.
                // Only a receipt matching this request may close its pending editor.
                let recovered = app.shown.scope == desk.scope
                    && app
                        .shown
                        .pending_write()
                        .is_some_and(|p| desk.last_acknowledged_write() == Some(p.id()));
                let follow_creation =
                    recovered && app.form.as_ref().is_some_and(|f| f.kind.adding());
                let creating = follow_creation
                    || (changed
                        && result.is_ok()
                        && submission
                            .as_ref()
                            .is_some_and(|s| matches!(s.source, Source::Form(DeskAction::Add(_)))));
                let created_slot = creating
                    .then(|| app.form.as_ref()?.created_slot(&app.shown, &desk))
                    .flatten();
                let hidden_work = if creating {
                    app.form
                        .as_ref()
                        .and_then(|f| f.created_work(&app.shown, &desk))
                } else if changed
                    && result.is_ok()
                    && submission.as_ref().is_some_and(|s| {
                        matches!(s.source, Source::Form(DeskAction::Schedule { .. }))
                    })
                {
                    app.nav
                        .ranges
                        .hidden_creation(&app.shown)
                        .filter(|id| Some(*id) == desk.focus)
                } else {
                    None
                };
                if recovered {
                    app.finish_editor(window, cx);
                }
                #[cfg(feature = "inbox")]
                let mut inbox = None;
                #[cfg(feature = "inbox")]
                if recovered
                    && app.pending_capture.is_some()
                    && app.pending_capture == app.shown.pending_write()
                {
                    app.pending_capture = None;
                    app.inbox_drafts.remove(&app.shown.scope);
                }
                let mut destination = None;
                let refresh = submission.is_none();
                let mut readjust = None;
                let was_offline = app.offline.is_some();
                let mut travel = None;
                let selecting_agent = submission
                    .as_ref()
                    .is_some_and(|sent| sent.source.selects_agent());
                if let Some(sent) = submission {
                    app.sending = false;
                    let failed = result.is_err();
                    let plan_unknown = result
                        .as_ref()
                        .is_err_and(crate::workspace_client::plan_unknown);
                    app.error = result
                        .err()
                        .and_then(|e| turn_error(&e, live.as_ref().map(|_| &turn)))
                        .or(move_error);
                    #[cfg(target_os = "linux")]
                    if failed && matches!(sent.source, Source::Project(_)) {
                        app.error =
                            Some("项目未切换。请重新核对账号、会话、目录、程序和工具权限。".into());
                    }
                    if failed
                        && live.is_some()
                        && desk.agent_project().is_some()
                        && turn.progress == QuestionProgress::NotSent
                        && let Some(message) = &mut app.error
                    {
                        message.push_str(" 请在原项目核对程序、原生设置、登录与权限。");
                    }
                    if selecting_agent {
                        app.finish_model_setup(window, cx);
                    }
                    if let Some(reply) = &live {
                        // An error from a later phase must never erase the
                        // known return, or be suppressed by a retry label.
                        app.unread_reply = !app.follow_latest;
                        let receipt =
                            TurnReceipt::complete(&sent, reply, &desk, turn, failed, plan_unknown);
                        app.turns.titles.remove(&desk.conversation_id());
                        app.turns.finished = Some(receipt.settled(&desk, !failed));
                        app.turns.watches.settle(desk.conversation_id(), &receipt);
                        app.turns.ledger.settle(&desk, &receipt);
                        app.last_turn = Some(receipt);
                    } else if changed
                        && let Some(input) = sent.source.chat()
                        // A local note can reach the transcript without reaching disk.
                        && (!input.is_local_note() || desk.conversation_warning().is_none())
                        && draft_matches(
                            app.input_version,
                            app.submitted_version,
                            &app.input.read(cx).value(),
                            sent.original.as_deref().unwrap_or_else(||input.entered()),
                            app.input.read(cx).is_composing(),
                        )
                    {
                        app.input.update(cx, |s, cx| s.set_value("", window, cx));
                        app.flush_checkpoint(cx);
                        app.draft = None;
                        app.materials = Default::default();
                    }
                    if sent.source.chat().is_some() || (changed && selecting_agent) {
                        app.chat_share = None;
                    }
                    if selecting_agent
                        && changed
                        && !Desk::shares_focus(&app.input.read(cx).value())
                        && let Some(draft) = &mut app.draft
                    {
                        // The selection is explicit. Retain the other facts observed
                        // when composing, so a stale work attachment still fails.
                        draft.agent = desk.agent_name().to_owned();
                        draft.project = desk.agent_project().cloned();
                        draft.endpoint = desk.active_endpoint().map(str::to_owned);
                        draft.service = desk.active_service_id();
                        draft.model = desk
                            .active_model()
                            .map(|(id, personal)| (id.into(), personal));
                    }
                    if live.is_some()
                        && app.page == Page::Chat
                        && app.focus.is_focused(window)
                        && app.chat_drawer(window).is_none()
                        && app.activity_focus.is_none()
                        && app.lookup.is_none()
                        && app.palette.is_none()
                        && app.settings.is_none()
                        && app.close_focus.is_none()
                        && !app.panels.drawer
                    {
                        app.input.update(cx, |s, cx| s.focus(window, cx));
                    }
                    if changed
                        && matches!(
                            sent.source,
                            Source::Form(_)
                                | Source::Segment(_)
                                | Source::Slots(..)
                                | Source::Resource(..)
                        )
                        && !matches!(desk.write_status(), WriteStatus::Pending(_))
                    {
                        app.finish_editor(window, cx);
                    }
                    if !changed {
                        app.trail.origin = None;
                    }
                    if sent.source.chat().is_none() && changed {
                        #[cfg(feature = "inbox")]
                        if let Source::Inbox(_, action) = &sent.source {
                            if matches!(
                                action,
                                InboxAction::File {
                                    schedule: Some(_),
                                    ..
                                }
                            ) && !matches!(desk.write_status(), WriteStatus::Pending(_))
                            {
                                app.finish_editor(window, cx);
                            }
                            app.retain_inbox_position(action);
                            inbox = Some(action.clone());
                        }
                        if matches!(sent.source, Source::Form(DeskAction::Add(_)))
                            && app.page == Page::Board
                        {
                            app.nav.compact_details = app.needs_detail_sheet(window);
                        }
                        if let Source::Readjust { plan, proof, row } = &sent.source {
                            readjust = Some((*plan, proof.clone(), *row));
                        }
                        if let Source::Travel(back, to) = sent.source {
                            travel = Some((back, app.location(), *to));
                        } else {
                            let before = app.location();
                            destination = app.after_submit(&sent, &desk, feedback.clone());
                            #[cfg(feature = "team")]
                            app.reconcile_center_review(&desk, window, cx);
                            app.recent_edit = app
                                .notice
                                .clone()
                                .filter(|_| {
                                    desk.view.cursor != app.shown.view.cursor
                                        && destination != Some(Page::Review)
                                        && sent.source.offers_undo()
                                })
                                .map(|text| RecentEdit::new(text, desk.view.cursor.seq));
                            // Keep the previous journal page intact until the
                            // selected date has been accepted by the resident.
                            if app.page == Page::Scopes && app.room.is_journal() {
                                if matches!(sent.source, Source::Button(DeskAction::Day(None))) {
                                    app.follow_today();
                                } else if matches!(
                                    sent.source,
                                    Source::Switch(Page::Board, DeskAction::Day(_))
                                ) {
                                    app.notice =
                                        app.nav.switch_view(Mode::Week, Arc::make_mut(&mut desk));
                                }
                            }
                            let followed = follow_move
                                && destination.is_none()
                                && desk.view.date != app.shown.view.date;
                            if followed {
                                app.nav.retain_selection = true;
                            }
                            if followed || destination.is_some_and(|p| p != app.page) {
                                app.trail.origin.get_or_insert(before);
                            }
                        }
                    } else if changed && live.is_none() {
                        app.follow_latest = true;
                    }
                } else {
                    let denied = crate::workspace_client::hide_after_read(
                        app.read_denied && !app.remote_unreachable,
                        &result,
                    );
                    // Remote data must stay covered while this device cannot
                    // revalidate access, even during a transient interruption.
                    let interrupted = desk.remote_address().is_some() && result.is_err() && !denied;
                    let hide = denied || interrupted;
                    #[cfg(feature = "team")]
                    if result.is_ok() {
                        app.background.observed(&desk);
                    }
                    let access_changed =
                        hide != app.read_denied || interrupted != app.remote_unreachable;
                    app.remote_unreachable = interrupted;
                    if hide && access_changed {
                        if live_read {
                            app.stop_reply(cx);
                        }
                        app.invalidate_reader(window, cx);
                        window.focus(&app.focus, cx);
                    }
                    app.read_denied = hide;
                    let offline = result.err().map(|e| crate::workspace_client::message(&e));
                    let reconciled = app.shown.write_status() != desk.write_status();
                    if !reconnect
                        && !access_changed
                        && !changed
                        && !reconciled
                        && app.shown.write_cleanup_failed() == desk.write_cleanup_failed()
                        && offline == app.offline
                        && app.queued.is_none()
                    {
                        app.notify_segments(window, cx);
                        return;
                    }
                    app.offline = offline;
                    if reconciled {
                        app.checking = None;
                        app.notice = desk.write_notice().map(str::to_owned);
                        app.recent_edit = app
                            .notice
                            .clone()
                            .filter(|_| recovered && desk.write_status() == WriteStatus::Ready)
                            .map(|text| RecentEdit::new(text, desk.view.cursor.seq));
                    }
                    if let Some(queued) = app.queued.take() {
                        let stale_input = queued.source.chat().is_some_and(|input| {
                            !draft_matches(
                                app.input_version,
                                app.submitted_version,
                                &app.input.read(cx).value(),
                                queued
                                    .original
                                    .as_deref()
                                    .unwrap_or_else(|| input.entered()),
                                app.input.read(cx).is_composing(),
                            ) || app
                                .draft
                                .as_ref()
                                .is_some_and(|draft| draft.stale(&desk, input))
                        });
                        if !changed && !reconciled && app.offline.is_none() && !stale_input {
                            app.request(Some(queued), window, cx);
                            return;
                        }
                        app.sending = false;
                        app.trail.origin = None;
                        app.error = Some(
                            if stale_input {
                                "输入或接收方已更改。原请求未提交，请核对后重新选择附件和技能。"
                            } else {
                                "工作区已变化或离线，请核对后重新发送。"
                            }
                            .into(),
                        );
                        if queued.source.selects_agent() {
                            app.finish_model_setup(window, cx);
                        }
                        #[cfg(all(feature = "team", target_os = "linux"))]
                        if let Source::Background(ui::BackgroundAction::Start(seen, _, text)) =
                            queued.source
                        {
                            app.restore_unlaunched(seen, text, &desk, window, cx);
                        }
                    }
                    if app.shown.focus != focus
                        && let Some(id) = app.shown.focus
                        && desk.view.rows.iter().any(|r| r.item.id == id)
                    {
                        Arc::make_mut(&mut desk).focus = Some(id);
                    }
                }
                if app.lookup.is_some()
                    && (Observation::capture(&app.shown) != Observation::capture(&desk)
                        || app.offline.is_some())
                {
                    app.close_lookup(window, cx);
                    app.error = Some("工作区已变化，请重新查找。".into());
                }
                if app.palette.is_some()
                    && (app.shown.view.cursor != desk.view.cursor
                        || app.shown.view.date != desk.view.date
                        || app.offline.is_some())
                {
                    app.dismiss_palette(window, cx);
                    app.error = Some("工作区已变化，请核对后重新选择操作。".into());
                }
                if app.nav.shift.is_some()
                    && (app.shown.view.cursor != desk.view.cursor
                        || app.shown.view.date != desk.view.date
                        || app.offline.is_some())
                {
                    app.nav.clear_marks();
                    app.error = Some("工作区或日期已变化，请重新选择改期事项。".into());
                }
                // The receipt may identify a created item before the next board
                // read can display it. Never replace that ID with a stale row.
                if !desk.write_needs_refresh() {
                    app.reconcile_navigation(
                        Arc::make_mut(&mut desk),
                        travel.is_some(),
                        refresh && !follow_creation,
                    );
                }
                if !app.sending
                    && app.page == Page::Board
                    && destination.is_none()
                    && desk.plan.as_ref().is_some_and(|p| {
                        p.status == PlanStatus::Draft
                            && app.shown.plan.as_ref().map(|old| old.id) != Some(p.id)
                    })
                {
                    app.notice = Some("收到共享计划，打开「审阅」核对差异。".into());
                }
                if refresh
                    && app.shown.confirm
                    && !desk.confirm
                    && app.error.is_none()
                    && destination.is_none()
                {
                    app.notice = feedback;
                }
                if !Observation::capture(&app.shown).same_scope(&desk) {
                    app.turns = Turns::default();
                } else if reconnect || was_offline != app.offline.is_some() {
                    app.turns.watches = Default::default();
                    app.turns.generation = app.turns.generation.wrapping_add(1);
                }
                if selecting_agent
                    || (app.shown.conversation_id() == desk.conversation_id()
                        && app.shown.agent_project() != desk.agent_project())
                {
                    app.turns.watches.retire(desk.conversation_id());
                }
                if selecting_agent {
                    app.turns
                        .selection
                        .insert(desk.conversation_id(), Id::new_v4());
                }
                if !Observation::capture(&app.shown).same_identity(&desk) {
                    app.clear_session_workspace();
                    app.nav.ranges = Default::default();
                    app.settings = None;
                    app.model_picker = None;
                }
                #[cfg(feature = "team")]
                if app.shown.scope != desk.scope
                    || app.shown.user_id() != desk.user_id()
                    || app.shown.view.cursor.root != desk.view.cursor.root
                    || app.shown.view.cursor.epoch != desk.view.cursor.epoch
                {
                    app.nav.week_executor = None;
                    app.team_panel = Default::default();
                }
                if app.shown.scope != desk.scope
                    || app.shown.conversation_id() != desk.conversation_id()
                {
                    app.turns.finished = None;
                    app.swap_drafts(&desk, window, cx);
                }
                if app.shown.agent_name() != desk.agent_name() {
                    let hint = crate::desk::ui::chat::draft_hint(desk.agent_name());
                    app.input
                        .update(cx, |s, cx| s.set_placeholder(hint, window, cx));
                }
                if app.nav.multi
                    && app.shown.scope == desk.scope
                    && destination == Some(Page::Board)
                    && let Some(&id) = app.nav.marked.last()
                {
                    Arc::make_mut(&mut desk).focus = Some(id);
                }
                if app.shown.scopes != desk.scopes {
                    app.preference_layers.reload();
                }
                #[cfg(feature = "team")]
                let update_directory = app.members.rows(&desk).is_none() || reconnect;
                #[cfg(all(feature = "team", target_os = "linux"))]
                if !SkillRecipient::capture(&app.shown)
                    .keeps_selection(SkillRecipient::capture(&desk), changed && selecting_agent)
                {
                    app.agents.reset_selection();
                }
                #[cfg(feature = "team")]
                if let Some(timing) = app.last_turn.as_mut().and_then(|r| r.state.timing.as_mut()) {
                    timing.observe(&desk);
                }
                app.shown = desk;
                app.finish_branch(window, cx);
                app.finish_archive_jump(window, cx);
                app.notify_segments(window, cx);
                #[cfg(feature = "team")]
                if update_directory {
                    app.sync_members(cx);
                }
                if was_offline && app.offline.is_none() {
                    app.load_connections_if_needed(window, cx);
                }
                let load = app.room.load;
                if let Some((back, old, to)) = travel {
                    app.arrive(back, old, to, window, cx);
                } else if let Some(page) = destination {
                    app.activate(page, window, cx);
                    if page == Page::Board && app.page == page {
                        app.finish_room_jump(window, cx);
                    }
                }
                if let Some((plan, proof, row)) = readjust {
                    app.resume_adjustment(plan, &proof, row, window, cx);
                }
                if !app.read_denied
                    && (changed || reconnect || (was_offline && app.offline.is_none()))
                    && load == app.room.load
                    && app.needs_inventory()
                {
                    app.refresh_room(window, cx);
                }
                #[cfg(feature = "inbox")]
                {
                    // A failed or redirected scope switch must not replay the
                    // moved note when the user navigates there independently.
                    app.room.moved_inbox = None;
                    if let Some(action) = inbox {
                        app.finish_inbox(action, window, cx);
                    }
                }
                #[cfg(feature = "team")]
                app.finish_job_jump(window, cx);
                app.finish_lookup_jump(window, cx);
                if let Some(id) = hidden_work
                    && app.page == Page::Board
                {
                    app.nav.ranges.note_created(&app.shown, id);
                    if app.nav.ranges.hidden_creation(&app.shown).is_some()
                        && created_slot.is_none()
                    {
                        Arc::make_mut(&mut app.shown).focus = None;
                        app.nav.compact_details = false;
                        app.nav.calendar_details = navigation::CalendarDetails::Date;
                        if let Some(edit) = app.recent_edit.as_mut() {
                            edit.text = "已保存 · 在筛选范围外".into();
                            app.notice = Some(edit.text.clone());
                        }
                    }
                }
                if let Some(slot) = created_slot {
                    app.offer_created_slot(slot, window, cx);
                }
                // A second message can be typed while cancellation is in
                // flight. Re-check the *current* editors after retirement.
                if question && !app.read_denied {
                    if close_requested {
                        app.disarm_continuation();
                    }
                    app.on_turn_settled(window, cx);
                }
                if close_requested && app.can_close(window, cx) {
                    window.remove_window();
                    return;
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
fn test_desk() -> Desk {
    use mcbtodo_client::model::workspace::View;
    Desk::from_view(
        "socket".into(),
        "vault".into(),
        chrono_tz::UTC,
        None,
        View {
            cursor: Cursor {
                root: Id::new_v4(),
                epoch: Id::new_v4(),
                seq: 1,
                digest: "snapshot".into(),
            },
            date: "2026-12-29".parse().unwrap(),
            timezone: "UTC".into(),
            rows: vec![],
        },
    )
}

#[cfg(all(test, feature = "team", target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn skill_attachments_do_not_follow_the_same_model_to_another_service() {
        let a = SkillRecipient {
            user: Id::from_u128(1),
            session: None,
            scope: Id::from_u128(2),
            conversation: Id::from_u128(3),
            program: "codex",
            project: None,
            model: Some(("local-model", false)),
            service: Some(Id::from_u128(4)),
            endpoint: Some("http://127.0.0.1:8080/v1"),
        };
        assert!(a.keeps_selection(a, false));
        assert!(!a.keeps_selection(a, true));
        for next in [
            SkillRecipient {
                endpoint: Some("http://127.0.0.1:8888/v1"),
                ..a
            },
            SkillRecipient {
                service: Some(Id::from_u128(5)),
                ..a
            },
            SkillRecipient {
                session: Some(Id::from_u128(6)),
                ..a
            },
            SkillRecipient {
                user: Id::from_u128(7),
                ..a
            },
            SkillRecipient {
                scope: Id::from_u128(8),
                ..a
            },
            SkillRecipient {
                conversation: Id::from_u128(9),
                ..a
            },
            SkillRecipient {
                program: "opencode",
                ..a
            },
            SkillRecipient {
                model: Some(("other", false)),
                ..a
            },
        ] {
            assert!(!a.keeps_selection(next, false));
        }
    }
}
