//! A visible conversation and its parked siblings never borrow each other's
//! stream, approval control or submission ticket. Only the editor is reused.
use super::*;
use activity::{Activity, MAX_ACTORS};
use mcbtodo_client::desk::Conversation;
use std::sync::atomic::Ordering;
pub(in crate::desk) mod watch;

#[derive(Default)]
pub(in crate::desk) struct Turns {
    pub(in crate::desk) ledger: usage::Ledger,
    pub(in crate::desk) watches: watch::Book,
    pub(in crate::desk) signals: signals::Inbox,
    parked: HashMap<Id, Channel>,
    switching: Option<Id>,
    pub(super) finished: Option<(Id, bool)>,
    pub(super) asides: HashMap<Id, Vec<aside::Aside>>,
    pub(super) generation: u64,
    pub(super) selection: HashMap<Id, Id>,
    pub(super) titles: HashMap<Id, String>,
}

struct Channel {
    desk: Arc<Desk>,
    session: WindowSession,
    live: Option<LiveReply>,
    receipt: Option<TurnReceipt>,
    error: Option<String>,
    status: Option<Activity>,
}

impl LiveReply {
    pub(super) fn stop(&mut self, desk: &Desk) {
        self.cancel.store(true, Ordering::Release);
        self.stopping = true;
        self.approval = None;
        desk.cancel_agent();
    }

    fn activity(&self) -> Activity {
        if !self.stopping && self.dialogue.waiting() {
            return Activity::Asking;
        }
        Activity::active(self.stopping, self.approval)
    }

    fn sample(&mut self, desk: &Desk, _window: &mut Window, _cx: &mut Context<Workbench>) -> bool {
        if self.stopping {
            desk.cancel_agent();
            return false;
        }
        let approval = desk.agent_approval().map(|r| r.id);
        let changed = approval != self.approval;
        let changed = self.dialogue.sample(desk, _window, _cx) || changed;
        self.approval = approval;
        if let Some(part) = desk.streaming()
            && self.message.as_ref() != Some(&part)
        {
            self.message = Some(part);
            return true;
        }
        changed
    }
}

impl Turns {
    pub(super) fn stop_all(&mut self) -> bool {
        let mut running = false;
        for lane in self.parked.values_mut() {
            if let Some(live) = &mut lane.live {
                live.stop(&lane.desk);
                running = true;
            }
        }
        running
    }

    pub(super) fn active_count(&self) -> usize {
        self.parked
            .values()
            .filter(|lane| lane.live.is_some())
            .count()
    }

    fn busy(&self) -> bool {
        self.parked.values().any(|lane| lane.live.is_some())
    }

    pub(super) fn unresolved(&self) -> usize {
        self.parked
            .values()
            .filter(|lane| lane.receipt.as_ref().is_some_and(TurnReceipt::needs_check))
            .count()
    }

    // A detached SDK task can run for a moment after the user logs out.
    // Its callback cannot rediscover a fresh channel by conversation alone.
    fn accepts(&self, chat: Id, turn: Id) -> bool {
        self.parked
            .get(&chat)
            .and_then(|lane| lane.live.as_ref())
            .is_some_and(|live| live.id == turn)
    }
}

impl Drop for Turns {
    fn drop(&mut self) {
        self.stop_all();
    }
}

impl Workbench {
    pub(in crate::desk) fn chat_events(&self) -> Vec<signals::Event> {
        if self.read_denied || self.offline.is_some() {
            return vec![];
        }
        let current = signals::Event::current(
            self.shown.conversation_id(),
            self.live.as_ref(),
            self.last_turn.as_ref(),
        );
        self.turns
            .parked
            .iter()
            .filter_map(|(&id, lane)| {
                let event = signals::Event::current(id, lane.live.as_ref(), lane.receipt.as_ref())?;
                Observation::capture(&lane.desk)
                    .same_scope(&self.shown)
                    .then_some(event)
            })
            .chain(current)
            .collect()
    }

    pub(in crate::desk) fn running_turn(&self) -> Option<Id> {
        self.live.as_ref().map(|live| live.id)
    }

    pub(in crate::desk) fn running_turn_in(&self, id: Id) -> Option<Id> {
        if self.read_denied {
            return None;
        }
        if id == self.shown.conversation_id() {
            return self.running_turn();
        }
        let lane = self.turns.parked.get(&id)?;
        if !Observation::capture(&lane.desk).same_scope(&self.shown) {
            return None;
        }
        Some(lane.live.as_ref()?.id)
    }

    pub(in crate::desk) fn finished_turn(&self) -> Option<(Id, bool)> {
        self.turns.finished
    }

