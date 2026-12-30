//! Route user intent and reconcile the result with the current location.
use super::*;
use std::{
    collections::HashSet,
    sync::{LazyLock, Mutex, atomic::Ordering},
};

impl DraftContext {
    const REVIEW_DESTINATION: &str = "草稿尚未发出。请核对当前 Agent 和附件，再次发送。";
    const REVIEW_FOCUS: &str = "将分享的工作或 Agent 已变化，请清空后重新输入。";
    const REVIEW_OPERATION: &str = "输入期间工作区或选择已变化。请核对当前工作与计划，再次发送。";

    pub(super) fn dismiss_hint(error: &mut Option<String>) {
        if matches!(
            error.as_deref(),
            Some(Self::REVIEW_DESTINATION | Self::REVIEW_FOCUS | Self::REVIEW_OPERATION)
        ) {
            *error = None;
        }
    }
}

// This is a window-to-window reservation inside this process only. It
// prevents a second timed start here before the SDK checks its own lock.
// Other processes remain subject to the SDK's independent chat lock.
#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct ChatKey(Id, Id, Id, Id, Id);
static TURNS: LazyLock<Mutex<HashSet<ChatKey>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
struct Reservation(ChatKey);

impl Reservation {
    fn acquire(desk: &Desk) -> anyhow::Result<Self> {
        let key = ChatKey(
            desk.view.cursor.root,
            desk.view.cursor.epoch,
            desk.user_id(),
            desk.scope,
            desk.conversation_id(),
        );
        anyhow::ensure!(
            TURNS.lock().unwrap_or_else(|e| e.into_inner()).insert(key),
            "本程序的另一个窗口正在使用这段会话。本轮未开始、未发送。"
        );
        Ok(Self(key))
    }
}

impl Drop for Reservation {
    fn drop(&mut self) {
        TURNS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&self.0);
    }
}

impl TurnState {
    pub(super) fn check_cancel(&self) -> anyhow::Result<()> {
        anyhow::ensure!(
            !self.cancel.load(Ordering::Acquire),
            "已取消，尚未调用提问。"
        );
        Ok(())
    }

    pub(super) fn can_recover(&self, plan_unknown: bool) -> bool {
        self.progress == QuestionProgress::NotSent && !plan_unknown
    }
}

impl ComposerInput {
    fn reserve(&self, desk: &mut Desk) -> anyhow::Result<Reservation> {
        let reservation = Reservation::acquire(desk)?;
        let line = self.entered().trim();
        anyhow::ensure!(
            !line.is_empty() && line.len() <= 4096 && !line.contains('\0'),
            "问题或命令限 1 至 4096 字节，请检查是否含空字符。"
        );
        if let Self::Text(_) = self {
            let mut words = line.split_whitespace().skip(1);
            if self.shares_focus() {
                words.next();
            }
            anyhow::ensure!(words.next().is_some(), "请填写要发送的问题。");
        }
        anyhow::ensure!(
            desk.agent_name() != "local" && !desk.agent_running(),
            "请先核对当前 Agent 和会话。"
        );
        anyhow::ensure!(
            !desk.refresh_agent_access(),
            "本机权限已改变，请先核对当前接收方和附件。"
        );
        if let Some(reason) = desk.agent_access().blocked(self.shares_focus()) {
            anyhow::bail!(reason);
        }
        desk.validate_active_service()?;
        #[cfg(target_os = "linux")]
        if let Self::Question { files, .. } = self {
            desk.check_attachments(files)?;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if let Self::Question { skills, .. } = self
            && !skills.is_empty()
        {
            let current = desk.vault_skills()?;
            anyhow::ensure!(
                skills.len() <= 32
                    && skills
                        .iter()
                        .enumerate()
                        .all(|(i, s)| current.contains(s) && !skills[..i].contains(s)),
                "所选技能有变化。请重新核对全文。"
            );
        }
        Ok(reservation)
    }

    fn ask_action(&self) -> DeskAction {
        self.question().unwrap_or_else(|| {
            fn split(text: &str) -> Option<(&str, &str)> {
                text.split_once(char::is_whitespace)
            }
            let focus = self.shares_focus();
            let command = self.entered().trim();
            let question = split(command).map_or("", |(_, args)| args.trim());
            let prompt = if focus {
                split(question).map_or("", |(_, prompt)| prompt.trim())
            } else {
                question
            };
            DeskAction::Ask {
                prompt: prompt.to_owned(),
                focus,
            }
        })
    }

    pub(super) fn send_checked(
        &self,
        desk: &mut Desk,
        carries_materials: bool,
        before: impl FnOnce(&mut Desk) -> anyhow::Result<()>,
    ) -> anyhow::Result<()> {
        let skills: &[mcbtodo_client::desk::VaultSkill] = match self {
            #[cfg(all(feature = "team", target_os = "linux"))]
            Self::Question { skills, .. } => skills,
            _ => &[],
        };
        #[cfg(target_os = "linux")]
        if let Self::Question { files, .. } = self
            && !files.is_empty()
        {
            return desk.ask_with_attachments(self.ask_action(), skills, files, before);
        }
        // A material excerpt has already been folded into the visible text
        // and is not in `files`. Use the one-shot path for Pi/OMP so it can
        // neither read a retained conversation nor join its next prompt.
        // Other clients still require the interactive approval channel.
        if carries_materials && session::protocol::continuity(desk).is_some() {
            return desk.ask_checked(self.ask_action(), skills, before);
        }
        desk.ask_interactive(self.ask_action(), skills, before)
    }

    pub(super) fn entered(&self) -> &str {
        match self {
            Self::Text(line) => line,
            Self::Question { entered, .. } => entered,
        }
    }

    // Plain text addressed to the local conversation is the record itself.
    // Slash commands may already have committed a separate workspace write.
    pub(super) fn is_local_note(&self) -> bool {
        matches!(self, Self::Text(line) if !line.trim_start().starts_with('/'))
    }

    pub(super) fn asks(&self) -> bool {
        match self {
            Self::Text(line) => line.split_whitespace().next() == Some("/ask"),
            Self::Question { .. } => true,
        }
    }

    pub(super) fn shares_focus(&self) -> bool {
        match self {
            Self::Text(line) => Desk::shares_focus(line),
            Self::Question { focus, .. } => *focus,
        }
    }

    pub(super) fn question(&self) -> Option<DeskAction> {
        match self {
            Self::Text(_) => None,
            Self::Question { entered, focus, .. } => Some(DeskAction::Ask {
                prompt: entered.trim().to_owned(),
                focus: *focus,
            }),
        }
    }

    // The live reply and recovery preview use the same display label as
    // the SDK transcript. It never goes back into the command parser.
    pub(super) fn prompt_label(&self) -> Option<String> {
        if !self.asks() {
            return None;
        }
        Some(self.ask_action().label())
    }
}

impl Source {
    fn changes_scope(&self, desk: &Desk) -> bool {
        match self {
            Self::Home => {
                desk.is_owner()
                    && desk.session_id().is_none()
                    && desk.scope != desk.view.cursor.root
            }
            Self::Weekly(_, id, _) => *id != desk.scope,
            Self::Travel(_, target) => target.changes_scope(desk),
            Self::Switch(_, DeskAction::Scope(_))
            | Self::Form(DeskAction::Scope(_))
            | Self::Button(DeskAction::Scope(_)) => true,
            Self::Chat(ComposerInput::Text(line)) => {
                line.split_whitespace().next() == Some("/scope")
            }
            _ => false,
        }
    }

