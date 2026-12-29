//! Suggestions use an authorized snapshot. Saving still checks the live service.
use super::*;
use chrono::{DateTime, DurationRound as _};
use chrono_tz::Tz;
use mcbtodo_client::model::{
    planning::PlanRow,
    time::{DateSpan, date_window},
};
use std::collections::BTreeSet;

pub(in crate::desk::ui) const DAYS: i64 = 31;

impl Hours {
    fn window(self, day: NaiveDate, zone: Tz) -> Option<TimeBlock> {
        // Resolve each boundary on this civil date. Midnight can jump on
        // some calendars. Never guess an offset for an ambiguous clock.
        let (open, close) = date_window(DateSpan::new(day, day).ok()?, zone)?;
        let at = |m: u32| match m {
            0 => Some(open),
            1440 => Some(close),
            _ => Some(
                day.and_hms_opt(m / 60, m % 60, 0)?
                    .and_local_timezone(zone)
                    .single()?
                    .to_utc(),
            ),
        };
        let start = at(self.start)?;
        let end = at(self.end)?;
        (start < end).then_some(TimeBlock { start, end })
    }

    pub(in crate::desk::ui) fn contains(self, block: TimeBlock, zone: Tz) -> bool {
        let day = block.start.with_timezone(&zone).date_naive();
        self.window(day, zone).is_some_and(|w| {
            w.start <= block.start && block.start < block.end && block.end <= w.end
        })
    }

    pub(in crate::desk::ui) fn label(self) -> String {
        let time = |m: u32| format!("{:02}:{:02}", m / 60, m % 60);
        format!("{}–{}", time(self.start), time(self.end))
    }
}

pub(super) fn combined(first: TimeBlock, count: usize) -> Option<TimeBlock> {
    let duration = (first.end - first.start).checked_mul(count.try_into().ok()?)?;
    let end = first.start.checked_add_signed(duration)?;
    (first.start < end).then_some(TimeBlock {
        start: first.start,
        end,
    })
}

pub(in crate::desk::ui) fn overlaps(a: TimeBlock, b: TimeBlock) -> bool {
    a.start < b.end && b.start < a.end
}

// Dependencies and civil deadlines guide suggestions. They are never
// submitted as an edit or represented as a service-side conflict.
#[derive(Default, Clone, Copy)]
pub(in crate::desk::ui) struct Limits {
    after: Option<DateTime<Utc>>,
    after_work: Option<Id>,
    before: Option<DateTime<Utc>>,
    before_work: Option<Id>,
    due: Option<NaiveDate>,
    project: Option<NaiveDate>,
    order: bool,
}

impl Limits {
    pub(in crate::desk::ui) fn allows(self, block: TimeBlock, zone: Tz) -> bool {
        let day = (block.end - TimeDelta::nanoseconds(1))
            .with_timezone(&zone)
            .date_naive();
        !self.order
            && self.after.is_none_or(|t| block.start >= t)
            && self.before.is_none_or(|t| block.end <= t)
            && self.due.is_none_or(|d| day <= d)
            && self.project.is_none_or(|d| day <= d)
    }

    pub(in crate::desk::ui) fn notes(
        self,
        slot: Option<TimeBlock>,
        zone: Tz,
        visible: &[Row],
    ) -> Vec<String> {
        let name = |work: Option<Id>| {
            work.and_then(|id| visible.iter().find(|r| r.item.id == id))
                .map_or_else(String::new, |r| {
                    format!("「{}」", crate::reading::plain(&r.item.title))
                })
        };
        let mut notes = vec![];
        if self.order {
            notes.push("选中顺序与前置关系冲突".into());
        }
        if let Some(t) = self.after
            && slot.is_none_or(|s| s.start < t)
        {
            notes.push(format!(
                "前置{} {} 结束",
                name(self.after_work),
                t.with_timezone(&zone).format("%m/%d %H:%M")
            ));
        }
        if let Some(t) = self.before
            && slot.is_none_or(|s| s.end > t)
        {
            notes.push(format!(
                "后续{} {} 开始",
                name(self.before_work),
                t.with_timezone(&zone).format("%m/%d %H:%M")
            ));
        }
        for (name, due) in [("工作", self.due), ("项目", self.project)] {
            if let Some(d) = due
                && slot.is_none_or(|s| {
                    (s.end - TimeDelta::nanoseconds(1))
                        .with_timezone(&zone)
                        .date_naive()
                        > d
                })
            {
                notes.push(format!("{name} {} 截止", d.format("%m/%d")));
            }
        }
        notes
    }

