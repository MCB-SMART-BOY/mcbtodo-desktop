//! Window-local SDK requests. A background callback owns only one turn in the
//! window that issued it, even when two windows show the exact same snapshot.
use mcbtodo_client::{
    ClientError,
    desk::Desk,
    model::{Id, workspace::Cursor},
};

// Keep private content hidden after a denied read, including through a later
// network error. Only a successful read in this session restores visibility.
pub(crate) fn hide_after_read(hidden: bool, result: &anyhow::Result<bool>) -> bool {
    match result {
        Ok(_) => false,
        Err(error) => {
            hidden
                || matches!(
                    error.downcast_ref::<ClientError>(),
                    Some(
                        ClientError::PermissionDenied
                            | ClientError::Authentication
                            | ClientError::ContextMismatch
                            | ClientError::RootChanged
                    )
                )
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Observation {
    user: Id,
    session: Option<Id>,
    scope: Id,
    cursor: Cursor,
    day: chrono::NaiveDate,
}

impl Observation {
    pub(crate) fn capture(desk: &Desk) -> Self {
        Self {
            user: desk.user_id(),
            session: desk.session_id(),
            scope: desk.scope,
            cursor: desk.view.cursor.clone(),
            day: desk.view.date,
        }
    }

    pub(crate) fn same_identity(&self, desk: &Desk) -> bool {
        self.user == desk.user_id()
            && self.session == desk.session_id()
            && self.cursor.root == desk.view.cursor.root
            && self.cursor.epoch == desk.view.cursor.epoch
    }

    pub(crate) fn same_scope(&self, desk: &Desk) -> bool {
        self.same_identity(desk) && self.scope == desk.scope
    }
}

#[derive(PartialEq)]
pub(crate) struct Completion {
    item: Id,
    seen: Observation,
}

impl Completion {
    pub(crate) fn capture(desk: &Desk) -> Option<Self> {
        Some(Self {
            item: desk.focus?,
            seen: Observation::capture(desk),
        })
    }

    fn current(&self, desk: &Desk) -> bool {
        Some(self.item) == desk.focus && self.seen == Observation::capture(desk)
    }

    pub(crate) fn apply(&self, desk: &mut Desk) -> anyhow::Result<()> {
        anyhow::ensure!(self.current(desk), "工作已变化，请重新选择。");
        desk.complete(self.item, &self.seen.cursor)
    }
}

pub(crate) struct Ticket {
    id: Id,
    seen: Observation,
}

impl Ticket {
    pub(crate) fn join_question(&self, shown: &Desk, next: &mut Desk) -> bool {
        let follows = |desk: &Desk| {
            self.seen.same_scope(desk)
                && (desk.view.cursor == self.seen.cursor
                    || desk.view.cursor.seq > self.seen.cursor.seq)
        };
        follows(shown) && follows(next) && next.merge_question_board(shown)
    }

    pub(crate) fn valid(&self, shown: &Desk, next: &Desk) -> bool {
        // A navigation command may change scope or day but never identity.
        self.seen == Observation::capture(shown)
            && self.seen.same_identity(next)
            && next.view.cursor.seq >= self.seen.cursor.seq
    }
}

/// The window retains one immutable observation. Only the issued ticket
/// may replace it. Read-only requests share the same Arc until it changes.
#[derive(Default)]
pub(crate) struct WindowSession {
    active: Option<Id>,
    live_read: Option<Id>,
}

impl WindowSession {
    pub(crate) fn begin(&mut self, shown: &Desk) -> Option<Ticket> {
        if self.active.is_some() {
            return None;
        }
        let ticket = Ticket {
            id: Id::new_v4(),
            seen: Observation::capture(shown),
        };
        self.active = Some(ticket.id);
        Some(ticket)
    }

    pub(crate) fn begin_live_read(&mut self, shown: &Desk) -> Option<Ticket> {
        if self.active.is_none() || self.live_read.is_some() {
            return None;
        }
        let ticket = Ticket {
            id: Id::new_v4(),
            seen: Observation::capture(shown),
        };
        self.live_read = Some(ticket.id);
        Some(ticket)
    }

    pub(crate) fn finish_live_read(&mut self, ticket: &Ticket) -> bool {
        if self.live_read != Some(ticket.id) {
            return false;
        }
        self.live_read = None;
        true
    }

    pub(crate) fn finish(&mut self, ticket: &Ticket) -> bool {
        if self.active != Some(ticket.id) {
            return false;
        }
        self.active = None;
        self.live_read = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::View;

    fn example() -> Desk {
        let view = View {
            cursor: Cursor {
                root: Id::from_u128(1),
                epoch: Id::from_u128(2),
                seq: 3,
                digest: "seen".into(),
            },
            date: "2026-12-19".parse().unwrap(),
            timezone: "UTC".into(),
            rows: vec![],
        };
        let mut desk = Desk::from_view("socket".into(), "vault".into(), chrono_tz::UTC, None, view);
        desk.focus = Some(Id::from_u128(4));
        desk
    }

    #[test]
    fn completion_is_bound_to_the_observed_item_scope_identity_and_full_cursor() {
        let mut desk = example();
        let action = Completion::capture(&desk).unwrap();
        assert!(action.current(&desk));
        assert_eq!(action.item, Id::from_u128(4));
        desk.focus = Some(Id::from_u128(5));
        assert!(!action.current(&desk));
        desk = example();
        desk.scope = Id::from_u128(6);
        assert!(!action.current(&desk));
        desk = example();
        std::sync::Arc::make_mut(&mut desk.view).cursor.digest = "another".into();
        assert!(!action.current(&desk));
        desk = example();
        let mut other_user = action;
        other_user.seen.user = Id::from_u128(7);
        assert!(!other_user.current(&desk));
        let mut other_session = Completion::capture(&desk).unwrap();
        other_session.seen.session = Some(Id::from_u128(10));
        assert!(!other_session.current(&desk));
        desk.focus = None;
        assert!(Completion::capture(&desk).is_none());
    }

    #[test]
    fn a_transient_disconnect_cannot_restore_a_revoked_view() {
        let denied = Err(anyhow::Error::new(ClientError::PermissionDenied).context("read"));
        let offline = Err(anyhow::Error::new(ClientError::Unavailable));
        assert!(!hide_after_read(false, &offline));
        assert!(hide_after_read(false, &denied));
        assert!(hide_after_read(true, &offline));
        assert!(!hide_after_read(true, &Ok(false)));
    }

    #[test]
    fn two_windows_reject_each_others_results_and_delayed_callbacks() {
        let first = example();
        let second = first.independent_view();
        let mut a = WindowSession::default();
        let mut b = WindowSession::default();
        let ticket_a = a.begin(&first).unwrap();
        assert!(a.begin(&first).is_none());
        let ticket_b = b.begin(&second).unwrap();
        assert!(!a.finish(&ticket_b));
        assert!(!b.finish(&ticket_a));
        assert!(ticket_a.valid(&first, &first));
        assert!(b.finish(&ticket_b));
        assert!(!b.finish(&ticket_b));
        let newer = b.begin(&second).unwrap();
        assert!(!b.finish(&ticket_b));
        assert!(b.finish(&newer));
        assert!(a.finish(&ticket_a));
        let mut stale = first.clone();
        std::sync::Arc::make_mut(&mut stale.view).cursor.seq += 1;
        assert!(!ticket_a.valid(&stale, &first));
        assert!(ticket_a.valid(&first, &stale));
        std::sync::Arc::make_mut(&mut stale.view).cursor.epoch = Id::from_u128(8);
        assert!(!ticket_a.valid(&first, &stale));
        let mut foreign = ticket_a;
        foreign.seen.user = Id::from_u128(9);
        assert!(!foreign.valid(&first, &first));
    }

    #[test]
    fn live_reads_are_single_flight_and_cannot_overwrite_a_finished_turn() {
        let mut shown = example();
        let mut session = WindowSession::default();
        assert!(session.begin_live_read(&shown).is_none());
        let turn = session.begin(&shown).unwrap();
        let read = session.begin_live_read(&shown).unwrap();
        assert!(session.begin_live_read(&shown).is_none());
        assert!(!session.finish(&read));
        assert!(session.finish_live_read(&read));
        let mut next = shown.clone();
        std::sync::Arc::make_mut(&mut shown.view).cursor.seq += 1;
        assert!(!turn.valid(&shown, &next));
        assert!(turn.join_question(&shown, &mut next));
        assert_eq!(next.view.cursor, shown.view.cursor);
        let other = shown.independent_view();
        assert!(!turn.join_question(&other, &mut next));
        let late = session.begin_live_read(&shown).unwrap();
        assert!(session.finish(&turn));
        let another = session.begin(&shown).unwrap();
        assert!(!session.finish_live_read(&late));
        assert!(session.finish(&another));
    }

    #[test]
    fn focus_on_a_snapshot_cannot_change_an_in_flight_target() {
        let mut shown = std::sync::Arc::new(example());
        let mut session = WindowSession::default();
        let ticket = session.begin(&shown).unwrap();
        let original = shown.clone();
        let action = Completion::capture(&original).unwrap();
        std::sync::Arc::make_mut(&mut shown).focus = None;
        assert!(action.current(&original));
        assert!(!action.current(&shown));
        assert!(ticket.valid(&shown, &original));
    }
}