    pub(super) fn selects_agent(&self) -> bool {
        #[cfg(target_os = "linux")]
        if matches!(self, Self::Project(_)) {
            return true;
        }
        matches!(self, Self::Button(DeskAction::Agent(_)))
    }

    fn replaces_receipt(&self, desk: &Desk) -> bool {
        self.changes_scope(desk)
            || match self {
                Self::Fork(..) => true,
                Self::Travel(_, target) => target.changes_chat(desk),
                Self::Switch(_, DeskAction::Switch(_) | DeskAction::NewChat(_))
                | Self::Form(DeskAction::Switch(_) | DeskAction::NewChat(_))
                | Self::Button(DeskAction::Switch(_) | DeskAction::NewChat(_)) => true,
                Self::Chat(ComposerInput::Text(line)) => matches!(
                    line.split_whitespace().next(),
                    Some("/switch" | "/chat-new" | "/ask" | "/fork")
                ),
                _ => self.chat().is_some_and(ComposerInput::asks),
            }
    }

    fn navigate(&self) -> bool {
        match self {
            Self::Fork(..) => true,
            Self::Switch(..) | Self::Slots(..) | Self::Shift(..) | Self::OpenPlan(_) => true,
            Self::Button(
                DeskAction::Switch(_)
                | DeskAction::NewChat(_)
                | DeskAction::Day(_)
                | DeskAction::Plan(_)
                | DeskAction::Scope(_)
                | DeskAction::Focus(_),
            ) => true,
            Self::Chat(ComposerInput::Text(text)) => {
                let mut words = text.split_whitespace();
                match words.next() {
                    Some("/switch" | "/chat-new" | "/fork") => true,
                    Some("/day" | "/plan" | "/scope" | "/focus") => words.next().is_some(),
                    _ => false,
                }
            }
            _ => false,
        }
    }

    pub(super) fn chat(&self) -> Option<&ComposerInput> {
        match self {
            Self::Chat(input) => Some(input),
            #[cfg(feature = "team")]
            Self::TimedChat(input, ..) => Some(input),
            _ => None,
        }
    }

    pub(super) fn offers_undo(&self) -> bool {
        #[cfg(feature = "team")]
        if matches!(
            self,
            Self::Assign(..) | Self::Runs(_) | Self::Agents(_) | Self::TimedChat(..)
        ) {
            return false;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if matches!(self, Self::Background(_)) {
            return false;
        }
        self.is_edit()
    }

    pub(super) fn is_edit(&self) -> bool {
        match self {
            #[cfg(all(feature = "team", target_os = "linux"))]
            Self::Background(_) => true,
            #[cfg(feature = "inbox")]
            Self::Inbox(..) => true,
            #[cfg(feature = "team")]
            Self::Assign(..) | Self::Runs(_) | Self::Agents(_) | Self::TimedChat(..) => true,
            Self::Weekly(..)
            | Self::Complete(_)
            | Self::Segment(_)
            | Self::Resource(..)
            | Self::Form(_)
            | Self::Slots(..)
            | Self::Shift(..) => true,
            Self::Button(action) => matches!(
                action,
                DeskAction::Rename(_)
                    | DeskAction::Due(_)
                    | DeskAction::Schedule { .. }
                    | DeskAction::Unschedule
                    | DeskAction::Add(_)
                    | DeskAction::Done
                    | DeskAction::Toggle(_)
                    | DeskAction::Set { .. }
                    | DeskAction::SetDue { .. }
                    | DeskAction::SetSchedule { .. }
                    | DeskAction::Undo
                    | DeskAction::Redo
                    | DeskAction::Confirm
            ),
            _ => false,
        }
    }
}

impl Submission {
    fn new(source: Source, page: Page) -> Self {
        let transcript = match &source {
            Source::Chat(_) => true,
            #[cfg(feature = "team")]
            Source::TimedChat(..) => true,
            Source::Button(
                DeskAction::Agent(_) | DeskAction::Undo | DeskAction::Redo | DeskAction::Day(_),
            ) => false,
            Source::Button(_) => page == Page::Chat,
            _ => false,
        };
        Self {
            source,
            transcript,
            original: None,
        }
    }

