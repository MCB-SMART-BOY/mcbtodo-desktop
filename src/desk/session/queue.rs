//! The composer stores an intent, never an executable command. A different
//! recipient, context, program, permission revision or reconnect requires
//! review. Dispatch still goes through the normal SDK and its live checks.
use super::*;
use mcbtodo_client::desk::AgentProgram;

#[derive(Clone)]
pub(in crate::desk) struct QueueSeal {
    chat: Id,
    context: DraftContext,
    program: AgentProgram,
    access: [bool; 4],
    generation: u64,
    selection: Option<Id>,
    // Retain the SDK's opaque device rule revision without reading private
    // files ourselves. Arc shares the already visible immutable snapshot.
    shown: Arc<Desk>,
}

impl QueueSeal {
    fn permits(&self, desk: &Desk, generation: u64) -> bool {
        let access = desk.agent_access();
        self.chat == desk.conversation_id()
            && self.generation == generation
            && self.context == DraftContext::new(desk)
            && self.access == [access.send, access.focus, access.draft, access.tools]
    }
}

impl Workbench {
    pub(in crate::desk) fn plain_question(&self, cx: &App) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if !self.agents.chat.is_empty() {
            return false;
        }
        !self.read_denied
            && !self.routing_chat()
            && self.offline.is_none()
            && !self.reconnect
            && !self.ai_search_busy()
            && !self.input.read(cx).is_composing()
            && self.materials.is_empty()
            && self.chat_share.is_none()
            && self.queued.is_none()
            && self.shown.write_status() == WriteStatus::Ready
            && !self.shown.confirm
            && self.shown.agent_name() != "local"
            && self.shown.agent_access().send
            && self.last_turn.as_ref().is_none_or(|r| !r.needs_check())
    }

    pub(in crate::desk) fn queue_seal(&self, cx: &App) -> Option<QueueSeal> {
        if !self.plain_question(cx) || self.shown.conversation_warning().is_some() {
            return None;
        }
        let desk = &self.shown;
        desk.validate_active_service().ok()?;
        let access = desk.agent_access();
        let program = desk
            .agent_programs()
            .ok()?
            .into_iter()
            .find(|p| p.name == desk.agent_name() && p.protocol != "tui")?;
        Some(QueueSeal {
            chat: desk.conversation_id(),
            context: DraftContext::new(desk),
            program,
            access: [access.send, access.focus, access.draft, access.tools],
            generation: self.turns.generation,
            selection: self.turns.selection.get(&desk.conversation_id()).copied(),
            shown: Arc::clone(desk),
        })
    }

    pub(in crate::desk) fn can_continue_queue(&self, seal: &QueueSeal, cx: &App) -> bool {
        !self.sending
            && self.live.is_none()
            && self.plain_question(cx)
            && seal.permits(&self.shown, self.turns.generation)
            && seal.selection == self.turns.selection.get(&seal.chat).copied()
            && !seal.shown.as_ref().clone().refresh_agent_access()
            && self.shown.validate_active_service().is_ok()
            && self
                .shown
                .agent_programs()
                .is_ok_and(|items| items.contains(&seal.program))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn context_covers_generation_chat_focus_identity_scope_board_and_permissions() {
        let a = test_desk();
        let access = a.agent_access();
        let mut seal = QueueSeal {
            chat: a.conversation_id(),
            context: DraftContext::new(&a),
            program: AgentProgram {
                name: "mock".into(),
                protocol: "text".into(),
                program: "/unused".into(),
            },
            access: [access.send, access.focus, access.draft, access.tools],
            generation: 1,
            selection: None,
            shown: Arc::new(a.clone()),
        };
        assert!(seal.permits(&a, 1));
        assert!(!seal.permits(&a, 2));
        assert!(!seal.permits(&a.independent_view(), 1));
        let mut changed = a.clone();
        changed.focus = Some(Id::new_v4());
        assert!(!seal.permits(&changed, 1));
        let mut changed = a.clone();
        changed.scope = Id::new_v4();
        assert!(!seal.permits(&changed, 1));
        let mut changed = a.clone();
        Arc::make_mut(&mut changed.view).cursor.root = Id::new_v4();
        assert!(!seal.permits(&changed, 1));
        let mut changed = a.clone();
        Arc::make_mut(&mut changed.view).cursor.seq += 1;
        assert!(!seal.permits(&changed, 1));
        seal.access[3] = !seal.access[3];
        assert!(!seal.permits(&a, 1));
    }
}
