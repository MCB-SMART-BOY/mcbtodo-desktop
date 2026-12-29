//! Waiting messages never enter the ordinary editor unless explicitly withdrawn.
//! Each send needs a click, either now or explicitly after one successful reply.
use super::*;
use crate::desk::ui::materials::Recipient;
use history::Snapshot;
use queue::{Stage, ordinary};
use state::{Key, Route};

impl Workbench {
    pub(super) fn unadorned(&self) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if !self.agents.chat.is_empty() {
            return false;
        }
        self.chat_share.is_none()
            && self.materials.is_empty()
            && !self.materials.open
            && self.message_with_materials("检查").is_ok()
    }

    pub(in crate::desk::ui::chat) fn route_label(&self) -> String {
        let mut label = agent_label(self.shown.agent_name()).to_owned();
        if let Some((model, _)) = self.shown.active_model() {
            label.push_str(" · ");
            label.push_str(model);
        }
        if let Some(project) = self.shown.agent_project() {
            label.push_str(" · ");
            label.push_str(&project.path().display().to_string());
        }
        label
    }

    fn current_route(&self, cx: &App) -> Route {
        Route {
            recipient: Recipient::current(&self.shown),
            label: self.route_label(),
            seal: self.queue_seal(cx),
        }
    }

    pub(super) fn can_take_input(&self, cx: &App) -> bool {
        self.page == Page::Chat
            && self.settings.is_none()
            && self.offline.is_none()
            && !self.read_denied
            && !self.checking_vault_permission()
            && !self.chat_input_composing(cx)
            && self.model_picker.is_none()
    }

    pub(in crate::desk) fn intercept_composer(
        &mut self,
        line: &str,
        timed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_take_input(cx) || self.parked() || self.chat_drawer(w).is_some() {
            return true;
        }
        #[cfg(mcb_chat_history)]
        if self.shown.agent_questions().is_some() {
            self.error = Some("请先回答或跳过当前追问，草稿已保留。".into());
            cx.notify();
            return true;
        }
        let aside = line.split_whitespace().next() == Some("/btw");
        #[cfg(mcb_chat_history)]
        if line.split_whitespace().next() == Some("/earlier") {
            if !timed
                && self.input.read(cx).value().as_str() == line
                && self.chat_panels.composer.accepting.is_none()
            {
                self.earlier_command(line, w, cx);
            }
            return true;
        }
        if line.trim() == "/compact"
            && self.input.read(cx).value().as_str() == line
            && !self.sending
            && !timed
            && self.chat_panels.composer.accepting.is_none()
        {
            self.compact_command(w, cx);
            return true;
        }
        if timed && aside {
            self.error = Some("旁问不附工作，也不能启动计时。".into());
            cx.notify();
            return true;
        }
        if timed || self.chat_panels.composer.accepting.is_some() {
            return false;
        }
        if aside && self.chat_panels.cancel_timing() {
            self.error = Some("已退出计时确认，尚未发送。请核对问题。".into());
            cx.notify();
            return true;
        }
        if !aside && self.live.is_none() {
            if line.trim_start().starts_with('/') && line.lines().any(|s| s.starts_with("> ")) {
                self.error = Some("引用只能附在普通消息里，请先移除引用。".into());
                cx.notify();
                return true;
            }
            return false;
        }
        if self.input.read(cx).value().as_str() != line || line.trim().is_empty() {
            return true;
        }
        let result = if !self.unadorned() {
            Err("请先核对并移除材料、工作或技能。当前草稿未发出。")
        } else if aside {
            let text = line
                .trim_start()
                .strip_prefix("/btw")
                .unwrap_or_default()
                .trim();
            if ordinary(text).is_err()
                || self.shown.agent_approval().is_some()
                || self.shown.confirm
            {
                Err("请先处理待确认的请求，再用 /btw 加一段普通问题。")
            } else {
                self.ask_aside(text.to_owned(), w, cx);
                return true;
            }
        } else {
            self.enqueue_text(line, w, cx)
        };
        if let Err(reason) = result {
            self.error = Some(reason.into());
        }
        cx.notify();
        true
    }

    fn enqueue_text(
        &mut self,
        line: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if self.shown.agent_name() == "local" {
            return Err("本机记录不进入待发列表。");
        }
        let route = self.current_route(cx);
        self.writing_mut().waiting.push(line.to_owned(), route)?;
        self.input.update(cx, |s, cx| {
            s.set_value("", w, cx);
            s.focus(w, cx);
        });
        self.input_version = self.input_version.wrapping_add(1);
        self.flush_checkpoint(cx);
        self.draft = None;
        self.chat_panels.cancel_timing();
        self.writing_mut().history.reset();
        self.error = None;
        Ok(())
    }

    pub(super) fn safe_for_entry(&self, route: &Route, cx: &App) -> bool {
        self.can_take_input(cx)
            && !self.sending
            && self.live.is_none()
            && self.queued.is_none()
            && self.unadorned()
            && self.shown.write_status() == WriteStatus::Ready
            && !self.shown.confirm
            && self.shown.agent_approval().is_none()
            && !self
                .last_turn
                .as_ref()
                .is_some_and(TurnReceipt::needs_check)
            && self.shown.agent_name() != "local"
            && !self.ai_search_busy()
            && route.recipient == Recipient::current(&self.shown)
            && route
                .seal
                .as_ref()
                .is_some_and(|s| self.can_continue_queue(s, cx))
    }

    // The queue accepts no attachments and never borrows a draft's approval.
    pub(super) fn send_entry(
        &mut self,
        key: Key,
        id: u64,
        text: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key != Key::of(&self.shown) || !self.can_take_input(cx) {
            return;
        }
        let Some(thread) = self.writing() else { return };
        let Some(entry) = thread.waiting.find(id) else {
            return;
        };
        if entry.stage != Stage::Waiting
            || !thread.edit.as_ref().is_some_and(|edit| {
                edit.id == id
                    && !edit.field.read(cx).is_composing()
                    && edit.field.read(cx).value().as_str() == text
            })
        {
            return;
        }
        if !self.safe_for_entry(&entry.route, cx) {
            self.error =
                Some("接收方、授权或执行状态已变化。消息仍在待发列表，请重新核对。".into());
            cx.notify();
            return;
        }
        if let Err(reason) = self.writing_mut().waiting.save(id, text.clone()) {
            self.error = Some(reason.into());
            cx.notify();
            return;
        }
        self.launch_entry(id, text, w, cx);
    }

    fn launch_entry(&mut self, id: u64, text: String, w: &mut Window, cx: &mut Context<Self>) {
        // A queued question already has its own validated seal. Never rewrite
        // the independent draft's observed recipient or its stale warning.
        let draft = self.draft.take();
        self.chat_panels.composer.accepting = Some(id);
        self.submit_chat_as(text.clone(), None, w, cx);
        self.chat_panels.composer.accepting = None;
        self.draft = draft;
        let token = self.running_turn();
        // safe_for_entry required an empty deferred slot, and GPUI hasn't
        // yielded since. A matching slot can only be this unstarted send.
        if token.is_none()
            && self
                .queued
                .as_ref()
                .and_then(|s| s.source.chat())
                .is_some_and(|input| input.entered() == text)
        {
            self.queued = None;
            self.sending = false;
            self.writing_mut().waiting.defer_to_user(id);
            self.notice = Some("工作区正在刷新。消息仍在待发列表，请稍后手动发送。".into());
            cx.notify();
            return;
        }
        let thread = self.writing_mut();
        if thread
            .waiting
            .find(id)
            .is_some_and(|r| r.stage == Stage::Accepted(None))
        {
            thread.waiting.started(id, token);
            thread.edit = None;
            thread.expanded = false;
            if token.is_some() {
                let from = Recipient::current(&self.shown);
                let visible = self.input.read(cx).value();
                let thread = self.writing_mut();
                if thread.recalled_from.as_ref() == Some(&from) {
                    let cursor = text.len();
                    thread.history.record_queued(Snapshot::caret(text, cursor));
                } else if !thread.history.browsing(&visible) {
                    self.remember_input(&text, text.len());
                }
            }
            self.input.update(cx, |s, cx| s.focus(w, cx));
        }
        cx.notify();
    }

    pub(super) fn review_route(&mut self, key: Key, id: u64, cx: &mut Context<Self>) {
        if key != Key::of(&self.shown) || self.sending || !self.can_take_input(cx) {
            return;
        }
        let route = self.current_route(cx);
        if !self.safe_for_entry(&route, cx) {
            self.error = Some("请先核对当前连接、接收方和授权。原消息仍在待发列表。".into());
        } else if let Some(r) = self
            .writing_mut()
            .waiting
            .rows
            .iter_mut()
            .find(|r| r.id == id && r.stage == Stage::Waiting)
        {
            r.route = route;
            self.error = None;
        }
        cx.notify();
    }

    pub(in crate::desk) fn admit_composer(
        &mut self,
        sent: &Submission,
        cx: &mut Context<Self>,
    ) -> bool {
        self.submitted_version = self
            .chat_panels
            .composer
            .accepting
            .is_none()
            .then_some(self.input_version);
        let Some(input) = sent.source.chat() else {
            return true;
        };
        let from_queue = self.chat_panels.composer.accepting;
        if let Some(id) = from_queue {
            let waiting = &mut self.writing_mut().waiting;
            if !waiting
                .find(id)
                .is_some_and(|entry| entry.text == input.entered())
                || !waiting.admit(id)
            {
                return false;
            }
            // The adjacent editor belongs to the next draft, even if its bytes match.
            return true;
        }
        let line = sent.original.as_deref().unwrap_or_else(|| input.entered());
        self.chat_panels.feedback.draft_admitted();
        // Never import expanded materials or implicit disclosures.
        if !input.shares_focus() {
            self.remember_input(line, self.input.read(cx).cursor().min(line.len()));
        }
        true
    }

    fn remember_input(&mut self, line: &str, cursor: usize) {
        let recipient = Recipient::current(&self.shown);
        let thread = self.writing_mut();
        if thread.recalled_from.as_ref() != Some(&recipient) {
            thread.history = Default::default();
            thread.recalled_from = Some(recipient);
        }
        thread.history.record(Snapshot::caret(line.into(), cursor));
    }

    pub(in crate::desk) fn disarm_continuation(&mut self) {
        if let Some(t) = self
            .chat_panels
            .composer
            .threads
            .get_mut(&Key::of(&self.shown))
        {
            t.waiting.disarm();
        }
    }

    pub(in crate::desk) fn on_turn_settled(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((turn, normal)) = self.finished_turn()
            && let Some(thread) = self
                .chat_panels
                .composer
                .threads
                .get_mut(&Key::of(&self.shown))
        {
            thread.waiting.settle(turn, normal);
            let once = thread.waiting.armed().is_some();
            let next = thread.waiting.continuation(turn, normal);
            if once {
                #[cfg(mcb_chat_history)]
                let next = next.filter(|_| {
                    !self
                        .shown
                        .agent_turn_info()
                        .is_some_and(|t| t.metrics.rerouted)
                });
                let target = next
                    .and_then(|id| self.writing()?.waiting.find(id))
                    .filter(|e| {
                        self.safe_for_entry(&e.route, cx)
                            && self.chat_drawer(w).is_none()
                            && !self.parked()
                            && self.writing().is_some_and(|t| t.edit.is_none())
                            && !self.shown.drafting()
                            && self.shown.conversation_warning().is_none()
                            && ordinary(&e.text).is_ok()
                    })
                    .map(|e| (e.id, e.text.clone()));
                if let Some((id, text)) = target {
                    self.launch_entry(id, text, w, cx);
                } else {
                    self.notice = Some(
                        "本轮未正常结束或发送条件已变。下一条仍在待发列表，请手动核对。".into(),
                    );
                }
            }
            cx.notify();
        }
    }
}