    pub(in crate::desk) fn running_chat(&self, id: Id) -> Option<&'static str> {
        if self.read_denied {
            return None;
        }
        if id == self.shown.conversation_id() {
            return self.live.as_ref().map(|l| l.activity().label());
        }
        let lane = self.turns.parked.get(&id)?;
        if !Observation::capture(&lane.desk).same_scope(&self.shown) {
            return None;
        }
        lane.live
            .as_ref()
            .map(LiveReply::activity)
            .or(lane.status)
            .map(Activity::label)
    }

    pub(in crate::desk) fn chat_catalog(&self) -> Vec<Conversation> {
        if self.read_denied {
            return Vec::new();
        }
        let mut chats = self.shown.conversations();
        // A fresh tab, and a worker still waiting for its first archive lock,
        // can be missing from another view's last good on-disk catalog.
        for (&id, lane) in &self.turns.parked {
            if Observation::capture(&lane.desk).same_scope(&self.shown)
                && !chats.iter().any(|c| c.id == id)
                && let Some(row) = lane.desk.conversations().into_iter().find(|c| c.id == id)
            {
                chats.push(row);
            }
        }
        for row in &mut chats {
            if row.updated == 0
                && row.count == 0
                && let Some(title) = self.turns.titles.get(&row.id)
            {
                row.title.clone_from(title);
            }
        }
        chats
    }

    pub(in crate::desk) fn stop_chat(&mut self, id: Id, cx: &mut Context<Self>) {
        if id == self.shown.conversation_id() {
            self.stop_reply(cx);
        } else if let Some(lane) = self.turns.parked.get_mut(&id)
            && Observation::capture(&lane.desk).same_scope(&self.shown)
            && let Some(live) = &mut lane.live
        {
            live.stop(&lane.desk);
            cx.notify();
        }
    }

    pub(in crate::desk) fn can_route_chat(&self) -> bool {
        self.turns.switching.is_none()
            && (!self.sending || self.live.as_ref().is_some_and(|l| !l.quit_when_done))
            && self.queued.is_none()
            && self.offline.is_none()
            && !self.read_denied
            && !self.ai_search_busy()
            && self.form.is_none()
            && self.shown.write_status() == WriteStatus::Ready
            && !self.shown.confirm
            && !self.shown.drafting()
    }

    pub(in crate::desk) fn routing_chat(&self) -> bool {
        self.turns.switching.is_some()
    }

    pub(in crate::desk) fn stop_background_replies(&mut self, cx: &mut Context<Self>) -> bool {
        let busy = self.turns.stop_all() | self.turns.stop_asides();
        if busy {
            cx.notify();
        }
        busy
    }

    pub(in crate::desk) fn background_replies(&self) -> bool {
        self.turns.busy() || self.turns.aside_count() > 0
    }

    pub(in crate::desk) fn safe_return(&self, source: &Source) -> bool {
        matches!(source, Source::Button(DeskAction::Switch(id)) if self.turns.parked.contains_key(id))
            && self.can_route_chat()
    }

    pub(in crate::desk) fn has_other_chats(&self) -> bool {
        !self.turns.parked.is_empty()
    }

    pub(in crate::desk) fn has_background_turns(&self) -> bool {
        self.background_replies() || self.turns.unresolved() > 0
    }

    // Idle navigation stays on the normal SDK path. When the source is live,
    // start from an independent view, never a Desk clone (which shares the
    // source stream). Returning to a parked tab revalidates its own view.
    pub(in crate::desk) fn route_chat(
        &mut self,
        source: &Source,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let (target, action, command) = match source {
            Source::Button(action @ DeskAction::NewChat(_)) => (None, action.clone(), None),
            Source::Button(action @ DeskAction::Switch(id)) => {
                if *id == self.shown.conversation_id() {
                    return true;
                }
                (Some(*id), action.clone(), None)
            }
            Source::Chat(ComposerInput::Text(line)) if !self.sending && self.has_other_chats() => {
                // A numeric /switch refers to the SDK's /sessions order, not
                // the grouped sidebar. Let the SDK handle all other commands.
                let Some(id) = switch_target(&self.shown, line)
                    .filter(|id| self.turns.parked.contains_key(id))
                else {
                    return false;
                };
                (
                    Some(id),
                    DeskAction::Switch(id),
                    Some((self.input_version, line.clone())),
                )
            }
            _ => return false,
        };
        let parked = target.and_then(|id| self.turns.parked.get(&id));
        if parked.is_none()
            && self.live.is_none()
            && !self
                .last_turn
                .as_ref()
                .is_some_and(TurnReceipt::needs_check)
        {
            return false;
        }
        if !self.can_route_chat() || self.chat_input_composing(cx) {
            self.error = Some("请先结束输入或核对当前操作，再切换会话。".into());
            cx.notify();
            return true;
        }
        if parked.is_none() && self.turns.active_count() >= MAX_ACTORS {
            self.error = Some("请先等待后台回复完成，或回到已有会话。".into());
            cx.notify();
            return true;
        }
        let old = Arc::clone(&self.shown);
        let destination = parked.map(|lane| Arc::clone(&lane.desk));
        let route = Id::new_v4();
        self.turns.switching = Some(route);
        cx.spawn_in(window, async move |this, cx| {
            let outcome = cx
                .background_spawn(async move { prepare(&old, destination, action) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                if app.turns.switching != Some(route) {
                    return;
                }
                app.turns.switching = None;
                cx.notify();
                match outcome {
                    Ok(next)
                        if app.can_route_chat()
                            && !app.chat_input_composing(cx)
                            && Observation::capture(&app.shown).same_scope(&next)
                            && target.is_none_or(|id| id == next.conversation_id()) =>
                    {
                        app.enter_chat(next, command, w, cx);
                    }
                    Err(err) if inaccessible(&err) || app.shown.remote_address().is_some() => {
                        app.stop_reply(cx);
                        app.invalidate_reader(w, cx);
                        app.offline = Some("无法核对会话访问权限，请重新连接。".into());
                    }
                    _ => app.error = Some("未切换。请核对当前会话、权限和工作区。".into()),
                }
            });
        })
        .detach();
        cx.notify();
        true
    }

    fn enter_chat(
        &mut self,
        mut next: Arc<Desk>,
        command: Option<(u64, String)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = next.conversation_id();
        let mut restore = self.turns.parked.remove(&id);
        if let Some(mut lane) = restore.take() {
            // A final response may have arrived while checking access. Always
            // retain the channel's reply, never the older probe's transcript.
            if !Arc::make_mut(&mut lane.desk).merge_question_board(&next) {
                self.turns.parked.insert(id, lane);
                self.error = Some("会话已变化，请重新选择。".into());
                return;
            }
            next = Arc::clone(&lane.desk);
            restore = Some(lane);
        }
        let old = self.shown.conversation_id();
        self.disarm_continuation();
        let mut session = std::mem::take(&mut self.session);
        if self.live.is_none() {
            // Late idle polls must not install an older board after a return.
            session = WindowSession::default();
        }
        let status = self
            .last_turn
            .as_ref()
            .filter(|r| r.needs_check())
            .map(|r| {
                if r.outcome() == Outcome::Stopped {
                    Activity::Stopped
                } else {
                    Activity::Failed
                }
            });
        self.turns.parked.insert(
            old,
            Channel {
                desk: Arc::clone(&self.shown),
                session,
                live: self.live.take(),
                receipt: self.last_turn.take(),
                error: self.error.take(),
                status,
            },
        );
        self.turns.finished = None;
        self.chat_panels.cancel_timing();
        if let Some((version, line)) = command
            && draft_matches(
                self.input_version,
                Some(version),
                &self.input.read(cx).value(),
                &line,
                self.input.read(cx).is_composing(),
            )
        {
            self.input
                .update(cx, |field, cx| field.set_value("", w, cx));
            self.draft = None;
        }
        self.swap_drafts(&next, w, cx);
        self.notice = None;
        self.checking = None;
        #[cfg(all(feature = "team", target_os = "linux"))]
        self.agents.reset_selection();
        if let Some(lane) = restore {
            self.session = lane.session;
            self.live = lane.live;
            if let Some(receipt) = &lane.receipt {
                self.turns.finished =
                    Some(receipt.settled(&next, lane.status == Some(Activity::Finished)));
            }
            self.last_turn = lane.receipt;
            self.error = lane.error;
        }
        self.shown = next;
        self.finish_branch(w, cx);
        self.finish_archive_jump(w, cx);
        self.sending = self.live.is_some();
        let submit = !self.sending && !self.chat_options.ctrl_enter;
        let hint = crate::desk::ui::chat::draft_hint(self.shown.agent_name());
        self.input.update(cx, |s, cx| {
            s.set_submit_on_enter(submit, cx);
            s.set_placeholder(hint, w, cx);
        });
        self.notify_segments(w, cx);
        if self.turns.finished.is_some() {
            self.on_turn_settled(w, cx);
        }
    }

    pub(super) fn sample_reply(
        &mut self,
        chat: Id,
        turn: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(live) = self.live.as_mut().filter(|l| l.id == turn) {
            if live.sample(&self.shown, window, cx) {
                let pause = live.approval.is_some();
                let pause = pause || live.dialogue.waiting();
                if pause {
                    self.disarm_continuation();
                }
                self.unread_reply = !self.follow_latest;
                cx.notify();
            }
        } else if self.turns.accepts(chat, turn)
            && let Some(lane) = self.turns.parked.get_mut(&chat)
            && let Some(live) = &mut lane.live
            && live.sample(&lane.desk, window, cx)
        {
            cx.notify();
        }
    }
}

