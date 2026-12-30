use super::*;
use chrono_tz::{Asia::Shanghai, UTC};
use mcbtodo_client::model::WorkItemStatus;

pub(super) fn date(s: &str) -> NaiveDate {
    s.parse().unwrap()
}

pub(super) fn work(id: u128, first_day: Option<NaiveDate>, hours: &[(&str, &str)]) -> WeekRow {
    let home = Id::from_u128(101);
    WeekRow {
        id: Id::from_u128(id),
        title: format!("工作 {id}"),
        status: WorkItemStatus::Todo,
        inbox: false,
        home,
        targets: vec![home, Id::from_u128(102)],
        can_draft: true,
        can_write: true,
        due: None,
        blocks: hours
            .iter()
            .map(|(a, b)| TimeBlock {
                start: a.parse().unwrap(),
                end: b.parse().unwrap(),
            })
            .collect(),
        first_day,
    }
}

#[test]
fn weekly_sorts_slots_before_deadlines_without_reordering_the_source() {
    let day = date("2026-12-29");
    let mut due = work(
        3,
        Some(day),
        &[("2026-12-29T16:30:00Z", "2026-12-29T17:00:00Z")],
    );
    due.due = Some(day);
    let late = work(
        1,
        Some(day),
        &[("2026-12-29T11:30:00Z", "2026-12-29T13:00:00Z")],
    );
    let early = work(
        2,
        Some(day),
        &[
            ("2026-12-29T14:00:00Z", "2026-12-29T15:00:00Z"),
            ("2026-12-29T06:00:00Z", "2026-12-29T07:35:00Z"),
        ],
    );
    let rows = [work(4, None, &[]), due, late, early.clone(), early.clone()];
    let week = snapshot(rows.to_vec());
    let groups = days::groups(&week, Show::All, day, Shanghai, &overlap::Hits::new());
    assert_eq!(groups.len(), 3);
    assert_eq!(days::count(&groups), 4);
    assert_eq!(groups[1].items[0].row.id, rows[1].id);
    assert_eq!(groups[0].title(day), "今天 · 周二  12/29");
    assert_eq!(groups[2].day, None);
    let items = &groups[0].items;
    assert_eq!(
        items.iter().map(|i| i.row.id.as_u128()).collect::<Vec<_>>(),
        [2, 1, 3]
    );
    assert_eq!(items[0].slots.first().copied(), Some(early.blocks[1]));
    assert_eq!(items[2].slots.first().copied(), None);
    assert_eq!(rows[3], early);
}

#[test]
fn today_includes_due_and_later_slots_once_but_excludes_midnight_end() {
    let today = date("2027-01-01");
    let prev = Some(today.pred_opt().unwrap());
    let mut deadline = work(4, prev, &[("2026-12-31T10:00:00Z", "2026-12-31T11:00:00Z")]);
    deadline.due = Some(today);
    let rows = [
        work(1, prev, &[("2026-12-31T15:00:00Z", "2026-12-31T16:00:00Z")]),
        work(2, prev, &[("2026-12-31T15:00:00Z", "2026-12-31T16:01:00Z")]),
        work(
            3,
            prev,
            &[
                ("2026-12-31T13:00:00Z", "2026-12-31T14:00:00Z"),
                ("2026-12-31T17:00:00Z", "2026-12-31T18:00:00Z"),
            ],
        ),
        deadline,
    ];
    let week = snapshot(rows.to_vec());
    let groups = days::groups(&week, Show::Today, today, Shanghai, &overlap::Hits::new());
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].day, Some(today));
    let items = &groups[0].items;
    assert_eq!(
        items.iter().map(|i| i.row.id.as_u128()).collect::<Vec<_>>(),
        [2, 3, 4]
    );
    assert_eq!(items[1].slots.first().copied(), Some(rows[2].blocks[1]));
    assert_eq!(items[2].slots.first().copied(), None);
}

#[test]
fn repeated_local_clock_preserves_elapsed_order() {
    let day = date("2026-11-01");
    let rows = [
        work(
            1,
            Some(day),
            &[("2026-11-01T06:15:00Z", "2026-11-01T06:25:00Z")],
        ),
        work(
            2,
            Some(day),
            &[("2026-11-01T05:40:00Z", "2026-11-01T05:55:00Z")],
        ),
    ];
    let mut week = snapshot(rows.to_vec());
    week.monday = calendar::monday(day);
    week.through = day;
    let groups = days::groups(
        &week,
        Show::Today,
        day,
        chrono_tz::America::New_York,
        &overlap::Hits::new(),
    );
    assert_eq!(groups[0].items[0].row.id, rows[1].id);
}