    // Convert each member's constraints into boundaries on the run as a
    // whole. A blocker terminates exactly at the first permissible instant.
    pub(super) fn restrict(
        self,
        zone: Tz,
        head: TimeDelta,
        tail: TimeDelta,
        busy: &mut Vec<TimeBlock>,
    ) {
        let min = DateTime::<Utc>::MIN_UTC;
        let max = DateTime::<Utc>::MAX_UTC;
        if self.order {
            busy.push(TimeBlock {
                start: min,
                end: max,
            });
            return;
        }
        if let Some(t) = self.after.and_then(|t| t.checked_sub_signed(head)) {
            busy.push(TimeBlock { start: min, end: t });
        }
        let mut end = self.before;
        for d in [self.due, self.project].into_iter().flatten() {
            let close = DateSpan::new(d, d)
                .ok()
                .and_then(|span| date_window(span, zone))
                .map_or(min, |(_, end)| end);
            end = Some(end.map_or(close, |t| t.min(close)));
        }
        if let Some(t) = end.and_then(|t| t.checked_add_signed(tail)) {
            busy.push(TimeBlock { start: t, end: max });
        }
    }

    fn apply_dependencies(
        &mut self,
        id: Id,
        group: &[Id],
        mut edges: BTreeSet<(Id, Id)>,
        rows: &[PlanRow],
        calendar: CalendarItems<'_>,
        zone: Tz,
    ) {
        // Each pair is (work, prerequisite). Apply selected draft edits
        // before calculating either limit so removals can relax old bounds.
        let selected = rows.iter().filter(|r| r.selected);
        for line in selected.clone() {
            if let Edit::Dependency {
                prerequisite, add, ..
            } = &line.edit
                && let Ok(prior) = prerequisite.parse::<Id>()
                && (line.id == id || prior == id)
            {
                if *add {
                    edges.insert((line.id, prior));
                } else {
                    edges.remove(&(line.id, prior));
                }
            }
        }
        let times = PlanTimes::new(rows, None, zone);
        for (work, prerequisite) in edges {
            let prior = work == id;
            let other = if prior { prerequisite } else { work };
            if let Some(position) = group.iter().position(|&v| v == other) {
                if let Some(here) = group.iter().position(|&v| v == id) {
                    self.order |= (position < here) != prior;
                }
                continue;
            }
            let Some(item) = calendar
                .iter()
                .find(|r| r.id == other && r.status.is_active() && !r.inbox)
            else {
                continue;
            };
            let added = times
                .added
                .iter()
                .filter_map(|&(id, slot)| (id == other).then_some(slot));
            for block in times.retained(item).chain(added) {
                if prior && self.after.is_none_or(|t| block.end > t) {
                    self.after = Some(block.end);
                    self.after_work = Some(item.id);
                } else if !prior && self.before.is_none_or(|t| block.start < t) {
                    self.before = Some(block.start);
                    self.before_work = Some(item.id);
                }
            }
        }
    }
}

