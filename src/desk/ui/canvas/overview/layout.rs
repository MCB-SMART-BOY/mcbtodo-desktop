//! One node per visible work item, including work with no dates or neighbours.
use super::*;
use chrono::{DateTime, Datelike, NaiveDate, Timelike, Utc};
use std::collections::{BTreeSet, HashMap};

#[derive(Default)]
pub(super) struct Chart {
    pub nodes: Vec<Dot>,
    pub bands: Vec<Band>,
    pub links: Vec<(usize, usize)>,
    pub ticks: Vec<(f32, String)>,
}

#[derive(Clone, Copy)]
pub(super) struct Dot {
    pub row: usize,
    pub band: usize,
    pub x: f32,
    pub y: f32,
}

pub(super) struct Band {
    pub name: String,
    pub count: usize,
    pub y: f32,
    pub height: f32,
    pub family: usize,
}

pub(super) fn start(row: &Row) -> Option<DateTime<Utc>> {
    row.item.blocks().map(|block| block.start).min()
}

// Position by elapsed time, label in the desk's zone. Budget for the width
// of a year/month or day label even when the last one is clamped at the edge.
const LABEL: f32 = 46.;

fn axis(
    zone: chrono_tz::Tz,
    first: DateTime<Utc>,
    last: DateTime<Utc>,
    left: f32,
    span: f32,
    ticks: &mut Vec<(f32, String)>,
) -> impl Fn(DateTime<Utc>) -> f32 + use<> {
    let elapsed = (last - first).num_milliseconds();
    let x = move |date: DateTime<Utc>| {
        let fraction = if elapsed == 0 {
            0.5
        } else {
            (date - first).num_milliseconds() as f32 / elapsed as f32
        };
        left + span * fraction
    };
    let begin = first.with_timezone(&zone);
    let end = last.with_timezone(&zone);
    let mut mark = |at: DateTime<Utc>, label: String| {
        let pos = x(at.max(first));
        if ticks.last().is_none_or(|(prev, _)| pos - prev >= LABEL) {
            ticks.push((pos, label));
            true
        } else {
            false
        }
    };
    let day = begin.date_naive();
    if day == end.date_naive() {
        mark(first, begin.format("%m/%d").to_string());
        for hour in begin.hour() + 1..=end.hour() {
            if let Some(at) = day
                .and_hms_opt(hour, 0, 0)
                .and_then(|d| d.and_local_timezone(zone).earliest())
            {
                mark(at.to_utc(), format!("{hour:02}:00"));
            }
        }
        return x;
    }
    let days = (end.date_naive() - day).num_days();
    if days <= 31 {
        for date in day.iter_days().take((days + 1) as usize) {
            if let Some(at) = date
                .and_hms_opt(0, 0, 0)
                .and_then(|d| d.and_local_timezone(zone).earliest())
            {
                mark(at.to_utc(), date.format("%m/%d").to_string());
            }
        }
        return x;
    }
    let from = begin.year() * 12 + begin.month0() as i32;
    let to = end.year() * 12 + end.month0() as i32;
    let columns = (span / LABEL).floor().max(1.) as usize;
    let step = ((to - from + 1) as usize).div_ceil(columns);
    let mut previous_year = None;
    for index in (from..=to).step_by(step) {
        let year = index.div_euclid(12);
        let m = index.rem_euclid(12) as u32 + 1;
        let Some(at) = NaiveDate::from_ymd_opt(year, m, 1)
            .and_then(|d| d.and_hms_opt(0, 0, 0))
            .and_then(|d| d.and_local_timezone(zone).earliest())
        else {
            continue;
        };
        let label = if previous_year != Some(year) {
            format!("{:02}/{m:02}", year.rem_euclid(100))
        } else {
            format!("{m}月")
        };
        if mark(at.to_utc(), label) {
            previous_year = Some(year);
        }
    }
    x
}

