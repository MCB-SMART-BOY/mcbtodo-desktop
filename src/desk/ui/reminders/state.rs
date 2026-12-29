//! Window-only watches. Never store a title, a credential, or a row index.
//! Repeated civil hours and split work are distinct absolute intervals.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub id: Id,
    pub block: TimeBlock,
}

impl Slot {
    pub(super) fn can_snooze(self, watch: Option<Watch>, now: DateTime<Utc>) -> bool {
        self.block.end > now
            && (self.block.start <= now || watch.is_some_and(|w| w.slot == self && w.due))
    }

    pub fn row(self, desk: &Desk) -> Option<&Row> {
        desk.view.rows.iter().find(|r| {
            r.item.id == self.id
                && !r.item.inbox
                && r.item.status.is_active()
                && r.item.blocks().any(|b| b == self.block)
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Watch {
    pub slot: Slot,
    pub at: DateTime<Utc>,
    pub due: bool,
}

#[derive(Default)]
pub(in crate::desk) struct State {
    owner: Option<Observation>,
    watches: Vec<Watch>,
    pub(super) open: bool,
    pub(super) focus: Option<Slot>,
    pub(super) later: bool,
}

impl State {
    pub(super) fn belongs_to(&self, desk: &Desk) -> bool {
        self.owner.as_ref().is_some_and(|s| s.same_scope(desk))
    }

    pub(super) fn watches(&self, desk: &Desk) -> &[Watch] {
        if self.belongs_to(desk) {
            &self.watches
        } else {
            &[]
        }
    }

    pub(super) fn watch(&self, desk: &Desk, slot: Slot) -> Option<Watch> {
        self.watches(desk).iter().find(|w| w.slot == slot).copied()
    }

    pub(super) fn open(&mut self, desk: &Desk, selected: Option<Slot>) {
        if !self.belongs_to(desk) {
            *self = Self::default();
            self.owner = Some(Observation::capture(desk));
        }
        self.open = true;
        self.later = false;
        self.focus = selected.or_else(|| self.watches.first().map(|w| w.slot));
    }

    pub(super) fn close(&mut self) -> bool {
        self.focus = None;
        self.later = false;
        std::mem::take(&mut self.open)
    }

    pub(super) fn change(
        &mut self,
        desk: &Desk,
        slot: Slot,
        at: Option<DateTime<Utc>>,
        now: DateTime<Utc>,
    ) -> bool {
        if !self.open
            || self.focus != Some(slot)
            || !self.belongs_to(desk)
            || slot.block.end <= now
            || slot.row(desk).is_none()
            || at.is_some_and(|instant| instant <= now || instant >= slot.block.end)
        {
            return false;
        }
        self.watches.retain(|w| w.slot != slot);
        if let Some(at) = at {
            self.watches.push(Watch {
                slot,
                at,
                due: false,
            });
            self.watches.sort_by_key(|w| w.at);
        }
        self.later = false;
        true
    }

    // Called only after the existing workspace refresh. Snoozing replaces
    // one watch. Even when the clock goes backwards it cannot fire twice.
    pub(in crate::desk) fn advance(&mut self, desk: &Desk, now: DateTime<Utc>) -> bool {
        if self.owner.is_none() {
            return false;
        }
        if !self.belongs_to(desk) {
            *self = Self::default();
            return false;
        }
        let mut fired = false;
        self.watches.retain_mut(|w| {
            if w.slot.block.end <= now || w.slot.row(desk).is_none() {
                return false;
            }
            if !w.due && w.at <= now {
                w.due = true;
                fired = true;
            }
            true
        });
        fired
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration as Delta;
    use mcbtodo_client::model::WorkItemStatus;

    fn fixture() -> (Desk, Slot, Slot) {
        let (desk, first, second) = crate::desk::segments::test::fixture();
        let id = desk.focus.unwrap();
        (desk, Slot { id, block: first }, Slot { id, block: second })
    }

    #[test]
    fn no_opt_in_no_alarm_and_closing_the_card_does_not_acknowledge() {
        let (desk, a, b) = fixture();
        let now = a.block.start - Delta::minutes(20);
        let mut state = State::default();
        state.open(&desk, Some(a));
        state.close();
        assert!(!state.advance(&desk, a.block.start));
        assert!(state.watches(&desk).is_empty());
        for slot in [a, b] {
            state.open(&desk, Some(slot));
            assert!(state.change(
                &desk,
                slot,
                Some(slot.block.start - Delta::minutes(15)),
                now
            ));
            state.close();
        }
        let due = now + Delta::minutes(5);
        assert!(!state.advance(&desk, due - Delta::seconds(1)));
        assert!(state.advance(&desk, due));
        assert!(!state.advance(&desk, now));
        assert!(!state.advance(&desk, due));
        state.open(&desk, None);
        assert_eq!(state.focus, Some(a));
        assert!(state.watch(&desk, a).unwrap().due);
        assert!(!state.watch(&desk, b).unwrap().due);
        let snooze = due + Delta::minutes(5);
        assert!(state.change(&desk, a, Some(snooze), due));
        assert!(!state.watch(&desk, a).unwrap().due);
        assert!(state.advance(&desk, snooze));
        assert!(!state.advance(&desk, snooze));
        assert!(state.change(&desk, a, None, snooze));
        assert_eq!(state.watches(&desk).len(), 1);
        assert!(!state.advance(&desk, a.block.start));
        assert!(state.advance(&desk, b.block.start));
        assert!(!state.advance(&desk, b.block.end));
        assert!(state.watches(&desk).is_empty());
    }

    #[test]
    fn changed_segments_stale_actions_and_ended_work_do_not_retarget() {
        let (mut desk, a, b) = fixture();
        let now = a.block.start - Delta::minutes(20);
        let mut state = State::default();
        state.open(&desk, Some(a));
        assert!(!state.change(&desk, b, Some(b.block.start), now));
        for invalid in [now, now - Delta::seconds(1), a.block.end] {
            assert!(!state.change(&desk, a, Some(invalid), now));
        }
        assert!(state.change(&desk, a, Some(a.block.start), now));
        // Reordering the same absolute blocks must keep the original target.
        let item = &mut Arc::make_mut(&mut desk.view).rows[0].item;
        item.block = Some(b.block);
        item.extra_blocks = vec![a.block];
        assert!(!state.advance(&desk, now));
        assert!(state.watch(&desk, a).is_some());
        Arc::make_mut(&mut desk.view).rows[0].item.extra_blocks[0].end += Delta::seconds(1);
        assert!(!state.change(&desk, a, Some(a.block.start), now));
        assert!(!state.advance(&desk, a.block.start));
        assert!(state.watches(&desk).is_empty());
        state.open(&desk, Some(b));
        assert!(state.change(&desk, b, Some(b.block.start), now));
        Arc::make_mut(&mut desk.view).rows[0].item.status = WorkItemStatus::Completed;
        assert!(!state.advance(&desk, b.block.start));
        assert!(state.watches(&desk).is_empty());
    }

    #[test]
    fn snooze_belongs_to_one_due_segment_and_stops_at_its_end() {
        let (desk, a, b) = fixture();
        let mut state = State::default();
        state.open(&desk, Some(a));
        let now = a.block.start - Delta::days(5);
        let due = a.block.start - Delta::minutes(5);
        assert!(!a.can_snooze(None, now));
        assert!(state.change(&desk, a, Some(due), now));
        assert!(!a.can_snooze(state.watch(&desk, a), now));
        assert!(state.advance(&desk, due));
        assert!(a.can_snooze(state.watch(&desk, a), due));
        assert!(!b.can_snooze(state.watch(&desk, a), due));
        assert!(state.change(&desk, a, None, due));
        assert!(!a.can_snooze(state.watch(&desk, a), due));
        assert!(a.can_snooze(None, a.block.start));
        assert!(!a.can_snooze(None, a.block.end));
    }

    #[test]
    fn changing_the_lead_time_keeps_one_watch_across_midnight() {
        let (mut desk, mut a, _) = fixture();
        desk.zone = chrono_tz::UTC;
        a.block.start = "2027-01-01T00:10:00Z".parse().unwrap();
        a.block.end = a.block.start + Delta::hours(1);
        let item = &mut Arc::make_mut(&mut desk.view).rows[0].item;
        item.block = Some(a.block);
        item.extra_blocks.clear();
        let now = a.block.start - Delta::hours(1);
        let first = a.block.start - Delta::minutes(15);
        let second = a.block.start - Delta::minutes(5);
        let mut state = State::default();
        state.open(&desk, Some(a));
        assert!(state.change(&desk, a, Some(first), now));
        assert!(state.change(&desk, a, Some(second), now));
        assert_eq!(state.watches(&desk).len(), 1);
        assert_eq!(local_time(&desk, second, now), "2027/01/01 00:05");
        assert!(!state.advance(&desk, first));
        assert!(state.advance(&desk, second));
        Arc::make_mut(&mut desk.view).rows[0].item.block = None;
        assert!(!state.advance(&desk, a.block.start));
        assert!(state.watches(&desk).is_empty());
        assert_eq!(state.focus, Some(a));
        assert!(a.row(&desk).is_none());
        assert!(!state.change(&desk, a, Some(a.block.start), now));
    }

    #[test]
    fn repeated_local_minutes_show_different_offsets() {
        let (mut desk, a, b) = fixture();
        desk.zone = chrono_tz::America::New_York;
        assert_eq!(
            local_time(&desk, a.block.start, a.block.start),
            "01:00 -04:00"
        );
        assert_eq!(
            local_time(&desk, b.block.start, a.block.start),
            "01:00 -05:00"
        );
    }

    #[test]
    fn another_window_scope_or_generation_cannot_inherit_a_watch() {
        let (mut desk, a, _) = fixture();
        let now = a.block.start - Delta::minutes(15);
        for n in 0..3 {
            let mut state = State::default();
            state.open(&desk, Some(a));
            assert!(state.change(&desk, a, Some(a.block.start), now));
            assert!(State::default().watches(&desk).is_empty());
            Arc::make_mut(&mut desk.view).cursor.seq += 1;
            assert!(state.watch(&desk, a).is_some());
            match n {
                0 => desk.scope = Id::new_v4(),
                1 => Arc::make_mut(&mut desk.view).cursor.epoch = Id::new_v4(),
                _ => Arc::make_mut(&mut desk.view).cursor.root = Id::new_v4(),
            }
            assert!(state.watches(&desk).is_empty());
            assert!(!state.change(&desk, a, None, now));
            assert!(!state.advance(&desk, a.block.start));
            assert!(!state.open);
        }
    }
}