    pub(super) fn completion(desk: &Desk) -> Option<Self> {
        Some(Self {
            source: Source::Complete(Completion::capture(desk)?),
            original: None,
            transcript: false,
        })
    }

    #[cfg(test)]
    pub(super) fn apply(&self, desk: &mut Desk) -> anyhow::Result<bool> {
        self.apply_with(desk, &mut TurnState::default(), &mut None)
    }

    pub(super) fn apply_with(
        &self,
        desk: &mut Desk,
        turn: &mut TurnState,
        import: &mut Option<(Id, Pending)>,
    ) -> anyhow::Result<bool> {
        // Reset before attachment, revision, reservation and cancellation checks.
        // A refusal here must not inherit the previous question's return.
        if self.source.chat().is_some_and(ComposerInput::asks) {
            desk.reset_turn_progress();
        }
        if self.transcript {
            self.run(desk, turn, import)
        } else {
            desk.with_feedback(|desk| self.run(desk, turn, import))
        }
    }

    fn run(
        &self,
        desk: &mut Desk,
        turn: &mut TurnState,
        import: &mut Option<(Id, Pending)>,
    ) -> anyhow::Result<bool> {
        #[cfg(not(feature = "inbox"))]
        let _ = import;
        let carries_materials = match self.source.chat().filter(|input| input.asks()) {
            Some(input) => {
                input
                    .check_embedded_reference(desk)
                    .map_err(anyhow::Error::msg)?
                    || self.original.is_some()
            }
            None => false,
        };
        if carries_materials {
            anyhow::ensure!(
                !desk.refresh_agent_access() && desk.agent_access().focus,
                "材料共享权限已改变，请重新核对。"
            );
            // A picker or recovered handoff can outlive the resident's
            // cursor. Recheck before any Agent process or timed write starts.
            anyhow::ensure!(
                desk.environment_if_current()?.is_some(),
                "材料版本待核对，未发送。"
            );
        }
        match &self.source {
            Source::Fork(old, keep, title) => {
                anyhow::ensure!(
                    Observation::capture(old).same_scope(desk)
                        && desk.conversation_id() == old.conversation_id()
                        && desk.messages == old.messages,
                    "会话已变化，请重新选择分支位置"
                );
                desk.fork_conversation(*keep, title)?;
            }
            #[cfg(feature = "inbox")]
            Source::Inbox(seen, action) => {
                anyhow::ensure!(
                    *seen == Observation::capture(desk),
                    "范围或收件箱已变化，请核对后重试"
                );
                let base = desk.view.cursor.clone();
                match action {
                    InboxAction::Capture(title) => desk.capture_inbox(desk.scope, &base, title)?,
                    InboxAction::Import(title) => {
                        // An unknown delivery is Ok + Pending. Only return its reservation
                        // after dispatch succeeds, never on a definite refusal.
                        let mut reserved = None;
                        desk.capture_inbox_checked(desk.scope, &base, title, |work, token| {
                            reserved = Some((work, token));
                            Ok(())
                        })?;
                        *import = reserved;
                    }
                    InboxAction::File { id, schedule: None } => {
                        desk.file_inbox(desk.scope, &base, *id)?
                    }
                    InboxAction::File {
                        id,
                        schedule: Some(block),
                    } => desk.schedule_inbox(desk.scope, &base, *id, *block)?,
                    InboxAction::Move { id, home } => {
                        anyhow::ensure!(
                            desk.is_owner() && desk.session_id().is_none(),
                            "只有本机库主可以移动收件"
                        );
                        desk.edit_resource(
                            base,
                            ResourceEdit::Move {
                                id: *id,
                                home: *home,
                            },
                        )?;
                    }
                }
            }
            Source::Resource(base, edit) => desk.edit_resource(base.clone(), edit.clone())?,
            Source::Weekly(seen, target, edits) => {
                anyhow::ensure!(
                    seen == &Observation::capture(desk),
                    "工作区已变化，请重新核对一周"
                );
                desk.draft_week_deadlines(&desk.view.cursor.clone(), *target, edits)?;
            }
            Source::Complete(action) => action.apply(desk)?,
            Source::Segment(edit) => edit.apply(desk)?,
            #[cfg(feature = "team")]
            Source::Assign(id, assignment) => desk.assign_work(*id, assignment.clone())?,
            #[cfg(feature = "team")]
            Source::Runs(changes) => desk.update_runs(changes.clone())?,
            #[cfg(feature = "team")]
            Source::Agents(ids) => team::execute(desk, ids)?,
            #[cfg(all(feature = "team", target_os = "linux"))]
            Source::Background(action) => action.apply(desk)?,
            Source::DismissReceipt(pending) => desk.dismiss_write(*pending)?,
            Source::Home => {
                let mut home = desk.clone();
                // The session's current authorized scope is its home. Only the
                // unsessioned owner can choose the workspace root implicitly.
                if home.is_owner() && home.session_id().is_none() {
                    home.enter_scope(home.view.cursor.root)?;
                }
                home.set_day(None)?;
                *desk = home;
            }
            Source::Slots(ids, first) => desk.propose_slot_block(ids, *first)?,
            Source::Shift(ids, days) => desk.propose_shift(ids, *days)?,
            Source::Travel(_, to) => return to.load(desk),
            Source::OpenPlan(id) => desk.select_plan(*id)?,
            Source::Readjust { plan, proof, row } => {
                anyhow::ensure!(
                    desk.confirm
                        && desk.can_decide()
                        && desk.pending_redo().is_none()
                        && desk.plan.as_ref().is_some_and(|p| p.id == *plan
                            && &p.proof == proof
                            && p.status == PlanStatus::Draft
                            && p.rows.get(*row).is_some_and(|r| r.selected)),
                    "计划已改变，请重新核对。"
                );
                // Only dismiss the pending confirmation. The editor opens on
                // this exact returned revision, never submitting an edit here.
                desk.execute(DeskAction::Cancel)?;
            }
            // Calendar navigation is silent, including a jump from a journal page.
            Source::Button(DeskAction::Day(day)) | Source::Switch(_, DeskAction::Day(day)) => {
                desk.set_day(*day)?
            }
            // Capture the local reply without generating a user message or touching the draft.
            Source::VaultPermission(command) => desk.send_ephemeral(command)?,
            #[cfg(target_os = "linux")]
            Source::Project(project) => desk.select_project_agent(project.as_ref().clone())?,
            Source::Chat(input) if input.asks() => {
                turn.check_cancel()?;
                let _reservation = input.reserve(desk)?;
                let result = input.send_checked(desk, carries_materials, |_| turn.check_cancel());
                turn.progress = desk.question_progress();
                result?;
            }
            Source::Chat(input) => desk.send(input.entered())?,
            #[cfg(feature = "team")]
            Source::TimedChat(input, id, agent) => {
                anyhow::ensure!(
                    input.asks() && input.shares_focus(),
                    "计时仅用于附上工作的提问"
                );
                turn.check_cancel()?;
                anyhow::ensure!(
                    desk.conversation_warning().is_none(),
                    "本机会话档案暂不可用，未开始计时。请先核对并保存需要的内容。"
                );
                let _reservation = input.reserve(desk)?;
                team::timed_turn(desk, *id, agent, turn, input)?;
            }
            Source::Button(action) if self.transcript => desk.execute_recorded(action.clone())?,
            Source::Button(action) | Source::Switch(_, action) | Source::Form(action) => {
                desk.execute(action.clone())?
            }
        }
        Ok(true)
    }
}

impl Workbench {
    pub(super) fn check_receipt(
        &mut self,
        pending: Pending,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.offline.is_some() || self.shown.pending_write() != Some(pending) {
            return;
        }
        if self.checking != Some(pending) {
            self.checking = Some(pending);
            cx.notify();
            return;
        }
        self.dispatch(
            Submission::new(Source::DismissReceipt(pending), self.page),
            window,
            cx,
        );
    }

