//! Single-round subscriptions adapted from e-agent b5b6c93,
//! crates/e-server/src/shared_session/actor/tasks/watches.rs (MIT option,
//! Copyright (c) 2026 Koiro(gloridifice), see THIRD-PARTY-NOTICES.md).
//! In this window a settled SDK receipt is the terminal event. A watch
//! owns only identifiers and a status, never another tab's chat or tools.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desk) struct Ticket {
    pub(in crate::desk) home: Id,
    pub(in crate::desk) source: Id,
    pub(in crate::desk) turn: Id,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desk) enum Stage {
    Waiting,
    Reply,
    Returned,
    Stopped,
    Check,
}

#[derive(Default)]
pub(in crate::desk) struct Book(HashMap<Id, (Ticket, Stage)>);
impl Book {
    pub(in crate::desk::session) fn retire(&mut self, chat: Id) {
        self.0
            .retain(|_, (t, _)| t.home != chat && t.source != chat);
    }
    fn arm(&mut self, t: Ticket) -> bool {
        if t.home == t.source || self.0.len() >= MAX_ACTORS || self.0.contains_key(&t.home) {
            return false;
        }
        self.0.insert(t.home, (t, Stage::Waiting));
        true
    }
    pub(in crate::desk) fn get(&self, home: Id) -> Option<(Ticket, Stage)> {
        self.0.get(&home).copied()
    }
    pub(in crate::desk) fn drop_ticket(&mut self, t: Ticket) -> bool {
        if self.get(t.home).is_some_and(|(k, _)| k == t) {
            self.0.remove(&t.home);
            return true;
        }
        false
    }
    // Called on both foreground and parked completions. This runs before
    // any following turn can replace a receipt, independent of rendering.
    fn finish(&mut self, chat: Id, turn: Id, outcome: Stage) {
        for (ticket, stage) in self.0.values_mut() {
            if *stage == Stage::Waiting && ticket.source == chat && ticket.turn == turn {
                *stage = outcome;
            }
        }
    }
    pub(in crate::desk::session) fn settle(&mut self, chat: Id, r: &TurnReceipt) {
        let stage = match r.outcome() {
            Outcome::Replied => Stage::Reply,
            Outcome::ReturnedAfterStop => Stage::Returned,
            Outcome::Stopped => Stage::Stopped,
            Outcome::Check => Stage::Check,
        };
        self.finish(chat, r.id, stage);
    }
}