// With no time to position a task by, put prerequisites before their
// dependents, even across different bands. Never infer a date from this order.
fn undated_positions(rows: &[Row], dates: &[Option<DateTime<Utc>>]) -> Vec<f32> {
    let index: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .filter(|(i, r)| !r.item.inbox && dates[*i].is_none())
        .map(|(i, r)| (r.item.id, i))
        .collect();
    let mut incoming = vec![0usize; rows.len()];
    let mut outgoing = vec![Vec::new(); rows.len()];
    let mut ready = BTreeSet::new();
    for (&id, &to) in &index {
        for from in rows[to].requires.iter().filter_map(|id| index.get(id)) {
            incoming[to] += 1;
            outgoing[*from].push(to);
        }
        if incoming[to] == 0 {
            ready.insert((id, to));
        }
    }
    let mut order = Vec::with_capacity(index.len());
    while let Some((_, i)) = ready.pop_first() {
        order.push(i);
        for &to in &outgoing[i] {
            incoming[to] -= 1;
            if incoming[to] == 0 {
                ready.insert((rows[to].item.id, to));
            }
        }
    }
    // A malformed cycle must not make tasks vanish or hang the renderer.
    order.extend(
        incoming
            .iter()
            .enumerate()
            .filter_map(|(i, &n)| (n > 0).then_some(i)),
    );
    let mut positions = vec![0.; rows.len()];
    for (j, i) in order.into_iter().enumerate() {
        positions[i] = (j as f32 + 0.5) / index.len() as f32;
    }
    positions
}

// For each track, the previous point must be at least one marker away.
// The largest sliding window gives that track count in a single pass,
// including bursts at the exact same timestamp. Zoom can then separate them.
fn stagger(dots: &mut [Dot], top: f32, bottom: f32) {
    let mut first = 0;
    let mut tracks = 1;
    for (j, dot) in dots.iter().enumerate() {
        while dot.x - dots[first].x >= 10. {
            first += 1;
        }
        tracks = tracks.max(j - first + 1);
    }
    for (j, dot) in dots.iter_mut().enumerate() {
        let f = if tracks == 1 {
            0.5
        } else {
            (j % tracks) as f32 / (tracks - 1) as f32
        };
        dot.y = top + (bottom - top).max(0.) * f;
    }
}

impl Chart {
    // Only label sparse diagrams. Never let a caption cover another marker
    // or compete with it as a click target.
    pub(super) fn labels(
        &self,
        rows: &[Row],
        width: f32,
        height: f32,
        zoom: f32,
    ) -> Vec<(usize, gpui_kit::Bounds<Pixels>)> {
        use gpui_kit::{Bounds, size};
        let mut labels: Vec<(usize, Bounds<Pixels>)> = Vec::new();
        if self.nodes.len() > 48 {
            return labels;
        }
        for (i, node) in self.nodes.iter().enumerate() {
            // Measure the visible label, never the link destination or markup.
            let text = crate::reading::plain(&rows[node.row].item.title);
            let w = (text
                .chars()
                .take(22)
                .map(|c| if c.is_ascii() { 8. } else { 14. })
                .sum::<f32>()
                + 12.)
                .min(166.)
                .min(width);
            let x = (node.x * zoom - w * 0.5).clamp(0., width - w);
            for delta in [11., -33., 37., -59.] {
                let y = node.y * zoom + delta;
                if y < 1. || y + 22. > height {
                    continue;
                }
                let rect = Bounds::new(point(px(x), px(y)), size(px(w), px(22.)));
                if labels
                    .iter()
                    .any(|(_, prev)| prev.dilate(px(2.)).intersects(&rect))
                    || self.nodes.iter().any(|other| {
                        rect.dilate(px(9.))
                            .contains(&point(px(other.x * zoom), px(other.y * zoom)))
                    })
                {
                    continue;
                }
                labels.push((i, rect));
                break;
            }
        }
        labels
    }

    #[cfg(test)]
    fn new(desk: &Desk, width: f32, height: f32) -> Self {
        Self::from_rows(desk, &desk.view.rows, width, height)
    }