    pub(super) fn complete_selection(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Review {
            self.notice = Some("关闭审阅后可以修改工作。".into());
            cx.notify();
            return;
        }
        if self.form.is_some() || self.shown.confirm || self.offline.is_some() || !self.can_write()
        {
            return;
        }
        if self.confirm_before_completion(window, cx) {
            return;
        }
        if let Some(intent) = Submission::completion(&self.shown) {
            self.dispatch(intent, window, cx);
        }
    }

    pub(super) fn open_plan(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_none() && !self.sending && !self.shown.confirm {
            self.submit(Source::OpenPlan(id), w, cx);
        }
    }

    pub(super) fn submit_chat(
        &mut self,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.submit_chat_as(text, None, window, cx)
    }

    pub(super) fn submit_chat_as(
        &mut self,
        text: String,
        timed: Option<(Id, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        if self.agents.showing() {
            return;
        }
        if self.intercept_composer(&text, timed.is_some(), window, cx) {
            return;
        }
        if self.sending
            || text.trim().is_empty()
            || self.checking_vault_permission()
            || self.page != Page::Chat
            || self.settings.is_some()
            || self.offline.is_some()
        {
            return;
        }
        if self.chat_input_composing(cx) {
            return;
        }
        if self.chat_panels.cancel_timing() && timed.is_none() {
            self.error = Some("已退出计时确认，尚未发送。请重新选择普通发送或计时。".into());
            cx.notify();
            return;
        }
        if timed.is_some()
            && (!self.can_write() || self.shown.confirm || !self.shown.can_write_work())
        {
            self.error = Some("请先核对当前写入状态，再确认计时。".into());
            cx.notify();
            return;
        }
        let text = match self.message_with_materials(&text) {
            Ok(body) => body,
            Err(reason) => {
                self.error = Some(reason.into());
                cx.notify();
                return;
            }
        };
        let input = match self.chat_submission(&text) {
            Ok(input) => input,
            Err(error) => {
                self.error = Some(error);
                cx.notify();
                return;
            }
        };
        if self
            .draft
            .as_ref()
            .is_some_and(|draft| draft.stale(&self.shown, &input))
        {
            if input.shares_focus()
                && self.draft.as_ref().is_some_and(|d| {
                    d.focus != self.shown.focus
                        || d.agent != self.shown.agent_name()
                        || d.project.as_ref() != self.shown.agent_project()
                })
            {
                self.error = Some(DraftContext::REVIEW_FOCUS.into());
            } else {
                self.draft = Some(DraftContext::new(&self.shown));
                self.error = Some(
                    if input.asks() {
                        DraftContext::REVIEW_DESTINATION
                    } else {
                        DraftContext::REVIEW_OPERATION
                    }
                    .into(),
                );
            }
            cx.notify();
            return;
        }
        #[cfg(target_os = "linux")]
        let input = {
            let mut input = input;
            if let ComposerInput::Question { files, .. } = &mut input {
                *files = self.materials.files();
            }
            input
        };
        #[cfg(all(feature = "team", target_os = "linux"))]
        let input = {
            let mut input = input;
            if !self.agents.chat.is_empty() {
                let ComposerInput::Question { skills, .. } = &mut input else {
                    self.error = Some("已选技能仅能附在问题中。执行命令前请移除技能。".into());
                    cx.notify();
                    return;
                };
                *skills = self.agents.chat.clone();
            }
            input
        };
        if let Some((id, name)) = timed {
            #[cfg(feature = "team")]
            self.submit(Source::TimedChat(input, id, name), window, cx);
            #[cfg(not(feature = "team"))]
            let _ = (id, name);
        } else {
            self.submit(Source::Chat(input), window, cx);
        }
    }

    pub(super) fn submit(&mut self, source: Source, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "team")]
        if self.team_panel.editing()
            && self.team_panel.has_record_draft(cx)
            && source.changes_scope(&self.shown)
        {
            self.error = Some("原工作有执行编辑，请先保存或取消再切换范围。".into());
            cx.notify();
            return;
        }
        if self.routing_chat() {
            return;
        }
        if source.changes_scope(&self.shown) && self.has_background_turns() {
            self.error = Some("请先结束或核对后台会话，再切换工作范围。".into());
            cx.notify();
            return;
        }
        if self.has_other_chats()
            && matches!(&source, Source::Travel(_, to) if !to.changes_scope(&self.shown) && to.changes_chat(&self.shown))
        {
            self.error = Some("请从会话列表切换，以保留原会话和待核对结果。".into());
            cx.notify();
            return;
        }
        if self
            .last_turn
            .as_ref()
            .is_some_and(TurnReceipt::needs_check)
            && source.replaces_receipt(&self.shown)
            && !self.safe_return(&source)
        {
            self.error = Some(TurnReceipt::CHECK_FIRST.into());
            cx.notify();
            return;
        }
        if self.page == Page::Review
            && matches!(
                source,
                Source::Button(
                    DeskAction::Add(_)
                        | DeskAction::Day(_)
                        | DeskAction::Rename(_)
                        | DeskAction::Due(_)
                        | DeskAction::Schedule { .. }
                        | DeskAction::Unschedule
                )
            )
        {
            self.notice = Some("关闭审阅后可以修改工作。".into());
            cx.notify();
            return;
        }
        if self.form.is_some() && matches!(source, Source::Button(_)) {
            self.error = Some("请先保存当前编辑，或按 Esc 取消。".into());
            cx.notify();
            return;
        }
        // A resource question shares the selected Desk's cancellation and
        // approval channel. Never dispatch a second turn on it.
        if self.ai_search_busy() {
            self.error = Some("AI 搜索仍在处理。请等待本轮结束再操作。".into());
            cx.notify();
            return;
        }
        if self.route_chat(&source, window, cx) {
            return;
        }
        if self.sending || (source.is_edit() && !self.can_write()) {
            return;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if source.chat().is_some_and(ComposerInput::asks) {
            self.agents.chat.clear();
        }
        if source.navigate() {
            self.remember();
        }
        let mut submission = Submission::new(source, self.page);
        if submission.source.chat().is_some() && !self.materials.is_empty() {
            submission.original = Some(self.input.read(cx).value().to_string());
        }
        self.dispatch(submission, window, cx);
    }

