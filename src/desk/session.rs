//! Own the window's in-flight read, submit, cancellation and reconnect lifecycle.
use super::*;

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
            live.stopping = true;
            self.shown.cancel_agent();
            cx.notify();
        }
    }

    pub(super) fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.identities.busy() {
            return false;
        }
        if self.room.unsaved(cx) || (self.room.editing() && self.sending) {
            self.error = Some("有未保存的修改。请先按 Ctrl ↵ 保存，或按 Esc 取消编辑。".into());
            cx.notify();
            return false;
        }
        if let Some(live) = &mut self.live {
            live.quit_when_done = true;
            self.stop_reply(cx);
            return false;
        }
        if self.sending {
            self.error = Some("操作尚未结束，请稍后关闭窗口。".into());
            cx.notify();
            return false;
        }
        true
    }

    // Only a routed /ask owns a live stream. Dropping the reply stops
    // sampling immediately, even if another invocation starts on the next frame.
    pub(super) fn follow_reply(&mut self, prompt: String, cx: &mut Context<Self>) {
        self.follow_latest = true;
        self.live = Some(LiveReply {
            prompt,
            message: None,
            approval: None,
            stopping: false,
            quit_when_done: false,
            _poll: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(50))
                        .await;
                    if this
                        .update(cx, |app, cx| {
                            let Some(live) = &mut app.live else { return };
                            if live.stopping {
                                app.shown.cancel_agent();
                            }
                            // A permission request can arrive without a text delta.
                            let approval = app.shown.agent_approval().map(|request| request.id);
                            if live.approval != approval {
                                live.approval = approval;
                                cx.notify();
                            }
                            if let Some(part) = app.shown.streaming()
                                && live.message.as_ref() != Some(&part)
                            {
                                live.message = Some(part);
                                cx.notify();
                            }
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
        let Some(ticket) = self.session.begin(&self.shown) else {
            // Never let an idle poll swallow Enter. A changed observation
            // invalidates this queued intent before it can be interpreted.
            if submission.is_some() && self.queued.is_none() {
                self.queued = submission;
            }
            return;
        };
        let focus = self.shown.focus;
        let mut desk = Arc::clone(&self.shown);
        if let Some(prompt) = submission
            .as_ref()
            .and_then(|s| s.source.chat()?.prompt_label())
        {
            // The input is replaced by progress and approval controls. Keep
            // Escape, paging and quit bound to the visible conversation.
            window.focus(&self.focus, cx);
            self.follow_reply(prompt, cx);
        }
        let follow_move = self.page == Page::Board
            && matches!(self.nav.mode, Mode::Week | Mode::Month)
            && submission.as_ref().is_some_and(|s| {
                matches!(
                    s.source,
                    Source::Form(DeskAction::Schedule { .. })
                        | Source::Button(DeskAction::Schedule { .. })
                )
            });
        let reconnect = submission.is_none() && std::mem::take(&mut self.reconnect);
        cx.spawn_in(window, async move |this, cx| {
            let (mut desk, submission, result, feedback, move_error) = cx
                .background_spawn(async move {
                    let result = match &submission {
                        None if reconnect => {
                            Arc::make_mut(&mut desk).with_feedback(Desk::reconnect)
                        }
                        None => Desk::poll_snapshot(&mut desk),
                        Some(cmd) => cmd.apply(Arc::make_mut(&mut desk)),
                    };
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
                            .and_then(|r| r.item.block)
                    {
                        let date = block.start.with_timezone(&desk.zone).date_naive();
                        if date != desk.view.date
                            && let Err(error) =
                                Arc::make_mut(&mut desk).with_feedback(|d| d.set_day(Some(date)))
                        {
                            move_error = Some(format!("已保存到 {date}，打开该日期失败。{error}"));
                        }
                    }
                    let feedback = Arc::get_mut(&mut desk).and_then(Desk::take_feedback);
                    (desk, submission, result, feedback, move_error)
                })
                .await;
            let _ = this.update_in(cx, |app, window, cx| {
                if !app.session.finish(&ticket) {
                    return;
                }
                if !ticket.valid(&app.shown, &desk) {
                    app.sending = false;
                    app.queued = None;
                    app.live = None;
                    app.read_denied = true;
                    window.focus(&app.focus, cx);
                    app.offline = Some("工作区或身份已变化，请重新打开并核对操作结果。".into());
                    cx.notify();
                    return;
                }
                let changed = matches!(result, Ok(true));
                let live = app.live.take();
                if live.as_ref().is_some_and(|reply| reply.quit_when_done) {
                    window.remove_window();
                    return;
                }
                // A lookup can succeed even when a subsequent board read fails.
                // Only a receipt matching this request may close its pending editor.
                let recovered = app.shown.scope == desk.scope
                    && app
                        .shown
                        .pending_write()
                        .is_some_and(|p| desk.last_acknowledged_write() == Some(p.id()));
                let follow_creation =
                    recovered && app.form.as_ref().is_some_and(|f| f.kind == FormKind::Add);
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
                let selecting_agent = submission.as_ref().is_some_and(|sent| {
                    matches!(sent.source, Source::Button(DeskAction::Agent(_)))
                });
                if let Some(sent) = submission {
                    app.sending = false;
                    app.error = match result {
                        Err(e) if e.is::<mcbtodo_client::desk::UnconfirmedPlan>() => {
                            app.notice = Some(e.to_string());
                            None
                        }
                        other => other.err().map(|e| format!("{e:#}")).or(move_error),
                    };
                    if selecting_agent {
                        app.finish_model_setup(window, cx);
                    }
                    let interrupted = live.is_some()
                        && desk.retry_prompt().as_deref()
                            == sent
                                .source
                                .chat()
                                .and_then(ComposerInput::prompt_label)
                                .as_deref()
                                .map(str::trim)
                        && desk.messages != app.shown.messages;
                    if interrupted {
                        // The persisted reply already shows the failure and the
                        // composer offers recovery. Avoid a second error banner.
                        app.error = None;
                    }
                    if let Some(entered) = sent.source.chat().map(ComposerInput::entered)
                        && (changed || interrupted)
                        && app.input.read(cx).value().as_str() == entered
                    {
                        app.input.update(cx, |s, cx| s.set_value("", window, cx));
                        app.draft = None;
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
                        draft.endpoint = desk.active_endpoint().map(str::to_owned);
                        draft.service = desk.active_service_id();
                        draft.model = desk
                            .active_model()
                            .map(|(id, personal)| (id.into(), personal));
                    }
                    if live.is_some() && app.page == Page::Chat {
                        app.input.update(cx, |s, cx| s.focus(window, cx));
                    }
                    if changed
                        && matches!(
                            sent.source,
                            Source::Form(_) | Source::Slots(..) | Source::Resource(..)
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
                            inbox = Some(action.clone());
                        }
                        if matches!(sent.source, Source::Form(DeskAction::Add(_)))
                            && app.page == Page::Board
                        {
                            app.nav.compact_details =
                                window.viewport_size().width < gpui_kit::px(layout::SPLIT);
                        }
                        if let Source::Readjust { plan, proof, row } = &sent.source {
                            readjust = Some((*plan, proof.clone(), *row));
                        }
                        if let Source::Travel(back, to) = sent.source {
                            travel = Some((back, app.location(), *to));
                        } else {
                            let before = app.location();
                            destination = app.after_submit(&sent, &desk, feedback.clone());
                            app.recent_edit = app
                                .notice
                                .clone()
                                .filter(|_| {
                                    desk.view.cursor != app.shown.view.cursor
                                        && sent.source.offers_undo()
                                })
                                .map(|text| {
                                    (text, desk.view.cursor.seq, std::time::Instant::now())
                                });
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
                    let hide = crate::workspace_client::hide_after_read(app.read_denied, &result);
                    if hide && !app.read_denied {
                        #[cfg(feature = "team")]
                        {
                            app.members = Default::default();
                        }
                        #[cfg(all(feature = "team", target_os = "linux"))]
                        {
                            app.background = Default::default();
                            app.account = None;
                        }
                        app.notice = None;
                        app.recent_edit = None;
                        app.checking = None;
                        window.focus(&app.focus, cx);
                    }
                    app.read_denied = hide;
                    let offline = result.err().map(|e| format!("{e:#}"));
                    let reconciled = app.shown.write_status() != desk.write_status();
                    if !reconnect
                        && !changed
                        && !reconciled
                        && offline == app.offline
                        && app.queued.is_none()
                    {
                        return;
                    }
                    app.offline = offline;
                    if reconciled {
                        app.checking = None;
                        app.notice = desk.write_notice().map(str::to_owned);
                        app.recent_edit = app
                            .notice
                            .clone()
                            .filter(|_| desk.write_status() == WriteStatus::Ready)
                            .map(|text| (text, desk.view.cursor.seq, std::time::Instant::now()));
                    }
                    if let Some(queued) = app.queued.take() {
                        if !changed && !reconciled && app.offline.is_none() {
                            app.request(Some(queued), window, cx);
                            return;
                        }
                        app.sending = false;
                        app.trail.origin = None;
                        app.error = Some("工作区已变化或离线，请核对后重新发送。".into());
                        if matches!(queued.source, Source::Button(DeskAction::Agent(_))) {
                            app.finish_model_setup(window, cx);
                        }
                    }
                    if app.shown.focus != focus
                        && let Some(id) = app.shown.focus
                        && desk.view.rows.iter().any(|r| r.item.id == id)
                    {
                        Arc::make_mut(&mut desk).focus = Some(id);
                    }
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
                if app.shown.user_id() != desk.user_id()
                    || app.shown.view.cursor.root != desk.view.cursor.root
                    || app.shown.view.cursor.epoch != desk.view.cursor.epoch
                {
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
                    app.swap_drafts(&desk, window, cx);
                }
                if app.shown.agent_name() != desk.agent_name() {
                    let hint = if desk.agent_name() == "local" {
                        "写下想法…"
                    } else {
                        "输入问题…"
                    };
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
                app.shown = desk;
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
                if (changed || reconnect) && load == app.room.load && app.needs_inventory() {
                    app.refresh_room(window, cx);
                }
                #[cfg(feature = "inbox")]
                if let Some(action) = inbox {
                    app.finish_inbox(action, window, cx);
                }
                #[cfg(all(feature = "team", target_os = "linux"))]
                app.finish_job_jump(window, cx);
                cx.notify();
            });
        })
        .detach();
    }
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
