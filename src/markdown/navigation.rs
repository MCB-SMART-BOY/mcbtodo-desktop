//! Selection survives reordering, renames and multiple occurrences of the
//! same item. Nothing in history points into the mutable projection arrays.
use std::collections::HashMap;

use chrono::{Duration, NaiveDate};
use chrono_tz::Tz;
use mcbtodo_client::daemon_client::{DependencyDetails, ViewCache};
use mcbtodo_client::model::{
    CalendarItem, CalendarKind, Id, Occurrence, WorkSummary, WorkUnitGraphNode, time::DateTimeSpan,
    time::Span,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Slot {
    /// A board or list selection which should resolve to an event on the day.
    Work(Id),
    /// Explicitly selected in the unscheduled strip, never inferred from a list.
    Pending(Id),
    Event(Id, CalendarKind, Occurrence),
}

impl Slot {
    pub fn work_id(self) -> Id {
        match self {
            Self::Work(id) | Self::Pending(id) | Self::Event(id, ..) => id,
        }
    }

    pub fn block(id: Id, when: DateTimeSpan) -> Self {
        Self::Event(
            id,
            CalendarKind::TimeBlock,
            Occurrence::Span(Span::DateTimeSpan(when)),
        )
    }

    pub fn when(self) -> Option<DateTimeSpan> {
        match self {
            Self::Event(_, CalendarKind::TimeBlock, Occurrence::Span(Span::DateTimeSpan(span))) => {
                Some(span)
            }
            _ => None,
        }
    }
}

impl From<&CalendarItem> for Slot {
    fn from(row: &CalendarItem) -> Self {
        Self::Event(row.id, row.kind, row.occurrence)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Location {
    Board(usize, Option<Slot>),
    Day(Option<Slot>),
    Work(Option<Id>),
    Review(Option<Id>),
    Inbox(Option<Id>),
    Graph { root: Id, edge: Option<Id> },
}

impl Location {
    pub fn id(self) -> Option<Id> {
        match self {
            Self::Board(_, slot) | Self::Day(slot) => slot.map(Slot::work_id),
            Self::Work(id) | Self::Review(id) => id,
            Self::Inbox(_) => None,
            Self::Graph { root, edge } => Some(edge.unwrap_or(root)),
        }
    }
}

use super::{Context, WorkspaceApp, ui::calendar::View};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Visit {
    pub day: NaiveDate,
    pub location: Location,
    pub view: View,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Pane {
    Agenda(View),
    Work,
    Review,
    Inbox,
    Graph,
}

#[derive(Default)]
pub(super) struct Inspectors {
    folded: std::collections::HashSet<Pane>,
    hidden_lists: std::collections::HashSet<Pane>,
    pub overlay: bool,
    pub expanded: [bool; 2],
}

impl Visit {
    fn pane(self) -> Option<Pane> {
        Some(match self.location {
            Location::Board(..) => return None,
            Location::Day(_) => Pane::Agenda(self.view),
            Location::Work(_) => Pane::Work,
            Location::Review(_) => Pane::Review,
            Location::Inbox(_) => Pane::Inbox,
            Location::Graph { .. } => Pane::Graph,
        })
    }
}

impl Inspectors {
    pub fn list_visible(&self, visit: Visit) -> bool {
        visit
            .pane()
            .is_some_and(|p| !self.hidden_lists.contains(&p))
    }

    pub fn toggle_list(&mut self, visit: Visit) {
        if let Some(p) = visit.pane()
            && !self.hidden_lists.remove(&p)
        {
            self.hidden_lists.insert(p);
        }
    }

    pub fn visible(&self, visit: Visit, dock: bool) -> bool {
        visit.pane().is_some_and(|pane| {
            if dock {
                !self.folded.contains(&pane)
            } else {
                self.overlay
            }
        })
    }

    pub fn set(&mut self, visit: Visit, dock: bool, open: bool) {
        let Some(pane) = visit.pane() else { return };
        self.overlay = open && !dock;
        if dock {
            if open {
                self.folded.remove(&pane);
            } else {
                self.folded.insert(pane);
            }
        }
    }

    pub fn navigate(&mut self) {
        self.overlay = false;
        self.expanded = [false; 2];
    }
}

impl WorkspaceApp {
    pub(super) fn visit(&self) -> Visit {
        Visit {
            day: self.day,
            location: self.location,
            view: self.calendar.view,
        }
    }

    pub(super) fn jump(&mut self, day: NaiveDate, location: Location, cx: &mut Context<Self>) {
        let recheck_inbox = matches!(self.location, Location::Inbox(_))
            && matches!(location, Location::Inbox(Some(_)));
        self.navigate(
            Visit {
                day,
                location,
                view: self.calendar.view,
            },
            cx,
        );
        // Search can target the very item that was just moved by another client.
        // Selecting a row locally does not use this jump path.
        if recheck_inbox {
            self.read_inbox(cx);
        }
    }

    pub(super) fn navigate(&mut self, next: Visit, cx: &mut Context<Self>) {
        if self.visit() != next {
            self.forward.clear();
            self.history.push(self.visit());
            self.restore(next, cx);
        }
    }

    pub(super) fn restore(&mut self, next: Visit, cx: &mut Context<Self>) {
        self.inspectors.navigate();
        self.calendar.view = next.view;
        if self.day == next.day && self.location == next.location {
            self.reveal();
            cx.notify();
            return;
        }
        let old = self.grid_start();
        let changed = self.day != next.day;
        if changed {
            self.review.clear();
            self.review_task = None;
            self.live_day = None;
        }
        self.day = next.day;
        if old != self.grid_start()
            || (changed && matches!(next.location, Location::Board(..) | Location::Review(_)))
        {
            self.location = next.location;
            self.details = None;
            self.graph_anchor = None;
            self.detail_task = None;
            self.reload(cx);
        } else {
            self.locate(next.location, cx);
        }
    }
}

pub(super) fn neighbors(details: &DependencyDetails) -> impl Iterator<Item = &WorkSummary> {
    details.prerequisites.iter().chain(&details.dependents)
}

#[derive(Default)]
pub(super) struct Pending {
    pub work: usize,
    pub project: Option<usize>,
    pub due: Option<NaiveDate>,
    pub namesake: bool,
}

#[derive(Default)]
pub(super) struct Schedule {
    /// Indices into the shared calendar, in display order.
    days: HashMap<NaiveDate, Vec<usize>>,
    pub start: Option<NaiveDate>,
    pub blocks: HashMap<Id, (NaiveDate, usize)>,
    pub work: HashMap<Id, usize>,
    pub pending: Vec<Pending>,
}

impl Schedule {
    pub fn build(cache: &ViewCache, start: NaiveDate, zone: Tz) -> Self {
        let work = cache
            .graph()
            .iter()
            .enumerate()
            .map(|(i, n)| (n.id, i))
            .collect();
        let mut schedule = Self {
            start: Some(start),
            work,
            ..Self::default()
        };
        let rows = cache.calendar();
        for i in 0..42 {
            let day = start + Duration::days(i);
            let mut indices: Vec<_> = rows
                .iter()
                .enumerate()
                .filter(|(_, r)| r.on_day(day, zone))
                .map(|(i, _)| i)
                .collect();
            indices.sort_by_key(|&i| match rows[i].occurrence {
                Occurrence::Span(Span::DateSpan(_)) => (0, 0),
                Occurrence::Span(Span::DateTimeSpan(span)) => (1, span.start().timestamp()),
                Occurrence::Deadline(_) => (2, 0),
            });
            for &index in &indices {
                if rows[index].kind == CalendarKind::TimeBlock {
                    schedule
                        .blocks
                        .entry(rows[index].id)
                        .or_insert((day, index));
                }
            }
            schedule.days.insert(day, indices);
        }
        use mcbtodo_client::model::WorkUnitStatus;
        let outline = cache.outline();
        let by_id: HashMap<_, _> = outline.iter().enumerate().map(|(i, r)| (r.id, i)).collect();
        let mut counts = HashMap::new();
        for node in cache.graph() {
            *counts.entry(node.title.as_str()).or_insert(0usize) += 1;
        }
        schedule.pending = cache
            .graph()
            .iter()
            .enumerate()
            .filter_map(|(i, item)| {
                (!matches!(
                    item.status,
                    WorkUnitStatus::Completed | WorkUnitStatus::Cancelled
                ) && !schedule.blocks.contains_key(&item.id))
                .then(|| {
                    let row = by_id.get(&item.id).map(|&i| &outline[i]);
                    Pending {
                        work: i,
                        project: row.and_then(|r| by_id.get(&r.project_id?).copied()),
                        due: row.and_then(|r| r.work_item.as_ref()?.deadline?.local_date(zone)),
                        namesake: counts[item.title.as_str()] > 1,
                    }
                })
            })
            .collect();
        schedule
    }

    pub fn pending_index(&self, id: Id) -> Option<usize> {
        let index = *self.work.get(&id)?;
        self.pending.iter().position(|row| row.work == index)
    }

    pub fn day(&self, day: NaiveDate) -> &[usize] {
        self.days.get(&day).map(Vec::as_slice).unwrap_or_default()
    }
}

fn restore_day(indices: &[usize], rows: &[CalendarItem], previous: Option<Slot>) -> Option<Slot> {
    let mut matches = indices
        .iter()
        .map(|&i| &rows[i])
        .filter(|r| previous.is_none_or(|key| key.work_id() == r.id));
    if let Some(key @ Slot::Event(_, kind, _)) = previous {
        if matches.clone().any(|r| Slot::from(r) == key) {
            return Some(key);
        }
        if let Some(row) = matches.clone().find(|r| r.kind == kind) {
            return Some(Slot::from(row));
        }
    }
    matches
        .clone()
        .find(|r| r.kind == CalendarKind::TimeBlock)
        .or_else(|| matches.next())
        .map(Slot::from)
}

impl Schedule {
    pub fn calendar_target(
        &self,
        rows: &[CalendarItem],
        day: NaiveDate,
        requested: Option<Slot>,
        show_pending: bool,
    ) -> (NaiveDate, Option<Slot>) {
        if let Some(key) = requested {
            let id = key.work_id();
            if !matches!(key, Slot::Pending(_))
                && let Some(slot) = restore_day(self.day(day), rows, requested)
                && (slot.when().is_some()
                    || matches!(key, Slot::Event(..))
                    || !self.blocks.contains_key(&id))
            {
                return (day, Some(slot));
            }
            if let Some(&(date, index)) = self.blocks.get(&id) {
                return (date, Some(Slot::from(&rows[index])));
            }
            if show_pending && self.pending_index(id).is_some() {
                return (day, Some(Slot::Pending(id)));
            }
            return (day, None);
        }
        (day, restore_day(self.day(day), rows, None))
    }

    pub fn restore_work(&self, rows: &[WorkUnitGraphNode], previous: Option<Id>) -> Option<Id> {
        previous
            .filter(|id| self.work.contains_key(id))
            .or_else(|| rows.first().map(|r| r.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::time::DateSpan;
    #[test]
    fn graph_selection_keeps_the_anchor_but_moves_the_action_target() {
        let root = Id::from_u128(1);
        let edge = Id::from_u128(2);
        assert_eq!(Location::Graph { root, edge: None }.id(), Some(root));
        assert_eq!(
            Location::Graph {
                root,
                edge: Some(edge)
            }
            .id(),
            Some(edge)
        );
    }
    #[test]
    fn transient_details_do_not_leak_and_docked_choices_are_per_view() {
        let week = Visit {
            day: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
            location: Location::Day(None),
            view: View::Week,
        };
        let month = Visit {
            view: View::Month,
            ..week
        };
        let mut pane = Inspectors::default();
        pane.set(week, true, false);
        assert!(!pane.visible(week, true));
        assert!(pane.visible(month, true));
        pane.set(week, false, true);
        assert!(pane.visible(week, false));
        pane.navigate();
        assert!(!pane.visible(month, false));
        assert!(!pane.visible(week, true));
        assert!(!pane.visible(
            Visit {
                location: Location::Board(0, None),
                ..week
            },
            true
        ));
    }
    #[test]
    fn explicit_pending_selection_is_distinct_from_a_board_lookup() {
        let id = Id::from_u128(42);
        assert_ne!(Slot::Pending(id), Slot::Work(id));
        assert_eq!(Slot::Pending(id).work_id(), id);
    }

    fn row(id: u128, date: u32) -> CalendarItem {
        let day = NaiveDate::from_ymd_opt(2026, 12, date).unwrap();
        CalendarItem {
            occurrence_key: None,
            id: Id::from_u128(id),
            title: "同名".into(),
            kind: CalendarKind::TimeBlock,
            busy: true,
            occurrence: Occurrence::Span(Span::DateSpan(DateSpan::new(day, day).unwrap())),
        }
    }
    #[test]
    fn list_selection_moves_to_its_day_or_remains_unselected() {
        let rows = [row(1, 22), row(2, 23)];
        let tue = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let wed = NaiveDate::from_ymd_opt(2026, 12, 23).unwrap();
        let pending = Id::from_u128(3);
        let mut schedule = Schedule::default();
        schedule.days.extend([(tue, vec![0]), (wed, vec![1])]);
        schedule.blocks.insert(rows[1].id, (wed, 1));
        schedule.work.insert(pending, 0);
        schedule.pending.push(Pending::default());
        assert_eq!(
            schedule.calendar_target(&rows, tue, Some(Slot::Work(rows[1].id)), true),
            (wed, Some(Slot::from(&rows[1])))
        );
        assert_eq!(
            schedule.calendar_target(&rows, tue, None, true),
            (tue, Some(Slot::from(&rows[0])))
        );
        assert_eq!(
            schedule.calendar_target(&rows, tue, Some(Slot::Work(pending)), true),
            (tue, Some(Slot::Pending(pending)))
        );
        assert_eq!(
            schedule.calendar_target(&rows, tue, Some(Slot::Work(pending)), false),
            (tue, None)
        );
        assert_eq!(
            schedule.calendar_target(&rows, tue, Some(Slot::Work(Id::from_u128(4))), true),
            (tue, None)
        );
    }

    #[test]
    fn selects_exact_occurrence_after_reorder_or_rename() {
        let key = Slot::from(&row(1, 3));
        let mut rows = [row(1, 2), row(2, 3), row(1, 3)];
        rows[2].title = "改名".into();
        assert_eq!(restore_day(&[1, 0, 2], &rows, Some(key)), Some(key));
        assert_eq!(
            restore_day(&[1, 0], &rows, Some(key)),
            Some(Slot::from(&rows[0]))
        );
        assert_eq!(restore_day(&[], &rows, Some(key)), None);
    }

    #[test]
    fn returning_to_the_calendar_keeps_the_selected_work_and_prefers_its_block() {
        let mut deadline = row(2, 3);
        deadline.kind = CalendarKind::Deadline;
        let rows = [row(1, 3), deadline, row(2, 3)];
        let key = Some(Slot::Work(rows[1].id));
        assert_eq!(
            restore_day(&[0, 1, 2], &rows, key),
            Some(Slot::from(&rows[2]))
        );
        assert_eq!(restore_day(&[0, 1], &rows, key), Some(Slot::from(&rows[1])));
    }

    #[test]
    fn keeps_deadline_distinct_from_block_and_falls_back_after_removal() {
        let mut deadline = row(1, 3);
        deadline.kind = CalendarKind::Deadline;
        deadline.occurrence = Occurrence::Deadline(mcbtodo_client::model::time::Deadline::Date {
            value: NaiveDate::from_ymd_opt(2026, 12, 3).unwrap(),
        });
        let key = Slot::from(&deadline);
        let rows = [deadline, row(1, 3)];
        let default = Some(Slot::from(&rows[1]));
        assert_eq!(restore_day(&[0, 1], &rows, None), default);
        assert_eq!(restore_day(&[1, 0], &rows, Some(key)), Some(key));
        assert_eq!(restore_day(&[1], &rows, Some(key)), default);
    }

    #[test]
    fn work_list_uses_uuid_and_never_reuses_a_removed_id() {
        let rows = [1, 2].map(|n| WorkUnitGraphNode {
            id: Id::from_u128(n),
            title: "同名".into(),
            blocked: false,
            status: mcbtodo_client::model::WorkUnitStatus::Todo,
            prerequisites: vec![],
            dependents: vec![],
        });
        let schedule = Schedule {
            work: rows
                .iter()
                .enumerate()
                .map(|(i, row)| (row.id, i))
                .collect(),
            ..Default::default()
        };
        assert_eq!(
            schedule.restore_work(&rows, Some(rows[1].id)),
            Some(rows[1].id)
        );
        assert_eq!(
            schedule.restore_work(&rows, Some(Id::from_u128(3))),
            Some(rows[0].id)
        );
        assert_eq!(
            Schedule::default().restore_work(&[], Some(rows[1].id)),
            None
        );
    }
}