    pub(super) fn from_rows(desk: &Desk, rows: &[Row], width: f32, height: f32) -> Self {
        let mut chart = Chart::default();
        let mut homes = HashMap::<Id, Vec<usize>>::new();
        let mut dates = Vec::with_capacity(rows.len());
        for (i, row) in rows.iter().enumerate() {
            dates.push(start(row));
            if !row.item.inbox {
                homes.entry(row.item.home).or_default().push(i);
            }
        }
        if homes.is_empty() {
            return chart;
        }

        // A collected task may live outside the selected subtree. Walk only the
        // available directory and stop at the first child of the selected scope.
        let scopes: HashMap<_, _> = desk
            .scopes
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, (i, s.home)))
            .collect();
        let order = |id: Id| (scopes.get(&id).map_or(usize::MAX, |s| s.0), id);
        let family = |mut id: Id| {
            for _ in 0..scopes.len() {
                let Some(parent) = scopes.get(&id).and_then(|s| s.1) else {
                    break;
                };
                if id == desk.scope || parent == desk.scope {
                    break;
                }
                id = parent;
            }
            id
        };
        let mut groups: Vec<_> = homes
            .into_iter()
            .map(|(home, jobs)| (family(home), home, jobs))
            .collect();
        groups.sort_by_key(|(top, home, _)| (order(*top), order(*home)));

        let mut planned = groups
            .iter()
            .flat_map(|(_, _, jobs)| jobs.iter().filter_map(|&i| dates[i]));
        let mut low = planned.next();
        let mut high = low;
        for d in planned {
            low = low.min(Some(d));
            high = high.max(Some(d));
        }
        let unplanned = groups
            .iter()
            .map(|(_, _, jobs)| jobs.iter().filter(|&&i| dates[i].is_none()).count())
            .max()
            .unwrap_or_default();
        let undated = (unplanned > 0).then(|| undated_positions(rows, &dates));
        let pad = (width * 0.5).min(8.);
        let span = (width - 2. * pad).max(0.);
        let reserve = if low.is_none() {
            span
        } else if unplanned > 0 {
            (72. + unplanned as f32 * 2.)
                .min((span * 0.33).max(56.))
                .min(span * 0.5)
        } else {
            0.
        };
        let date_x = low.zip(high).map(|(first, last)| {
            axis(
                desk.zone,
                first,
                last,
                pad,
                span - reserve,
                &mut chart.ticks,
            )
        });
        // Reserve the rightmost label for undated work. Text is clamped
        // to the viewport in the renderer, so test the actual label origins.
        let label_at = |x: f32| (x + 4.).min(width - 40.);
        let unplanned_x = pad + span - reserve / 2.;
        let mut last_label = None;
        chart.ticks.retain(|(x, _)| {
            let left = label_at(*x);
            if last_label.is_some_and(|last| left - last < LABEL)
                || (unplanned > 0 && label_at(unplanned_x) - left < LABEL)
            {
                return false;
            }
            last_label = Some(left);
            true
        });
        if unplanned > 0 {
            chart.ticks.push((unplanned_x, "未排期".into()));
        }

        let count = groups.len() as f32;
        let base = (height * 0.7 / count).min(24.);
        let weight: f32 = groups
            .iter()
            .map(|(_, _, jobs)| (jobs.len() as f32).sqrt())
            .sum();
        let unit = (height - count * base) / weight;
        let mut families = HashMap::new();
        let mut y = 0.;
        for (top, home, mut jobs) in groups {
            jobs.sort_by_key(|&i| (dates[i].is_none(), dates[i], rows[i].item.id));
            let band = chart.bands.len();
            let n = jobs.len();
            let lane = base + unit * (n as f32).sqrt();
            let next = families.len();
            chart.bands.push(Band {
                name: agenda::scope_name(desk, home),
                count: n,
                y,
                height: lane,
                family: *families.entry(top).or_insert(next),
            });
            let scheduled = jobs.partition_point(|&i| dates[i].is_some());
            let begin = chart.nodes.len();
            for row in jobs {
                let x = if let (Some(position), Some(t)) = (&date_x, dates[row]) {
                    position(t)
                } else {
                    let gap = if low.is_some() { reserve.min(10.) } else { 0. };
                    let f = undated.as_ref().map_or(0.5, |p| p[row]);
                    pad + span - reserve + gap + (reserve - gap) * f
                };
                chart.nodes.push(Dot {
                    row,
                    band,
                    x,
                    y: 0.,
                });
            }
            let inset = 8_f32.min(lane * 0.4);
            let inner = (lane * 0.22).min(8.);
            let top = (y + inner).max(inset);
            let bottom = (y + lane - inner).min(height - inset);
            let (dated, undated) = chart.nodes[begin..].split_at_mut(scheduled);
            undated.sort_by(|a, b| a.x.total_cmp(&b.x));
            stagger(dated, top, bottom);
            stagger(undated, top, bottom);
            y += lane;
        }

        let by_id: HashMap<_, _> = chart
            .nodes
            .iter()
            .enumerate()
            .map(|(i, dot)| (rows[dot.row].item.id, i))
            .collect();
        let mut last_target = vec![None; chart.nodes.len()];
        for (to, dot) in chart.nodes.iter().enumerate() {
            for id in &rows[dot.row].requires {
                if let Some(&from) = by_id.get(id)
                    && last_target[from] != Some(to)
                {
                    last_target[from] = Some(to);
                    chart.links.push((from, to));
                }
            }
        }
        chart
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::ui::graph::tests::fixture;
    use mcbtodo_client::model::workspace::{Scope, TimeBlock};
    use std::sync::Arc;

    fn block(start: DateTime<Utc>) -> TimeBlock {
        TimeBlock {
            start,
            end: start + chrono::Duration::minutes(10),
        }
    }

    #[test]
    fn simultaneous_tasks_have_distinct_targets_and_share_their_local_date() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::Asia::Shanghai;
        let mut rows = fixture(18, &[]);
        let t: DateTime<Utc> = "2027-01-31T16:00:00Z".parse().unwrap();
        for r in &mut rows {
            r.item.block = Some(block(t));
        }
        // A later segment can appear before the earliest one in user order.
        rows[0].item.block = Some(block(t + chrono::Duration::days(3)));
        rows[0].item.extra_blocks = vec![block(t)];
        Arc::make_mut(&mut desk.view).rows = rows;
        let chart = Chart::new(&desk, 300., 240.);
        assert_eq!(chart.ticks, [(150., "02/01".into())]);
        assert_eq!(chart.nodes.len(), 18);
        assert!(
            chart
                .nodes
                .windows(2)
                .all(|w| w[0].x == w[1].x && w[1].y - w[0].y > 10.)
        );
    }

    #[test]
    fn markup_does_not_move_a_label_or_change_the_underlying_title() {
        let mut desk = crate::desk::tests::desk();
        let mut rows = fixture(1, &[]);
        rows[0].item.title = "核对字幕".into();
        Arc::make_mut(&mut desk.view).rows = rows;
        let chart = Chart::new(&desk, 480., 200.);
        let plain = chart.labels(&desk.view.rows, 480., 200., 1.);
        assert_eq!(plain.len(), 1);
        let source = "**核对**[字幕](https://example.org/path/to/notes)";
        Arc::make_mut(&mut desk.view).rows[0].item.title = source.into();
        assert_eq!(chart.labels(&desk.view.rows, 480., 200., 1.), plain);
        assert_eq!(desk.view.rows[0].item.title, source);
    }

    #[test]
    fn undated_work_flows_across_bands_in_prerequisite_order() {
        let mut desk = crate::desk::tests::desk();
        let mut rows = fixture(5, &[(4, 1), (1, 0), (1, 0), (3, 1)]);
        rows[1].item.home = Id::from_u128(42);
        rows[2].item.inbox = true;
        Arc::make_mut(&mut desk.view).rows = rows;
        let chart = Chart::new(&desk, 300., 200.);
        assert_eq!(chart.nodes.len(), 4);
        assert_eq!(chart.links.len(), 3);
        assert!(
            chart
                .links
                .iter()
                .all(|&(a, b)| chart.nodes[a].x < chart.nodes[b].x)
        );
        assert_eq!(chart.ticks, [(150., "未排期".into())]);
    }

    #[test]
    fn compact_axes_keep_labels_separate_and_reserve_space_for_unscheduled_work() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::Asia::Shanghai;
        let t: DateTime<Utc> = "2027-02-01T00:00:00Z".parse().unwrap();
        for hours in [8, 96, 24 * 365 * 120] {
            let mut rows = fixture(3, &[]);
            rows[0].item.block = Some(block(t));
            rows[1].item.block = Some(block(t + chrono::Duration::hours(hours)));
            Arc::make_mut(&mut desk.view).rows = rows;
            for width in [100., 215., 960.] {
                let chart = Chart::new(&desk, width, 100.);
                let at = |pos: f32| (pos + 4.).min(width - 40.);
                assert!(
                    chart
                        .ticks
                        .windows(2)
                        .all(|w| at(w[1].0) - at(w[0].0) >= LABEL)
                );
                assert_eq!(chart.ticks.last().unwrap().1, "未排期");
                assert!(chart.ticks.len() >= 2);
                assert!(chart.nodes[1].x + 10. <= chart.nodes[2].x);
                if hours == 8 && width == 960. {
                    assert_eq!(chart.ticks[1].1, "09:00");
                }
            }
        }
    }

    #[test]
    fn large_overview_preserves_all_direct_edges_and_independent_work() {
        let mut desk = crate::desk::tests::desk();
        let pairs: Vec<_> = (1..=3)
            .flat_map(|step| (step..1192).map(move |to| (to - step, to)))
            .take(3060)
            .collect();
        Arc::make_mut(&mut desk.view).rows = fixture(1215, &pairs);
        let chart = Chart::new(&desk, 1340., 860.);
        assert_eq!(chart.nodes.len(), 1215);
        let mut edges: Vec<_> = chart
            .links
            .iter()
            .map(|&(a, b)| (chart.nodes[a].row, chart.nodes[b].row))
            .collect();
        let mut expected = pairs;
        edges.sort_unstable();
        expected.sort_unstable();
        assert_eq!(edges, expected);
    }

    #[test]
    fn overview_keeps_isolates_and_only_visible_prerequisite_edges() {
        let mut desk = crate::desk::tests::desk();
        let mut rows = fixture(6, &[(3, 0), (0, 1), (1, 2)]);
        rows[1].item.inbox = true;
        rows[0].requires.push(Id::from_u128(999));
        rows[3].dependents.clear();
        Arc::make_mut(&mut desk.view).rows = rows;
        let chart = Chart::new(&desk, 400., 180.);
        assert_eq!(chart.nodes.len(), 5);
        assert_eq!(chart.ticks, [(200., "未排期".into())]);
        assert_eq!(chart.links.len(), 1);
        let (from, to) = chart.links[0];
        assert_eq!((chart.nodes[from].row, chart.nodes[to].row), (3, 0));
    }

    #[test]
    fn overview_groups_siblings_and_staggers_dense_work_on_local_months() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::Asia::Shanghai;
        let root = desk.scope;
        let home = Id::from_u128;
        for (id, parent) in [(801, root), (802, root), (803, home(801)), (804, home(801))] {
            desk.scopes.push(Scope {
                id: home(id),
                name: format!("项目{id}"),
                home: Some(parent),
                rev: 1,
                project: None,
            });
        }
        let mut rows = fixture(227, &[(10, 50), (50, 225)]);
        let base: DateTime<Utc> = "2027-01-31T16:00:00Z".parse().unwrap();
        for (i, row) in rows.iter_mut().enumerate() {
            row.item.home = home(match i {
                0..=221 => 803,
                222..=224 => 802,
                _ => 804,
            });
            if i < 226 {
                row.item.block = Some(block(base + chrono::Duration::days(i as i64)));
            }
        }
        Arc::make_mut(&mut desk.view).rows = rows;
        let chart = Chart::new(&desk, 650., 380.);
        assert_eq!(chart.nodes.len(), 227);
        assert_eq!(chart.links.len(), 2);
        assert_eq!(chart.ticks[0].1, "27/02");
        assert_eq!(chart.ticks.last().unwrap().1, "未排期");
        assert_eq!(chart.bands[0].family, chart.bands[1].family);
        assert_ne!(chart.bands[0].family, chart.bands[2].family);
        assert_eq!(chart.bands[0].count, 222);
        assert!(chart.bands[0].height > chart.bands[1].height);
        assert!(
            chart
                .nodes
                .iter()
                .all(|d| (8.0..=642.).contains(&d.x) && (8.0..=372.).contains(&d.y))
        );
        assert!(
            chart.nodes[..222]
                .windows(2)
                .all(|w| w[0].x < w[1].x && w[0].y != w[1].y)
        );
    }
}
