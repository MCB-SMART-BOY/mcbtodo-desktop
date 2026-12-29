//! Waiting messages never enter the ordinary editor unless explicitly withdrawn.
//! Only a click on a reviewed, current entry can send one question via submit_chat_as.
use super::*;
use crate::desk::ui::materials::Recipient;
use history::Snapshot;
use queue::{Stage, ordinary};
use state::{Key, Route};

impl Workbench {
    fn unadorned(&self) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if !self.agents.chat.is_empty() {
            return false;
        }
        self.chat_share.is_none()
            && self.materials.is_empty()
            && !self.materials.open
            && self.message_with_materials("检查").is_ok()
    }

    pub(super) fn route_label(&self) -> String {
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
            && !self.input.read(cx).is_composing()
            && self.model_picker.is_none()
    }

    pub(in crate::desk) fn intercept_composer(
        &mut self,
        line: &str,
        timed: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if timed || self.chat_panels.composer.accepting.is_some() {
            return false;
        }
        let aside = line.split_whitespace().next() == Some("/btw");
        if !self.can_take_input(cx) {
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
            let text = line.trim_start().trim_start_matches("/btw").trim();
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
        self.chat_panels.composer.accepting = Some(id);
        self.submit_chat_as(text, None, w, cx);
        self.chat_panels.composer.accepting = None;
        let token = self.running_turn();
        let thread = self.writing_mut();
        if thread
            .waiting
            .find(id)
            .is_some_and(|r| r.stage == Stage::Accepted(None))
        {
            thread.waiting.started(id, token);
            thread.edit = None;
            thread.expanded = false;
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
            self.input_version = self.input_version.wrapping_add(1);
        }
        let line = sent.original.as_deref().unwrap_or_else(|| input.entered());
        let cursor = if from_queue.is_some() {
            line.len()
        } else {
            self.input.read(cx).cursor().min(line.len())
        };
        self.writing_mut()
            .history
            .record(Snapshot::caret(line.into(), cursor));
        true
    }

    pub(in crate::desk) fn on_turn_settled(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((turn, normal)) = self.finished_turn()
            && let Some(thread) = self
                .chat_panels
                .composer
                .threads
                .get_mut(&Key::of(&self.shown))
        {
            thread.waiting.settle(turn, normal);
            cx.notify();
        }
    }
}