#[test]
fn past_schedule_is_not_a_missed_deadline() {
    let today = date("2027-01-02");
    let mut overdue = work(1, None, &[]);
    overdue.due = today.pred_opt();
    let mut done = overdue.clone();
    done.id = Id::from_u128(2);
    done.status = WorkItemStatus::Completed;
    let mut current = work(
        3,
        today.pred_opt(),
        &[("2027-01-01T10:00:00Z", "2027-01-01T11:00:00Z")],
    );
    current.due = Some(today);
    let rows = [overdue, done, current];
    let week = snapshot(rows.to_vec());
    let groups = days::groups(&week, Show::Overdue, today, UTC, &overlap::Hits::new());
    assert_eq!(groups.len(), 1);
    assert_eq!(groups[0].items.len(), 1);
    assert_eq!(groups[0].items[0].row.id, rows[0].id);
    let active = days::groups(&week, Show::Active, today, UTC, &overlap::Hits::new());
    assert_eq!(active[0].title(today), "周五  01/01 · 已过");
    assert_eq!(active[2].items.len(), 1);
}

pub(super) fn snapshot(rows: Vec<WeekRow>) -> Week {
    Week {
        cursor: Cursor {
            root: Id::from_u128(123),
            epoch: Id::from_u128(456),
            seq: 5,
            digest: String::new(),
        },
        monday: date("2026-12-28"),
        through: date("2027-01-03"),
        timezone: "Asia/Shanghai".into(),
        scope: None,
        names: BTreeMap::new(),
        rows,
    }
}

#[test]
fn filters_and_folds_keep_each_choice_and_another_week_cannot_take_them() {
    let first = work(1, None, &[]);
    let second = work(2, None, &[]);
    let mut planner = Planner::default();
    let week = snapshot(vec![first.clone(), second.clone()]);
    planner.accept(week.clone());
    planner.pick(first.id, week.monday);
    planner.pick(second.id, week.through);
    planner.choices.get_mut(&second.id).unwrap().scope = second.targets[1];
    planner.expanded = Some(Expand::Due(second.id, None));
    pane::toggle_hidden(&mut planner.hidden, None);
    let expected = planner.groups();
    assert_eq!(expected.len(), 2);
    assert!(!planner.can_visit(date("2026-12-27")));
    assert!(!planner.can_visit(date("2027-01-04")));
    assert!(planner.can_visit(date("2027-01-02")));
    planner.filter(Show::Today);
    assert!(planner.hidden.is_empty() && planner.expanded.is_none());
    planner.filter(Show::All);
    assert_eq!(planner.groups(), expected);
    planner.display = None;
    planner.accept(week.clone());
    assert_eq!(planner.groups(), expected);
    planner.submitted(first.home, &[(first.id, week.monday)]);
    assert_eq!(
        planner.groups()[&second.targets[1]],
        [(second.id, week.through)]
    );
    assert_eq!(planner.choices.len(), 1);
    planner.pick(second.id, week.through);
    assert!(planner.choices.is_empty() && planner.can_visit(date("2027-01-04")));
}

#[test]
fn only_authorized_targets_survive_reopening() {
    let mut item = work(1, None, &[]);
    item.can_write = false;
    item.targets.remove(0);
    let mut planner = Planner::default();
    let mut week = snapshot(vec![item.clone()]);
    planner.accept(week.clone());
    planner.pick(item.id, week.monday);
    assert_eq!(planner.choices[&item.id].scope, item.targets[0]);
    week.rows[0].can_draft = false;
    planner.accept(week.clone());
    assert_eq!(planner.removed, 1);
    assert!(planner.choices.is_empty());
    planner.pick(item.id, week.monday);
    assert!(planner.choices.is_empty());
    week.rows[0].can_draft = true;
    planner.accept(week.clone());
    planner.pick(item.id, week.through);
    week.rows[0].targets = vec![item.home];
    planner.accept(week);
    assert!(planner.choices.is_empty());
    assert_eq!(planner.removed, 1);
}