    fn dispatch(&mut self, submission: Submission, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(submission.source, Source::VaultPermission(_)) {
            self.clear_vault_prompt();
        }
        self.chat_panels.cancel_timing();
        if !self.admit_composer(&submission, cx) {
            return;
        }
        self.sending = true;
        self.checking = None;
        self.error = None;
        self.notice = None;
        self.request(Some(submission), window, cx);
        cx.notify();
    }

    pub(super) fn after_submit(
        &mut self,
        sent: &Submission,
        desk: &Desk,
        feedback: Option<String>,
    ) -> Option<Page> {
        // Confirmation and recovery take precedence over all optimistic copy,
        // including a cursor that hasn't advanced yet on a failed refresh.
        if desk.write_status() != WriteStatus::Ready && sent.source.is_edit() {
            self.notice = None;
            return None;
        }
        if let Source::VaultPermission(command) = sent.source {
            self.show_vault_feedback(command, feedback);
            return None;
        }
        if let Source::Weekly(_, target, edits) = &sent.source {
            self.weekly.submitted(*target, edits);
            self.notice = Some(
                "已保存这个范围的草稿。采纳后截止日才会变化。其余范围可回到「我的一周」继续核对。"
                    .into(),
            );
            return Some(Page::Review);
        }
        if let Source::Resource(_, edit) = &sent.source {
            self.notice = if matches!(edit, ResourceEdit::Extract { .. }) {
                Some("已创建工作并关联原文，可以打开工作安排时间。".into())
            } else {
                desk.write_notice().map(str::to_owned)
            };
            return None;
        }
        if desk.drafting()
            && matches!(
                sent.source,
                Source::Segment(_)
                    | Source::Button(
                        DeskAction::Schedule { .. }
                            | DeskAction::Unschedule
                            | DeskAction::Due(_)
                            | DeskAction::Rename(_)
                    )
                    | Source::Form(
                        DeskAction::Schedule { .. }
                            | DeskAction::Unschedule
                            | DeskAction::Due(_)
                            | DeskAction::Rename(_)
                    )
            )
        {
            self.notice = Some("共享草案已保存，采纳后才会更改工作。".into());
            return Some(Page::Review);
        }
        if let Source::Segment(edit) = &sent.source {
            self.notice = desk.write_notice().map(str::to_owned);
            self.panels.segment_focus = edit.to.map(|b| (edit.item, b));
            if let Some(block) = edit.to {
                self.reveal_saved_slot(block, desk.view.date, desk.zone);
            }
            return None;
        }
        if matches!(sent.source, Source::DismissReceipt(_) | Source::Complete(_)) {
            self.notice = desk.write_notice().map(str::to_owned);
            if matches!(sent.source, Source::Complete(_))
                && let Some(title) = self.shown.focus_title()
                && let Some(message) = self.notice.as_deref()
            {
                self.notice = Some(format!("{title}  ·  {message}"));
            }
            return None;
        }
        let action = match &sent.source {
            #[cfg(all(feature = "team", target_os = "linux"))]
            Source::Background(action) => {
                self.nav.clear_marks();
                self.notice = Some(action.message());
                return None;
            }
            #[cfg(feature = "team")]
            Source::Assign(..) | Source::Runs(_) | Source::Agents(_) => {
                if matches!(sent.source, Source::Assign(..) | Source::Runs(_)) {
                    self.team_panel.clear_editor();
                }
                self.notice = Some(match &sent.source {
                    Source::Agents(ids) => {
                        self.nav.clear_marks();
                        format!("已记录 {} 项实际执行，请在工作详情核对结果。", ids.len())
                    }
                    Source::Assign(..) => "已更新分工，工作归属和时间不变。".into(),
                    Source::Runs(updates)
                        if matches!(
                            updates.as_slice(),
                            [mcbtodo_client::desk::RunUpdate::Deliver { .. }]
                        ) =>
                    {
                        "已共享核对后的摘要。计时保持不变，等待复核。".into()
                    }
                    Source::Runs(updates)
                        if matches!(
                            updates.as_slice(),
                            [mcbtodo_client::desk::RunUpdate::Receive { .. }]
                        ) =>
                    {
                        "已补记收件。未重新派发，未共享原文。".into()
                    }
                    _ => "执行记录已更新。".into(),
                });
                return None;
            }
            Source::Button(DeskAction::Agent(_)) => {
                self.notice = None;
                return None;
            }
            Source::Home => {
                self.room.show_home();
                self.panels.journal_work = None;
                return Some(Page::Scopes);
            }
            Source::Slots(..) | Source::Shift(..) => {
                self.nav.clear_marks();
                self.notice = Some("请核对顺序与时间，可逐项调整或取消选择。".into());
                return Some(Page::Review);
            }
            Source::OpenPlan(_) => return Some(Page::Review),
            Source::Switch(page, _) => return Some(*page),
            Source::Button(action) | Source::Form(action) => action,
            _ => return None,
        };
        self.notice = feedback;
        if !matches!(self.page, Page::Board | Page::Review | Page::Scopes)
            && !matches!(action, DeskAction::Undo | DeskAction::Redo)
        {
            return None;
        }
        use DeskAction::*;
        match action {
            Add(_) => {
                self.nav.calendar_details = navigation::CalendarDetails::Work;
                self.nav.clear_marks();
                self.nav.filter = Filter::All;
                self.nav.query.clear();
                self.nav.hide_details = false;
                self.notice = Some(
                    if self.page == Page::Scopes {
                        self.panels.journal_work = desk.focus;
                        "已创建，可以在详情里安排时间。"
                    } else {
                        "已创建，在工作详情中点「排期」安排时间。"
                    }
                    .into(),
                );
            }
            Confirm => {
                // Recover the accepted rows in plan order. Never select skipped,
                // vanished or off-screen items just because their row numbers match.
                self.nav.clear_marks();
                if let Some(plan) = &desk.plan
                    && (plan.status == PlanStatus::Undone
                        || self.shown.pending_redo() == Some(false))
                    && self.nav.mode == Mode::Items
                    && desk.can_write_work()
                {
                    let rows = self.nav.rows(desk);
                    let visible: std::collections::HashSet<_> = self
                        .nav
                        .indices(desk)
                        .into_iter()
                        .filter_map(|i| rows[i].item.status.is_active().then_some(rows[i].item.id))
                        .collect();
                    for row in &plan.rows {
                        if row.selected
                            && visible.contains(&row.id)
                            && !self.nav.marked.contains(&row.id)
                        {
                            self.nav.marked.push(row.id);
                        }
                    }
                    self.nav.multi = self.nav.marked.len() > 1;
                    if !self.nav.multi {
                        self.nav.marked.clear();
                    }
                }
                let undone = desk
                    .plan
                    .as_ref()
                    .is_some_and(|p| p.status == PlanStatus::Undone);
                self.notice = Some(if let Some(redo) = self.shown.pending_redo() {
                    if redo {
                        "已重做。".into()
                    } else {
                        "已撤销。".into()
                    }
                } else if undone {
                    "已撤回，工作台已更新。".into()
                } else {
                    "已提交。按 U 预览整批撤回。".into()
                });
                return Some(Page::Board);
            }
            Review if desk.confirm => {
                self.notice = None;
                return Some(Page::Review);
            }
            Day(_) => self.notice = None,
            Undo if desk.confirm
                && desk
                    .plan
                    .as_ref()
                    .is_some_and(|p| p.status == PlanStatus::Applied) =>
            {
                self.notice = Some("请核对整批撤回后的安排。".into());
                return Some(Page::Review);
            }
            Undo | Redo if !desk.confirm => {
                let is_redo = *action == Redo;
                let name = if is_redo {
                    self.shown.redo_label()
                } else {
                    self.shown.undo_label()
                };
                if let Some(name) = name {
                    self.notice = Some(format!(
                        "{} · {name}",
                        if is_redo { "已重做" } else { "已撤销" }
                    ));
                }
            }
            NewPlan if self.page == Page::Review => {
                self.notice = None;
                return Some(Page::Chat);
            }
            Plan(_) | Toggle(_) if self.page == Page::Review => self.notice = None,
            Redo if desk.confirm => {
                self.notice = Some("请核对重做后的安排。".into());
                return Some(Page::Review);
            }
            Rename(_) | Due(_) | Schedule { .. } | Unschedule | Undo if desk.confirm => {
                self.notice = desk
                    .plan
                    .as_ref()
                    .is_none_or(|p| p.conflicts.is_empty())
                    .then(|| "请核对撤销后的变化。".into());
                return Some(Page::Review);
            }
            Rename(_) | Due(_) | Schedule { .. } | Unschedule
                if desk.plan.as_ref().is_some_and(|p| {
                    p.status == PlanStatus::Draft
                        && self.shown.plan.as_ref().map(|x| x.id) != Some(p.id)
                }) =>
            {
                return Some(Page::Review);
            }
            Rename(_) | Due(_) | Schedule { .. } | Unschedule
                if desk.view.cursor == self.shown.view.cursor =>
            {
                self.notice = Some("内容没有变化".into());
            }
            Schedule { .. } => {
                if let Some(block) = desk
                    .view
                    .rows
                    .iter()
                    .find(|r| Some(r.item.id) == self.shown.focus)
                    .and_then(|r| r.item.block)
                {
                    let start = block.start.with_timezone(&desk.zone);
                    if matches!(sent.source, Source::Form(_))
                        && self.page == Page::Board
                        && self.nav.mode == Mode::Week
                        && desk.view.date == start.date_naive()
                    {
                        self.reveal_saved_slot(block, desk.view.date, desk.zone);
                    }
                    self.notice = Some(format!("已安排在 {}", start.format("%m 月 %d 日 %H:%M")));
                }
            }
            Rename(_) | Due(_) | Unschedule => {
                self.notice = Some(
                    match action {
                        Rename(_) => "已更新标题",
                        Due(Some(_)) => "已设置截止日期",
                        Due(None) => "已清除截止日期",
                        Unschedule => "已取消排期",
                        _ => "已保存",
                    }
                    .into(),
                );
            }
            Set { .. } | SetSchedule { .. } | SetDue { .. } => {
                self.notice = Some("草案已保存。确认提交后工作台才会更新。".into());
                return Some(Page::Review);
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_input_warning_takes_precedence_over_an_ordinary_reply() {
        let mut last = TurnReceipt {
            id: Id::new_v4(),
            delivered: true,
            state: TurnState {
                progress: QuestionProgress::Received,
                ..Default::default()
            },
            only_here: false,
            plan_unknown: false,
            copy_text: None,
            prompt: None,
        };
        assert!(last.visible_with_feedback(false));
        assert!(!last.visible_with_feedback(true));
        last.only_here = true;
        assert!(last.visible_with_feedback(true));
        last.only_here = false;
        last.state.progress = QuestionProgress::Unknown;
        assert!(last.visible_with_feedback(true));
        last.state.progress = QuestionProgress::NotSent;
        assert!(last.visible_with_feedback(true));
        last.state.progress = QuestionProgress::Received;
        last.delivered = false;
        assert!(last.visible_with_feedback(true));
    }

    #[test]
    fn removing_a_changed_draft_only_clears_its_own_warning() {
        for hint in [
            DraftContext::REVIEW_DESTINATION,
            DraftContext::REVIEW_FOCUS,
            DraftContext::REVIEW_OPERATION,
        ] {
            let mut warning = Some(hint.to_owned());
            DraftContext::dismiss_hint(&mut warning);
            assert!(warning.is_none());
        }
        let mut other = Some("请核对交付回执".to_owned());
        DraftContext::dismiss_hint(&mut other);
        assert_eq!(other.as_deref(), Some("请核对交付回执"));
    }

    #[test]
    fn unresolved_receipts_survive_new_questions_and_navigation_until_checked() {
        let desk = crate::desk::tests::desk();
        let mut receipt = TurnReceipt {
            id: Id::new_v4(),
            delivered: false,
            state: TurnState::default(),
            only_here: true,
            plan_unknown: false,
            copy_text: None,
            prompt: None,
        };
        assert!(receipt.needs_check());
        receipt.only_here = false;
        receipt.plan_unknown = true;
        assert!(receipt.needs_check());
        receipt.plan_unknown = false;
        assert!(!receipt.needs_check());
        let cmd = |s: &str| Source::Chat(ComposerInput::Text(s.into()));
        for command in [
            "/ask question",
            "  /chat-new hello",
            "/switch 1",
            "/scope another",
        ] {
            assert!(cmd(command).replaces_receipt(&desk));
        }
        assert!(!cmd("/today").replaces_receipt(&desk));
        assert!(!cmd("/plan").replaces_receipt(&desk));
        assert!(Source::Switch(Page::Board, DeskAction::Scope(Id::new_v4())).changes_scope(&desk));
        assert!(!Source::Switch(Page::Board, DeskAction::Day(None)).changes_scope(&desk));
    }

    #[test]
    fn typed_navigation_uses_the_sdk_command_boundary_and_requires_a_destination() {
        let navigate = |s: &str| Source::Chat(ComposerInput::Text(s.into())).navigate();
        for (command, arg) in [
            ("/day", "today"),
            ("/plan", "2"),
            ("/scope", "考研 计划"),
            ("/focus", "期末复习"),
        ] {
            for space in [" ", "  ", "\t", "\n", "　"] {
                assert!(navigate(&format!("  {command}{space}{arg}")));
                assert!(!navigate(&format!("{command}{space}")));
            }
            assert!(!navigate(&format!("{command}x {arg}")));
            assert!(!navigate(&format!("/ask {command} {arg}")));
        }
        assert!(navigate("/chat-new"));
        assert!(navigate("/switch 2"));
        assert!(navigate("/fork end"));
    }

    #[test]
    fn receipt_copy_never_grabs_the_previous_answer() {
        let message = |user, text: &str| Message {
            user,
            text: text.into(),
            actor: None,
            model: None,
            plan: None,
            tools: vec![],
        };
        let mut desk = crate::desk::tests::desk();
        let prompt = "/ask same";
        desk.messages = vec![message(true, prompt), message(false, "previous")];
        // The previous answer remains visible, but the new worker has no
        // verified reply. The old transcript is never a substitute.
        desk.reset_turn_progress();
        assert_eq!(TurnReceipt::copy_for(prompt, desk.question_reply()), None);
        let mut second = message(false, "answer B");
        second.tools.push(mcbtodo_client::desk::Tool {
            id: "tool-two".into(),
            name: "read".into(),
            status: "done".into(),
            detail: "private-canary".into(),
        });
        let mut receipt = TurnReceipt {
            id: Id::new_v4(),
            delivered: false,
            state: TurnState {
                progress: QuestionProgress::Received,
                ..Default::default()
            },
            only_here: false,
            plan_unknown: true,
            copy_text: TurnReceipt::copy_for(prompt, Some(&second)),
            prompt: None,
        };
        assert_eq!(receipt.copy_at(receipt.id, false), Some("same\n\nanswer B"));
        assert_eq!(receipt.copy_at(Id::new_v4(), false), None);
        assert_eq!(receipt.copy_at(receipt.id, true), None);
        receipt.state.progress = QuestionProgress::Unknown;
        assert_eq!(receipt.copy_at(receipt.id, false), None);
        assert_eq!(
            TurnReceipt::copy_for(prompt, Some(&message(true, "secret"))),
            None
        );
    }

    #[test]
    fn a_reservation_rejects_the_same_chat_and_releases_on_drop() {
        let desk = crate::desk::tests::desk();
        let mut other = desk.clone();
        other.scope = Id::new_v4();
        let guard = Reservation::acquire(&desk).unwrap();
        assert!(Reservation::acquire(&desk.clone()).is_err());
        assert!(Reservation::acquire(&other).is_ok());
        drop(guard);
        assert!(Reservation::acquire(&desk).is_ok());
    }

    #[test]
    fn cancellation_before_dispatch_and_a_lost_draft_receipt_are_distinct() {
        use mcbtodo_client::desk::QuestionProgress;
        let mut turn = TurnState::default();
        turn.cancel.store(true, Ordering::Release);
        assert!(turn.check_cancel().is_err());
        assert!(turn.can_recover(false));
        assert!(!turn.can_recover(true));
        for progress in [QuestionProgress::Unknown, QuestionProgress::Received] {
            turn.progress = progress;
            assert!(!turn.can_recover(false));
            assert!(!turn.can_recover(true));
        }
    }

    #[test]
    fn slash_questions_and_controls_keep_the_exact_sharing_decision() {
        for (line, expected, attach) in [
            ("/ask --focus 核对 主旨", "核对 主旨", true),
            ("/ask  只问 --focus", "只问 --focus", false),
            ("/ask\t--focus\t标题", "标题", true),
        ] {
            let input = ComposerInput::Text(line.into());
            assert!(
                matches!(input.ask_action(), DeskAction::Ask { prompt, focus }
                if prompt == expected && focus == attach)
            );
        }
    }

    #[test]
    fn pending_writes_block_plan_changes_but_leave_read_only_navigation_available() {
        assert!(Source::Shift(vec![], 1).is_edit());
        assert!(Source::Button(DeskAction::Toggle(0)).is_edit());
        assert!(Source::Form(DeskAction::SetDue { row: 0, date: None }).is_edit());
        assert!(!Source::OpenPlan(Id::new_v4()).is_edit());
        assert!(!Source::Button(DeskAction::Day(None)).is_edit());
    }

    #[test]
    fn control_transcripts_depend_on_the_action_and_page_never_the_display_label() {
        let recorded = |page, action| Submission::new(Source::Button(action), page).transcript;
        assert!(recorded(Page::Chat, DeskAction::Today));
        assert!(recorded(
            Page::Chat,
            DeskAction::ChatTitle("/agent local".into())
        ));
        assert!(!recorded(Page::Board, DeskAction::Review));
        assert!(!recorded(Page::Chat, DeskAction::Undo));
        assert!(!recorded(Page::Chat, DeskAction::Day(None)));
        assert!(!recorded(
            Page::Chat,
            DeskAction::Agent(AgentSelection::Select("local".into()))
        ));
        assert!(
            !Submission::new(
                Source::Form(DeskAction::Rename("/ask why".into())),
                Page::Chat
            )
            .transcript
        );
    }
}

#[test]
fn permission_menu_keeps_a_full_transcript_intact_even_on_an_older_sdk() {
    let mut desk = super::tests::desk();
    desk.messages = (0..100)
        .map(|i| Message {
            user: true,
            text: format!("草稿 {i}"),
            actor: None,
            model: None,
            plan: None,
            tools: vec![],
        })
        .collect();
    let existing = desk.messages.clone();
    for command in ["/agent-root", "/agent-cli"] {
        let typed = Submission::new(
            Source::Chat(ComposerInput::Text(command.into())),
            Page::Chat,
        );
        assert!(typed.transcript);
        let button = Submission::new(Source::VaultPermission(command), Page::Chat);
        assert!(!button.transcript);
        // Published SDKs can reject the newer command. Either way, a click
        // consumes no chat history slot, and only a successful call has a reply.
        let result = button.apply(&mut desk);
        assert_eq!(result.is_ok(), desk.take_feedback().is_some());
        assert_eq!(desk.messages, existing);
    }
}