impl Workbench {
    pub(in crate::desk::ui) fn time_limits(&self, id: Id, group: &[Id], plan: bool) -> Limits {
        use mcbtodo_client::model::workspace::RelationKind;
        let calendar = self.calendar_items();
        let Some(row) = calendar.visible.iter().find(|r| r.item.id == id) else {
            return Limits::default();
        };
        let mut limits = Limits {
            due: row.item.due,
            project: self
                .shown
                .scopes
                .iter()
                .find(|s| s.id == row.item.home)
                .and_then(|s| s.project?.due),
            ..Default::default()
        };
        let rows = self
            .shown
            .plan
            .as_ref()
            .filter(|_| plan)
            .map(|p| p.rows.as_slice())
            .unwrap_or_default();
        for line in rows.iter().filter(|r| r.selected && r.id == id) {
            if let Edit::Due { date, .. } = line.edit {
                limits.due = date;
            }
        }
        let edges = if let Some(env) = self
            .room
            .visible_env(&self.shown)
            .filter(|_| calendar.workspace.is_some())
        {
            env.relations
                .iter()
                .filter(|l| l.kind == RelationKind::Requires)
                .filter(|l| l.source == id || l.target == id)
                .map(|l| (l.source, l.target))
                .collect()
        } else {
            row.requires
                .iter()
                .map(|&v| (id, v))
                .chain(row.dependents.iter().map(|&v| (v, id)))
                .collect()
        };
        limits.apply_dependencies(id, group, edges, rows, calendar, self.shown.zone);
        limits
    }
}

#[derive(Default)]
pub(super) struct Suggestions {
    pub slots: Vec<TimeBlock>,
    pub longest: TimeDelta,
}

