//! The Week projection deliberately omits assignments. Join only already
//! authorized work from the same snapshot, never infer an actor from a title,
//! a scope or a missing row. This is a time hint, not a scheduling constraint.
use super::*;
use mcbtodo_client::desk::{Execution, Performer};

#[derive(Clone, Hash, PartialEq, Eq)]
enum Lane {
    Unassigned,
    Account(Id),
    // Labels are local to the account recording the assignment.
    Label(Id, Performer),
}

fn lane(execution: &Execution) -> Option<Lane> {
    Some(match execution.assignment.executor.as_ref() {
        None => Lane::Unassigned,
        Some(Performer::Me) => Lane::Account(execution.assigned_by?),
        Some(Performer::Member(id)) => Lane::Account(*id),
        Some(label) => Lane::Label(execution.assigned_by?, label.clone()),
    })
}

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub day: NaiveDate,
    pub block: TimeBlock,
    // Row in the same immutable Week. Never used as a write target.
    pub other: usize,
    pub shared: TimeBlock,
}

pub(super) type Hits = HashMap<Id, Vec<Hit>>;

pub(super) fn visible(app: &Workbench, week: &Week) -> Hits {
    let desk = &app.shown;
    if app.read_denied || desk.view.cursor != week.cursor {
        return Hits::new();
    }
    let owned = app.room.visible_env(desk).filter(|e| {
        e.editable && desk.is_owner() && desk.session_id().is_none() && week.scope.is_none()
    });
    let actors: HashMap<_, _> = owned
        .into_iter()
        .flat_map(|env| env.items.iter())
        .chain(desk.view.rows.iter().map(|r| &r.item))
        .map(|item| ((item.id, item.home), &item.execution))
        .collect();
    collect(week, desk.zone, &actors)
}

