//! Layout over the authorized snapshot. Keep WeekRow intact so that checking
//! a choice against the next read compares the original data, not UI order.
use super::*;
use chrono_tz::Tz;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(super) enum Show {
    #[default]
    All,
    Today,
    Active,
    Overdue,
    Overlap,
}

impl Show {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Today => "今天",
            Self::Active => "未完成",
            Self::Overdue => "已逾期",
            Self::Overlap => "重叠",
        }
    }
}

pub(super) fn overdue(row: &WeekRow, today: NaiveDate) -> bool {
    row.status.is_active() && row.due.is_some_and(|due| due < today)
}

pub(super) fn weekday(day: NaiveDate) -> &'static str {
    ["周一", "周二", "周三", "周四", "周五", "周六", "周日"]
        [day.weekday().num_days_from_monday() as usize]
}

pub(super) struct Entry<'a> {
    pub row: &'a WeekRow,
    pub day: Option<NaiveDate>,
    pub slots: Vec<TimeBlock>,
    pub overlap: Option<overlap::Hit>,
}

pub(super) struct Group<'a> {
    pub day: Option<NaiveDate>,
    pub items: Vec<Entry<'a>>,
}

impl Group<'_> {
    pub(super) fn title(&self, today: NaiveDate) -> String {
        let Some(day) = self.day else {
            return "待安排".into();
        };
        let date = format!("{}  {}", weekday(day), day.format("%m/%d"));
        if day == today {
            format!("今天 · {date}")
        } else if day < today {
            format!("{date} · 已过")
        } else {
            date
        }
    }
}

pub(super) fn count(groups: &[Group<'_>]) -> usize {
    groups
        .iter()
        .flat_map(|g| g.items.iter().map(|e| e.row.id))
        .collect::<HashSet<_>>()
        .len()
}

pub(super) fn groups<'a>(
    week: &'a Week,
    show: Show,
    today: NaiveDate,
    zone: Tz,
    hits: &overlap::Hits,
) -> Vec<Group<'a>> {
    let mut seen = HashSet::new();
    let mut days = BTreeMap::<_, Vec<_>>::new();
    let axes: Vec<_> = week
        .monday
        .iter_days()
        .take(7)
        .filter(|&d| d <= week.through && (show != Show::Today || d == today))
        .map(|d| (d, calendar::DayAxis::new(d, zone)))
        .collect();
    for r in &week.rows {
        if !seen.insert(r.id)
            || show == Show::Active && !r.status.is_active()
            || show == Show::Overdue && !overdue(r, today)
        {
            continue;
        }
        // Only the service knows which carry-over rows belong in this week.
        if r.first_day.is_none() {
            if !matches!(show, Show::Today | Show::Overlap) {
                days.entry((true, None)).or_default().push(Entry {
                    row: r,
                    day: None,
                    slots: Vec::new(),
                    overlap: None,
                });
            }
            continue;
        }
        for &(day, axis) in &axes {
            let overlap = hits
                .get(&r.id)
                .and_then(|v| v.iter().find(|h| h.day == day))
                .copied();
            if show == Show::Overlap && overlap.is_none() {
                continue;
            }
            let mut slots: Vec<_> = r
                .blocks
                .iter()
                .copied()
                .filter(|&b| axis.and_then(|a| a.clip(b)).is_some())
                .collect();
            if slots.is_empty() && r.due != Some(day) {
                continue;
            }
            slots.sort_unstable_by_key(|b| (b.start, b.end));
            slots.dedup();
            days.entry((false, Some(day))).or_default().push(Entry {
                row: r,
                day: Some(day),
                slots,
                overlap,
            });
        }
    }
    days.into_iter()
        .map(|((_, day), mut items)| {
            // Order the conflict filter by the first intersection on this date.
            items.sort_unstable_by_key(|e| {
                let time = if show == Show::Overlap {
                    e.overlap.map(|hit| hit.shared)
                } else {
                    e.slots.first().copied()
                };
                (
                    time.is_none(),
                    time.map(|b| (b.start, b.end)),
                    e.row.due.is_none(),
                    e.row.due,
                    e.row.title.as_str(),
                    e.row.id,
                )
            });
            Group { day, items }
        })
        .collect()
}