fn switch_target(desk: &Desk, line: &str) -> Option<Id> {
    let (command, arg) = line.trim().split_once(char::is_whitespace)?;
    if command != "/switch" || line.trim().len() > 4096 {
        return None;
    }
    let arg = arg.trim();
    arg.parse().ok().or_else(|| {
        let index = arg.parse::<usize>().ok()?.checked_sub(1)?;
        Some(desk.conversations().get(index)?.id)
    })
}

fn prepare(
    old: &Desk,
    destination: Option<Arc<Desk>>,
    action: DeskAction,
) -> anyhow::Result<Arc<Desk>> {
    if let Some(mut next) = destination {
        anyhow::ensure!(Observation::capture(old).same_scope(&next), "会话范围已变");
        Desk::poll_question_board(&mut next)?;
        return Ok(next);
    }
    let mut next = Arc::new(old.independent_view());
    Desk::poll_snapshot(&mut next)?;
    match action {
        // The independent view already owns a new, empty chat. Creating
        // another one here would add an unrequested blank to the archive.
        DeskAction::NewChat(title) if title.trim().is_empty() => (),
        DeskAction::NewChat(title) => {
            Arc::make_mut(&mut next).execute(DeskAction::ChatTitle(title))?
        }
        DeskAction::Switch(_) => Arc::make_mut(&mut next).execute(action)?,
        _ => anyhow::bail!("不是会话导航"),
    }
    Ok(next)
}