fn collect(week: &Week, zone: chrono_tz::Tz, actors: &HashMap<(Id, Id), &Execution>) -> Hits {
    let mut lanes = HashMap::<Lane, Vec<_>>::new();
    for (index, row) in week.rows.iter().enumerate() {
        if !row.status.is_active() || row.inbox || row.blocks.is_empty() {
            continue;
        }
        let Some(actor) = actors.get(&(row.id, row.home)).and_then(|e| lane(e)) else {
            continue;
        };
        let slots = lanes.entry(actor).or_default();
        slots.extend(row.blocks.iter().copied().map(|b| (index, b)));
    }
    let mut hits = Hits::new();
    for slots in lanes.values_mut() {
        slots.sort_unstable_by_key(|(i, b)| (b.start, b.end, week.rows[*i].id));
        for day in week.monday.iter_days().take(7) {
            let Some(axis) = calendar::DayAxis::new(day, zone) else {
                continue;
            };
            // Only the first intersection per work and day is needed. For
            // this chronological sweep the furthest live endpoint suffices.
            // An earlier interval of the same work already covers any other
            // still-active interval that the current slot can meet.
            let mut longest: Option<(usize, TimeBlock, TimeBlock)> = None;
            for &(index, block) in slots.iter() {
                let Some(span) = axis.clip(block) else {
                    continue;
                };
                if let Some((prev, previous, prior)) = longest
                    && week.rows[prev].id != week.rows[index].id
                    && span.start < prior.end
                {
                    let shared = TimeBlock {
                        start: span.start,
                        end: span.end.min(prior.end),
                    };
                    for (key, block, other) in [(index, block, prev), (prev, previous, index)] {
                        let list = hits.entry(week.rows[key].id).or_default();
                        if list.last().is_none_or(|h| h.day != day) {
                            list.push(Hit {
                                day,
                                block,
                                other,
                                shared,
                            });
                        }
                    }
                }
                if longest.is_none_or(|(_, _, prior)| span.end > prior.end) {
                    longest = Some((index, block, span));
                }
            }
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::super::tests::{date, snapshot, work};
    use super::*;
    use chrono_tz::Asia::Shanghai;

    #[test]
    fn distinct_people_missing_authority_and_repeated_self_do_not_intersect() {
        let slot = [("2026-12-30T06:00:00Z", "2026-12-30T07:00:00Z")];
        let mut one = work(1, Some(date("2026-12-30")), &slot);
        one.blocks.push(one.blocks[0]);
        let mut two = one.clone();
        two.id = Id::from_u128(2);
        let mut week = snapshot(vec![one.clone(), two.clone()]);
        let mut first = Execution::default();
        first.assignment.executor = Some(Performer::Me);
        first.assigned_by = Some(Id::from_u128(30));
        let mut other = first.clone();
        other.assigned_by = Some(Id::from_u128(31));
        let hits = |week: &Week, second: &Execution| {
            collect(
                week,
                Shanghai,
                &HashMap::from([((one.id, one.home), &first), ((two.id, two.home), second)]),
            )
        };
        assert!(hits(&week, &other).is_empty());
        assert!(
            collect(
                &week,
                Shanghai,
                &HashMap::from([((one.id, one.home), &first)])
            )
            .is_empty()
        );
        other.assignment.executor = Some(Performer::Member(first.assigned_by.unwrap()));
        assert_eq!(hits(&week, &other).len(), 2);
        week.rows[1].status = mcbtodo_client::model::WorkItemStatus::Completed;
        assert!(hits(&week, &other).is_empty());
    }

    #[test]
    fn half_open_cross_year_and_later_occurrence_keep_one_row_per_work() {
        let yesterday = date("2026-12-31");
        let today = date("2027-01-01");
        let week = snapshot(vec![
            work(
                1,
                Some(yesterday),
                &[("2026-12-31T15:00:00Z", "2026-12-31T16:15:00Z")],
            ),
            work(
                2,
                Some(yesterday),
                &[
                    ("2026-12-31T11:00:00Z", "2026-12-31T12:00:00Z"),
                    ("2026-12-31T16:00:00Z", "2026-12-31T16:15:00Z"),
                ],
            ),
            work(
                3,
                Some(today),
                &[("2026-12-31T16:15:00Z", "2026-12-31T17:00:00Z")],
            ),
        ]);
        let unassigned = Execution::default();
        let actors = week
            .rows
            .iter()
            .map(|r| ((r.id, r.home), &unassigned))
            .collect();
        let hits = collect(&week, Shanghai, &actors);
        assert_eq!(hits.len(), 2);
        let groups = days::groups(&week, Show::Overlap, today, Shanghai, &hits);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].day, Some(today));
        assert_eq!(groups[0].items.len(), 2);
        assert_eq!(
            groups[0].items[1].slots.first().copied(),
            Some(week.rows[1].blocks[1])
        );
        assert_eq!(hits[&week.rows[0].id][0].shared, week.rows[1].blocks[1]);
        assert_eq!(hits[&week.rows[0].id][0].other, 1);
        assert!(
            days::groups(&week, Show::Today, yesterday, Shanghai, &hits)[0]
                .items
                .iter()
                .all(|x| x.overlap.is_none())
        );
    }

    #[test]
    fn multiple_conflicts_on_two_days_show_first_intersection_per_day_and_work() {
        let first = date("2026-12-31");
        let next = date("2027-01-01");
        let week = snapshot(vec![
            work(
                1,
                Some(first),
                &[
                    ("2026-12-31T01:00:00Z", "2026-12-31T02:00:00Z"),
                    ("2026-12-31T04:00:00Z", "2026-12-31T05:00:00Z"),
                    ("2026-12-31T15:00:00Z", "2026-12-31T18:00:00Z"),
                ],
            ),
            work(
                2,
                Some(first),
                &[
                    ("2026-12-31T04:30:00Z", "2026-12-31T05:30:00Z"),
                    ("2026-12-31T15:30:00Z", "2026-12-31T17:00:00Z"),
                ],
            ),
            work(
                3,
                Some(first),
                &[("2026-12-31T15:45:00Z", "2026-12-31T16:00:00Z")],
            ),
        ]);
        let actor = Execution::default();
        let actors = week.rows.iter().map(|r| ((r.id, r.home), &actor)).collect();
        let hits = collect(&week, Shanghai, &actors);
        let one = &hits[&week.rows[0].id];
        assert_eq!(one.len(), 2);
        assert_eq!(one[0].block, week.rows[0].blocks[1]);
        assert_eq!(one[0].shared.start, week.rows[1].blocks[0].start);
        assert_eq!(one[1].shared.start, week.rows[2].blocks[0].end);
        let groups = days::groups(&week, Show::Overlap, next, Shanghai, &hits);
        assert_eq!(days::count(&groups), 3);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].items.len(), 3);
        assert_eq!(groups[1].items.len(), 2);
        for g in groups {
            assert!(
                g.items
                    .iter()
                    .all(|e| Some(e.overlap.unwrap().day) == g.day)
            );
        }
    }
}