// Only choose complete gaps. For a continuous batch the gap must hold the
// entire run, but the editor accepts just its first appointment.
pub(super) fn alternatives(
    requested: TimeBlock,
    count: usize,
    zone: Tz,
    hours: Hours,
    mut busy: Vec<TimeBlock>,
    now: DateTime<Utc>,
) -> Suggestions {
    let mut result = Suggestions::default();
    let Some(run) = combined(requested, count) else {
        return result;
    };
    let duration = run.end - run.start;
    let first = requested.end - requested.start;
    let day = requested.start.with_timezone(&zone).date_naive();
    let today = now.with_timezone(&zone).date_naive();
    let earliest = now.duration_round_up(TimeDelta::minutes(15)).unwrap_or(now);
    busy.sort_unstable_by_key(|b| b.start);
    for offset in 0..=DAYS {
        let Some(date) = day.max(today).checked_add_signed(TimeDelta::days(offset)) else {
            break;
        };
        let Some(window) = hours.window(date, zone) else {
            continue;
        };
        let mut start = window.start.max(earliest);
        let mut earlier = Vec::new();
        // A zero-length marker also checks the gap at the end of the day.
        for block in busy.iter().copied().chain([TimeBlock {
            start: window.end,
            end: window.end,
        }]) {
            if start >= window.end {
                break;
            }
            if block.end <= start {
                continue;
            }
            let stop = window.end.min(block.start);
            if date == day {
                result.longest = result.longest.max(stop - start);
                // A long free morning must not consume all three suggestions
                // before an afternoon request is even considered. Bound the
                // fallback loop for sub-minute durations.
                let mut fallback = start;
                while earlier.len() < 3 && fallback < requested.start && stop - fallback >= duration
                {
                    earlier.push(TimeBlock {
                        start: fallback,
                        end: fallback + first,
                    });
                    fallback += duration;
                }
                start = start.max(requested.start.min(stop));
            }
            while stop - start >= duration {
                result.slots.push(TimeBlock {
                    start,
                    end: start + first,
                });
                if result.slots.len() == 3 {
                    return result;
                }
                if date != day {
                    break;
                }
                start += duration;
            }
            if date != day && result.slots.last().is_some_and(|s| s.start >= window.start) {
                break;
            }
            start = start.max(block.end);
        }
        result
            .slots
            .extend(earlier.into_iter().take(3 - result.slots.len()));
        if !result.slots.is_empty() && date == day {
            break;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono_tz::{America::New_York, Asia::Shanghai};
    fn at(start: i64, end: i64) -> TimeBlock {
        let midnight: DateTime<Utc> = "2026-12-21T00:00:00+08:00".parse().unwrap();
        TimeBlock {
            start: midnight + TimeDelta::minutes(start),
            end: midnight + TimeDelta::minutes(end),
        }
    }

    #[test]
    fn moving_a_later_segment_preserves_the_first_and_vacates_only_the_exact_original() {
        let prior = Id::from_u128(1);
        let work = Id::from_u128(2);
        let first = at(540, 600);
        let last = at(840, 900);
        let items = [WorkItem {
            id: prior,
            home: Id::from_u128(3),
            rev: 1,
            title: "前置".into(),
            status: Default::default(),
            inbox: false,
            due: None,
            block: Some(first),
            extra_blocks: vec![last],
            execution: Default::default(),
        }];
        let moved = |old: &str, end: &str, to: &str, until: &str| PlanRow {
            id: prior,
            selected: true,
            title: String::new(),
            before: String::new(),
            after: String::new(),
            edit: Edit::Schedule {
                target: prior.to_string(),
                revision: None,
                replace: Some(parse_block(old, end, Shanghai).unwrap()),
                start: to.to_owned(),
                end: until.to_owned(),
                preview: false,
            },
        };
        let mut rows = vec![moved(
            "2026-12-21 14:00",
            "15:00",
            "2026-12-21 11:00",
            "12:00",
        )];
        let limits = |lines: &[PlanRow], edge| {
            let mut result = Limits::default();
            result.apply_dependencies(
                work,
                &[],
                BTreeSet::from([edge]),
                lines,
                CalendarItems::new(&[], true, Some(&items)),
                Shanghai,
            );
            result
        };
        assert_eq!(limits(&rows, (work, prior)).after, Some(at(660, 720).end));
        assert_eq!(limits(&rows, (prior, work)).before, Some(first.start));
        rows.push(moved(
            "2026-12-21 09:00",
            "10:00",
            "2026-12-21 16:00",
            "17:00",
        ));
        assert_eq!(limits(&rows, (work, prior)).after, Some(at(960, 1020).end));
        assert_eq!(
            limits(&rows, (prior, work)).before,
            Some(at(660, 720).start)
        );
        let editing = PlanTimes::new(&rows, Some(0), Shanghai);
        assert_eq!(editing.retained(&items[0]).count(), 0);
        assert_eq!(editing.added, [(prior, at(960, 1020))]);
        rows[0].selected = false;
        assert_eq!(limits(&rows, (prior, work)).before, Some(last.start));
    }

    #[test]
    fn selected_dependency_changes_bound_both_ends_of_a_draft_schedule() {
        let prior = Id::from_u128(1);
        let work = Id::from_u128(2);
        let items = [(prior, at(840, 900)), (work, at(960, 1020))].map(|(id, block)| WorkItem {
            extra_blocks: vec![],
            execution: Default::default(),
            id,
            home: Id::from_u128(3),
            rev: 1,
            title: "同名工作".into(),
            status: mcbtodo_client::model::WorkItemStatus::Todo,
            inbox: false,
            due: None,
            block: Some(block),
        });
        let calendar = CalendarItems::new(&[], true, Some(&items));
        let limits = |id, exists, rows: &[PlanRow]| {
            let edges = if exists {
                BTreeSet::from([(work, prior)])
            } else {
                BTreeSet::new()
            };
            let mut result = Limits::default();
            result.apply_dependencies(id, &[], edges, rows, calendar, Shanghai);
            result
        };
        let change = |selected, add| PlanRow {
            id: work,
            title: String::new(),
            selected,
            edit: Edit::Dependency {
                target: work.to_string(),
                revision: None,
                prerequisite: prior.to_string(),
                add,
            },
            before: String::new(),
            after: String::new(),
        };

        let add = [change(true, true)];
        let after = limits(work, false, &add);
        assert!(!after.allows(at(600, 660), Shanghai));
        assert!(after.allows(at(900, 960), Shanghai));
        assert_eq!(limits(prior, false, &add).before, Some(at(960, 1020).start));
        let remove = [change(true, false)];
        assert!(limits(work, true, &remove).allows(at(600, 660), Shanghai));
        assert_eq!(limits(prior, true, &remove).before, None);
        for exists in [false, true] {
            let skipped = [change(false, !exists)];
            assert_eq!(limits(work, exists, &skipped).after.is_some(), exists);
        }

        let moved = PlanRow {
            id: prior,
            edit: Edit::Schedule {
                target: prior.to_string(),
                revision: None,
                start: "2026-12-21 09:00".into(),
                end: "10:00".into(),
                replace: Some(parse_block("2026-12-21 14:00", "15:00", Shanghai).unwrap()),
                preview: false,
            },
            ..change(true, true)
        };
        let both = [moved, change(true, true)];
        assert_eq!(limits(work, false, &both).after, Some(at(540, 600).end));
    }

    #[test]
    fn sleep_is_excluded_at_both_ends_except_for_an_explicit_full_day() {
        let h = Hours::default();
        assert!(h.contains(at(420, 1380), Shanghai));
        assert!(!h.contains(at(419, 450), Shanghai));
        assert!(!h.contains(at(1350, 1381), Shanghai));
        assert!(!h.contains(at(1350, 1441), Shanghai));
        let all = Hours {
            start: 0,
            end: 1440,
        };
        assert!(all.contains(at(0, 1440), Shanghai));
        assert!(!all.contains(at(0, 1441), Shanghai));
    }

    #[test]
    fn slots_respect_open_ends_merged_reservations_and_the_day_boundary() {
        let request = at(600, 660);
        assert!(!overlaps(request, at(540, 600)));
        assert!(!overlaps(request, at(660, 720)));
        let busy = vec![at(735, 780), at(600, 630), at(590, 675), at(660, 690)];
        let search =
            |busy| alternatives(request, 1, Shanghai, Hours::default(), busy, at(0, 1).start);
        assert_eq!(
            search(busy).slots,
            [at(780, 840), at(840, 900), at(900, 960)]
        );
        assert_eq!(search(vec![at(0, 1320)]).slots, [at(1320, 1380)]);
        let almost = search(vec![at(0, 1321)]);
        assert_eq!(almost.longest.num_minutes(), 59);
        assert_eq!(almost.slots[0], at(1860, 1920));
    }

    #[test]
    fn a_long_morning_does_not_displace_valid_afternoon_suggestions() {
        let found = alternatives(
            at(840, 900),
            1,
            Shanghai,
            Hours::default(),
            vec![at(870, 930)],
            at(0, 1).start,
        );
        assert_eq!(found.slots, [at(930, 990), at(990, 1050), at(1050, 1110)]);
    }

    #[test]
    fn a_full_four_weeks_defers_work_without_displacing_meals_or_sleep() {
        let busy: Vec<_> = (0..28)
            .flat_map(|n| {
                let d = n * 1440;
                [
                    at(d + 420, d + 720),
                    at(d + 720, d + 810),
                    at(d + 810, d + 1140),
                    at(d + 1140, d + 1380),
                ]
            })
            .collect();
        let suggestions = alternatives(
            at(720, 780),
            1,
            Shanghai,
            Hours::default(),
            busy.clone(),
            at(0, 1).start,
        );
        assert_eq!(suggestions.longest, TimeDelta::zero());
        assert_eq!(
            suggestions.slots,
            [28, 29, 30].map(|n| at(n * 1440 + 420, n * 1440 + 480))
        );
        for slot in suggestions.slots {
            assert!(!busy.iter().any(|&b| overlaps(slot, b)));
        }
    }

    #[test]
    fn dependency_warnings_only_format_the_titles_that_are_visible() {
        let mut rows = crate::desk::ui::graph::tests::fixture(2, &[]);
        rows[0].item.title = "**审阅**".into();
        rows[1].item.title = "[终稿](file:///missing)".into();
        let limits = Limits {
            after: Some(at(510, 570).end),
            before: Some(at(630, 690).start),
            after_work: Some(rows[0].item.id),
            before_work: Some(rows[1].item.id),
            ..Default::default()
        };
        let shown = limits.notes(None, Shanghai, &rows);
        assert_eq!(
            shown,
            [
                "前置「审阅」 12/21 09:30 结束",
                "后续「终稿」 12/21 10:30 开始"
            ]
        );
        assert_eq!(
            limits.notes(None, Shanghai, &rows[..1])[1],
            "后续 12/21 10:30 开始"
        );
        assert_eq!(rows[1].item.title, "[终稿](file:///missing)");
    }

    #[test]
    fn deadlines_and_dependencies_exclude_late_slots_but_allow_touching_edges() {
        let limits = Limits {
            after: Some(at(510, 570).end),
            before: Some(at(630, 690).start),
            due: Some("2026-12-21".parse().unwrap()),
            project: Some("2026-12-25".parse().unwrap()),
            ..Default::default()
        };
        assert!(limits.allows(at(570, 630), Shanghai));
        assert!(!limits.allows(at(569, 629), Shanghai));
        assert!(!limits.allows(at(571, 631), Shanghai));
        let late = at(28 * 1440 + 420, 28 * 1440 + 480);
        let notes = limits.notes(Some(late), Shanghai, &[]);
        assert_eq!(notes.len(), 3);
        assert!(notes[0].contains("12/21 10:30"));
        assert!(notes[2].contains("12/25"));
        let mut busy = Vec::new();
        limits.restrict(Shanghai, TimeDelta::zero(), TimeDelta::zero(), &mut busy);
        let find = |busy| {
            alternatives(
                at(600, 660),
                1,
                Shanghai,
                Hours::default(),
                busy,
                at(0, 1).start,
            )
            .slots
        };
        assert_eq!(find(busy.clone()), [at(570, 630)]);
        busy.push(at(570, 630));
        assert!(find(busy).is_empty());
        let mut full = (0..28)
            .map(|n| at(1440 * n + 420, 1440 * n + 1380))
            .collect::<Vec<_>>();
        assert_eq!(find(full.clone())[0], late);
        Limits {
            project: limits.project,
            ..Default::default()
        }
        .restrict(Shanghai, TimeDelta::zero(), TimeDelta::zero(), &mut full);
        assert!(find(full).is_empty());
    }

    #[test]
    fn batches_fit_as_a_whole_and_ignore_elapsed_hours() {
        let first = at(630, 675);
        let hours = Hours {
            start: 510,
            end: 720,
        };
        assert!(!hours.contains(combined(first, 3).unwrap(), Shanghai));
        let found = alternatives(
            first,
            3,
            Shanghai,
            hours,
            vec![at(600, 660)],
            at(590, 591).start,
        );
        assert_eq!(found.longest.num_minutes(), 60);
        let slot = found.slots[0];
        assert_eq!(slot, at(1950, 1995));
        assert_eq!(combined(slot, 3), Some(at(1950, 2085)));
        let today = alternatives(
            first,
            1,
            Shanghai,
            hours,
            vec![at(660, 720)],
            at(590, 591).start,
        );
        assert_eq!(today.slots, [at(600, 645)]);
        assert!(
            alternatives(first, 6, Shanghai, hours, vec![], at(0, 1).start)
                .slots
                .is_empty()
        );
    }

    #[test]
    fn daylight_saving_never_borrows_an_hour_from_the_next_day() {
        let day = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        let hours = Hours {
            start: 0,
            end: 1440,
        };
        let window = hours.window(day, New_York).unwrap();
        assert_eq!(window.end - window.start, TimeDelta::hours(23));
        let requested = adjusted(day, "01:30", "", Choice::Minutes(60), New_York).unwrap();
        let busy = adjusted(day, "00:00", "23:15", Choice::Date(day), New_York).unwrap();
        let found = alternatives(requested, 1, New_York, hours, vec![busy], window.start);
        assert_eq!(found.longest.num_minutes(), 45);
        assert_eq!(found.slots[0].start, window.end);
        assert!(
            Hours {
                start: 150,
                end: 1380
            }
            .window(day, New_York)
            .is_none()
        );
        let fall = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        assert!(
            Hours {
                start: 90,
                end: 1380
            }
            .window(fall, New_York)
            .is_none()
        );
    }
}