pub(super) struct Completion {
    pub(super) chat: Id,
    pub(super) turn: Id,
    pub(super) ticket: crate::workspace_client::Ticket,
    pub(super) desk: Arc<Desk>,
    pub(super) submission: Option<Submission>,
    pub(super) result: anyhow::Result<bool>,
    pub(super) state: TurnState,
}

impl Workbench {
    pub(super) fn settle_parked(
        &mut self,
        done: Completion,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Completion {
            chat,
            turn,
            ticket,
            mut desk,
            submission,
            result,
            state,
        } = done;
        if !self.turns.accepts(chat, turn) || self.read_denied {
            return;
        }
        let Some(lane) = self.turns.parked.get_mut(&chat) else {
            return;
        };
        let Some(sent) = submission else {
            // A late read can revoke access. It must never replace the
            // worker's newer reply or the board of a different conversation.
            if lane.session.finish_live_read(&ticket)
                && (crate::workspace_client::hide_after_read(false, &result)
                    || !Observation::capture(&lane.desk).same_scope(&desk)
                    || (result.is_err() && desk.remote_address().is_some()))
            {
                self.stop_reply(cx);
                self.invalidate_reader(w, cx);
                self.offline = Some("后台会话权限待核对，请重新连接。".into());
                cx.notify();
            }
            return;
        };
        if !lane.session.finish(&ticket) {
            return;
        }
        let Some(live) = lane.live.take() else {
            return;
        };
        if !Observation::capture(&self.shown).same_scope(&desk)
            || !Arc::ptr_eq(&live.cancel, &state.cancel)
            || !ticket.join_question(&lane.desk, Arc::make_mut(&mut desk))
        {
            self.stop_reply(cx);
            self.invalidate_reader(w, cx);
            self.offline = Some("后台会话身份已变化，请重新打开并核对结果。".into());
            cx.notify();
            return;
        }
        let unknown = result
            .as_ref()
            .is_err_and(crate::workspace_client::plan_unknown);
        let receipt = TurnReceipt::complete(&sent, &live, &desk, state, result.is_err(), unknown);
        self.turns.watches.settle(chat, &receipt);
        self.turns.ledger.settle(&desk, &receipt);
        lane.status = Some(match receipt.outcome() {
            Outcome::Replied => Activity::Finished,
            Outcome::ReturnedAfterStop => Activity::Returned,
            Outcome::Stopped => Activity::Stopped,
            Outcome::Check => Activity::Failed,
        });
        lane.error = result
            .as_ref()
            .err()
            .and_then(|e| turn_error(e, Some(&receipt.state)));
        self.turns.titles.remove(&chat);
        lane.receipt = Some(receipt);
        lane.desk = desk;
        self.report_peer(chat, turn, cx);
        cx.notify();
    }
}

fn inaccessible(error: &anyhow::Error) -> bool {
    use mcbtodo_client::ClientError::*;
    matches!(
        crate::workspace_client::cause(error),
        Some(PermissionDenied | Authentication | ContextMismatch | RootChanged)
    )
}

#[cfg(test)]
mod tests;