impl Workbench {
    fn sibling(&self, source: Id) -> Option<&Channel> {
        if source == self.shown.conversation_id()
            || self.read_denied
            || self.offline.is_some()
            || self.reconnect
        {
            return None;
        }
        let lane = self.turns.parked.get(&source)?;
        let here = &self.shown;
        let peer = &lane.desk;
        (Observation::capture(peer).same_scope(here)
            && peer.conversation_id() == source
            && peer.agent_project().map(|p| p.path()) == here.agent_project().map(|p| p.path()))
        .then_some(lane)
    }
    pub(in crate::desk) fn watch_target(&self, source: Id) -> Option<Ticket> {
        let live = self.sibling(source)?.live.as_ref()?;
        if live.stopping || live.cancel.load(Ordering::Acquire) {
            return None;
        }
        Some(Ticket {
            home: self.shown.conversation_id(),
            source,
            turn: live.id,
        })
    }
    pub(in crate::desk) fn wait_for_turn(&mut self, t: Ticket) -> bool {
        self.page == Page::Chat
            && !self.routing_chat()
            && self.watch_target(t.source) == Some(t)
            && self.turns.watches.arm(t)
    }
    pub(in crate::desk) fn watched(&self) -> Option<(Ticket, Stage)> {
        let item = self.turns.watches.get(self.shown.conversation_id())?;
        self.sibling(item.0.source)?;
        Some(item)
    }
    pub(in crate::desk) fn available_answer(&self, t: Ticket) -> Option<&Desk> {
        if self.watched() != Some((t, Stage::Reply)) {
            return None;
        }
        let lane = self.sibling(t.source)?;
        let receipt = lane.receipt.as_ref()?;
        let peer = &lane.desk;
        if lane.live.is_some()
            || !receipt.delivered
            || receipt.id != t.turn
            || peer.conversation_warning().is_some()
            || peer.interrupted_prompt().is_some()
            || peer.messages.last() != Some(peer.question_reply()?)
        {
            return None;
        }
        Some(peer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> Ticket {
        Ticket {
            home: Id::new_v4(),
            source: Id::new_v4(),
            turn: Id::new_v4(),
        }
    }

    #[test]
    fn subscription_and_alerts_do_not_treat_an_interrupt_request_as_an_ack() {
        let mut r = TurnReceipt {
            id: Id::new_v4(),
            delivered: false,
            state: TurnState::default(),
            prompt: None,
            only_here: false,
            plan_unknown: false,
            copy_text: None,
        };
        r.state.cancel.store(true, Ordering::Release);
        let observe = |receipt: &TurnReceipt| {
            let t = Ticket {
                turn: receipt.id,
                ..request()
            };
            let mut book = Book::default();
            assert!(book.arm(t));
            book.settle(t.source, receipt);
            let alert = signals::Event::current(t.source, None, Some(receipt));
            (book.get(t.home).unwrap().1, alert.map(|e| e.channel()))
        };
        assert_eq!(observe(&r), (Stage::Stopped, None));
        r.state.progress = QuestionProgress::Received;
        assert_eq!(
            observe(&r),
            (Stage::Returned, Some(signals::Channel::Finished))
        );
        r.state.progress = QuestionProgress::Unknown;
        r.state.interruption = Some(Interruption::InterruptUnconfirmed);
        assert_eq!(observe(&r), (Stage::Check, Some(signals::Channel::Failed)));
        r.state.interruption = Some(Interruption::InterruptConfirmed);
        assert_eq!(observe(&r), (Stage::Stopped, None));
        r.plan_unknown = true;
        assert_eq!(observe(&r), (Stage::Check, Some(signals::Channel::Failed)));
        r.plan_unknown = false;
        r.state.interruption = Some(Interruption::WriteUnconfirmed);
        assert_eq!(observe(&r), (Stage::Check, Some(signals::Channel::Failed)));
    }

    #[test]
    fn changing_project_clears_both_ends_without_reusing_a_pending_preview() {
        let mut book = Book::default();
        let t = request();
        let next = Ticket {
            home: t.source,
            ..request()
        };
        let other = request();
        assert!(book.arm(t) && book.arm(next) && book.arm(other));
        book.retire(t.source);
        assert_eq!(book.get(t.home), None);
        assert_eq!(book.get(next.home), None);
        assert_eq!(book.get(other.home), Some((other, Stage::Waiting)));
    }

    #[test]
    fn watch_latches_one_turn_in_one_peer_and_never_retargets() {
        let mut book = Book::default();
        let t = request();
        assert!(!book.arm(Ticket {
            home: t.source,
            ..t
        }));
        assert!(book.arm(t));
        assert!(!book.arm(t));
        let next = Ticket {
            turn: Id::new_v4(),
            ..t
        };
        assert!(!book.arm(next));
        book.finish(t.source, next.turn, Stage::Reply);
        book.finish(t.home, t.turn, Stage::Check);
        assert_eq!(book.get(t.home), Some((t, Stage::Waiting)));
        book.finish(t.source, t.turn, Stage::Stopped);
        book.finish(t.source, t.turn, Stage::Reply);
        assert_eq!(book.get(t.home), Some((t, Stage::Stopped)));
        assert!(!book.drop_ticket(next));
        assert!(book.drop_ticket(t));
        assert!(book.arm(next));
        book.finish(t.source, t.turn, Stage::Check);
        assert_eq!(book.get(next.home), Some((next, Stage::Waiting)));
    }

    #[test]
    fn two_readers_can_wait_without_blocking_one_another_or_sharing_messages() {
        let mut book = Book::default();
        let first = request();
        let other = Ticket {
            home: Id::new_v4(),
            ..first
        };
        assert!(book.arm(first));
        assert!(book.arm(other));
        assert!(book.drop_ticket(first));
        book.finish(first.source, first.turn, Stage::Reply);
        assert_eq!(book.get(first.home), None);
        assert_eq!(book.get(other.home), Some((other, Stage::Reply)));
        assert_eq!(book.get(first.source), None);
    }
}