#[test]
fn misses_noops_and_non_draftable_rows_do_not_enter_review() {
    let mut item = work(1, None, &[]);
    item.due = Some(date("2026-12-28"));
    let mut finished = work(2, None, &[]);
    finished.status = WorkItemStatus::Completed;
    let mut inbox = work(3, None, &[]);
    inbox.inbox = true;
    let mut no_scope = work(4, None, &[]);
    no_scope.targets.clear();
    let mut planner = Planner::default();
    let week = snapshot(vec![item.clone(), finished, inbox, no_scope]);
    planner.accept(week.clone());
    for n in 1..=5 {
        planner.pick(Id::from_u128(n), week.monday);
    }
    planner.pick(item.id, date("2027-01-04"));
    assert!(planner.choices.is_empty());
    planner.pick(item.id, week.through);
    planner.pick(item.id, date("2027-01-01"));
    assert_eq!(
        planner.groups()[&item.home],
        [(item.id, date("2027-01-01"))]
    );
    planner.accept(snapshot(vec![]));
    assert!(planner.choices.is_empty());
    assert_eq!(planner.removed, 1);
}

#[test]
fn undated_deadline_and_multiday_slots_keep_distinct_days_and_one_choice() {
    let first = date("2026-12-31");
    let next = date("2027-01-01");
    let end = date("2027-01-02");
    let row = work(
        8,
        Some(first),
        &[
            ("2027-01-01T02:00:00Z", "2027-01-01T03:00:00Z"),
            ("2026-12-31T15:00:00Z", "2026-12-31T16:15:00Z"),
            ("2027-01-01T02:00:00Z", "2027-01-01T03:00:00Z"),
            ("2027-01-01T15:00:00Z", "2027-01-01T16:00:00Z"),
        ],
    );
    let week = snapshot(vec![row.clone(), work(9, None, &[])]);
    let groups = days::groups(&week, Show::All, end, Shanghai, &overlap::Hits::new());
    assert_eq!(
        groups.iter().map(|g| g.day).collect::<Vec<_>>(),
        [Some(first), Some(next), None]
    );
    assert_eq!(groups[0].items[0].slots, [row.blocks[1]]);
    assert_eq!(
        groups[1].items[0].slots,
        [row.blocks[1], row.blocks[0], row.blocks[3]]
    );
    assert_eq!(days::count(&groups), 2);
    assert!(days::groups(&week, Show::Overdue, end, Shanghai, &overlap::Hits::new()).is_empty());
    let mut planner = Planner::default();
    planner.accept(week.clone());
    planner.pick(row.id, first);
    planner.pick(row.id, end);
    assert_eq!(planner.groups()[&row.home], [(row.id, end)]);
    assert!(planner.can_open_scope(row.home, row.home));
    assert!(!planner.can_open_scope(row.home, row.targets[1]));
    assert!(planner.can_open_day(next));
    assert!(!planner.can_open_day(date("2027-01-04")));
    planner.display = None;
    assert!(!planner.can_open_day(next));
    planner.accept(week);
    assert_eq!(planner.groups()[&row.home], [(row.id, end)]);
    planner.pick(row.id, end);
    assert!(planner.can_open_scope(row.home, row.targets[1]));
}

#[test]
fn daily_order_reverses_after_midnight_without_retargeting_a_choice() {
    let before = date("2026-12-31");
    let after = date("2027-01-01");
    let split = work(
        1,
        Some(before),
        &[
            ("2026-12-31T01:00:00Z", "2026-12-31T02:00:00Z"),
            ("2027-01-01T01:00:00Z", "2027-01-01T02:00:00Z"),
        ],
    );
    let carry = work(
        2,
        Some(before),
        &[("2026-12-31T15:00:00Z", "2026-12-31T17:00:00Z")],
    );
    let week = snapshot(vec![carry.clone(), split.clone()]);
    let groups = days::groups(&week, Show::All, after, Shanghai, &overlap::Hits::new());
    let order = |g: &days::Group<'_>| g.items.iter().map(|e| e.row.id).collect::<Vec<_>>();
    assert_eq!(order(&groups[0]), [split.id, carry.id]);
    assert_eq!(order(&groups[1]), [carry.id, split.id]);

    let mut planner = Planner::default();
    planner.accept(week.clone());
    planner.pick(groups[0].items[0].row.id, before);
    let target = split.targets[1];
    planner.choices.get_mut(&split.id).unwrap().scope = target;
    pane::toggle_hidden(&mut planner.hidden, Some(before));
    let day = groups[1].day.unwrap();
    let chosen = planner.groups();
    pane::toggle_hidden(&mut planner.hidden, Some(day));
    assert!(planner.is_open() && planner.can_open_day(day));
    assert!(planner.hidden.contains(&Some(day)));
    assert_eq!(planner.groups(), chosen);
    planner.display = None;
    assert!(!planner.can_open_day(day));
    planner.accept(week.clone());
    assert_eq!(planner.groups(), chosen);
    planner.pick(groups[1].items[1].row.id, day);
    assert_eq!(
        planner.groups(),
        BTreeMap::from([(target, vec![(split.id, after)])])
    );
}
