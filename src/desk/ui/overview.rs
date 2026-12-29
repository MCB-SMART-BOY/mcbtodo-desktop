//! Calendar totals refer to the selected scope. Each row appears once even
//! when the same work is also collected in another scope.
use super::*;
use chrono::NaiveDate;
use mcbtodo_client::model::time::{DateSpan, date_window};

#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub ink: u32,
    pub fill: u32,
    pub line: u32,
}

// One identity color for the checkbox, agenda mark and both calendar grids.
// The mark is stronger than its background. Text contrast is tested below.
const MARKS: [(u32, u32); 10] = [
    (0x3478df, 0x4994ff),
    (0x229863, 0x36b67d),
    (0xe0921d, 0xe6a535),
    (0xd74b8d, 0xe26ca1),
    (0x8961cd, 0xab83ef),
    (0x149ca5, 0x40b8bd),
    (0xd95054, 0xeb6365),
    (0x69729a, 0x8a96be),
    (0xd96a32, 0xec884f),
    (0x82a12f, 0x92b543),
];

fn palette(index: usize, dark: bool) -> Tone {
    let (light, night) = MARKS[index % MARKS.len()];
    let (line, base, weight) = if dark {
        (night, &crate::appearance::DARK, 18)
    } else {
        (light, &crate::appearance::LIGHT, 12)
    };
    let mix = |a: u32, b: u32, pct: u32| {
        [0, 8, 16].into_iter().fold(0, |rgb, shift| {
            let channel = |color: u32| (color >> shift) & 255;
            rgb | ((channel(a) * pct + channel(b) * (100 - pct)) / 100) << shift
        })
    };
    Tone {
        ink: mix(line, base.text, 31),
        fill: mix(line, base.panel, weight),
        line,
    }
}

fn assign_colors(slots: &mut HashMap<Id, usize>, desk: &Desk) {
    // Keep an existing ID's mark when navigating or inserting a sibling.
    // Resolve collisions in ID order, independent of filter and tree order.
    if slots.len() == desk.scopes.len() && desk.scopes.iter().all(|s| slots.contains_key(&s.id)) {
        return;
    }
    let ids: std::collections::BTreeSet<_> = desk.scopes.iter().map(|s| s.id).collect();
    slots.retain(|id, _| ids.contains(id));
    let mut used = [0; MARKS.len()];
    for &index in slots.values() {
        used[index] += 1;
    }
    for id in ids {
        slots.entry(id).or_insert_with(|| {
            if id == desk.view.cursor.root {
                return 0;
            }
            // Reserve blue for the root. Distribute the first four projects
            // across different hue families before using secondary shades.
            let count = MARKS.len() - 1;
            let start = id
                .as_bytes()
                .iter()
                .fold(0usize, |h, b| (31 * h + *b as usize) % count);
            let i = (0..count)
                .map(|n| 1 + (start + n) % count)
                .min_by_key(|i| (used[*i], *i >= 5))
                .unwrap_or(1);
            used[i] += 1;
            i
        });
    }
}

impl Workbench {
    pub(in crate::desk) fn sync_scope_colors(&mut self) {
        assign_colors(&mut self.nav.ranges.colors, &self.shown);
    }

    pub(super) fn scope_tone(&self, id: Id) -> Tone {
        self.nav.ranges.colors.get(&id).map_or_else(
            || Tone {
                ink: colors().subtle,
                line: colors().edge,
                fill: colors().soft,
            },
            |&i| palette(i, std::ptr::eq(colors(), &crate::appearance::DARK)),
        )
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Totals {
    pub blocks: usize,
    /// Sum of work durations, including simultaneous work.
    pub planned: i64,
    pub done: i64,
    /// Elapsed minutes with at least one and at least two active intervals.
    pub covered: i64,
    pub parallel: i64,
}

impl Totals {
    pub fn remaining(self) -> i64 {
        self.planned - self.done
    }
    fn add(&mut self, minutes: i64, active: bool) {
        self.blocks += 1;
        self.planned += minutes;
        if !active {
            self.done += minutes;
        }
    }
}

pub(super) fn on_calendar(r: &Row) -> bool {
    !r.item.inbox
        && (r.item.status.is_active()
            || r.item.status == mcbtodo_client::model::WorkItemStatus::Completed)
}

// Count elapsed time on the instant timeline, including on DST transition
// days. Equal endpoints contribute no time, even when several jobs stop and
// start together. Three simultaneous jobs still add just one parallel minute.
fn coverage<T: Ord + Copy + std::ops::Sub<Output = chrono::TimeDelta>>(
    edges: &mut [(T, i32)],
) -> (i64, i64) {
    edges.sort_unstable_by_key(|e| e.0);
    let mut covered = chrono::TimeDelta::zero();
    let mut parallel = chrono::TimeDelta::zero();
    let mut active = 0;
    for pair in edges.windows(2) {
        active += pair[0].1;
        let elapsed = pair[1].0 - pair[0].0;
        if active > 0 {
            covered += elapsed;
        }
        if active > 1 {
            parallel += elapsed;
        }
    }
    (covered.num_minutes(), parallel.num_minutes())
}

// Clip at local midnights, including on clock-change days. A block spanning
// several days contributes one item and only the minutes inside this period.
#[cfg(test)]
pub(super) fn totals(desk: &Desk, first: NaiveDate, last: NaiveDate) -> Totals {
    totals_matching(desk.into(), first, last, |_| true)
}

pub(super) fn totals_matching(
    board: Schedule<'_>,
    first: NaiveDate,
    last: NaiveDate,
    matches: impl Fn(&Row) -> bool,
) -> Totals {
    let mut total = Totals::default();
    let Some((start, end)) = DateSpan::new(first, last)
        .ok()
        .and_then(|d| date_window(d, board.desk.zone))
    else {
        return total;
    };
    let mut edges = Vec::new();
    for r in board.rows.iter().filter(|r| on_calendar(r) && matches(r)) {
        for b in r.item.blocks().filter(|b| b.start < end && b.end > start) {
            let left = b.start.max(start);
            let right = b.end.min(end);
            edges.extend([(left, 1), (right, -1)]);
            total.add((right - left).num_minutes(), r.item.status.is_active());
        }
    }
    (total.covered, total.parallel) = coverage(&mut edges);
    total
}

impl Workbench {
    pub(super) fn root_link(&self, id: Id, home: Id, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.shown;
        let root = desk.view.cursor.root;
        if home == root || !desk.is_owner() || desk.session_id().is_some() {
            return None;
        }
        let env = self.room.visible_env(desk)?;
        let linked = env.members.iter().any(|m| m.scope == root && m.item == id);
        if linked && desk.scope == root {
            return None;
        }
        let label = row()
            .flex_none()
            .min_h(px(32.))
            .min_w_0()
            .gap(px(6.))
            .child(icon(Icon::Layers, colors().muted).flex_none())
            .child(caption("总览").flex_1());
        if linked {
            let mut line = label.child(icon(Icon::Check, colors().positive)).child(
                caption("已收录到根范围")
                    .whitespace_normal()
                    .text_color(rgb(colors().positive)),
            );
            if desk.scope != root && self.page == Page::Board {
                line = line.child(
                    control("overview-root")
                        .child("查看")
                        .text_color(rgb(colors().accent))
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.follow_work(root, id, w, cx)),
                        ),
                );
            }
            return Some(line);
        }
        if !env.editable || !self.can_write() || self.page != Page::Board || desk.confirm {
            return None;
        }
        let base = env.cursor.clone();
        Some(
            label.child(
                control("collect-into-root")
                    .text_color(rgb(colors().accent))
                    .child(icon(Icon::Plus, colors().accent))
                    .child("收录到根范围")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(
                            "根范围将显示此工作。原归属不变，两个视图共享进度与时段。",
                        )
                        .build(w, cx)
                    })
                    .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                        if e.click_count() > 1
                            || app.sending
                            || app.shown.focus != Some(id)
                            || app.offline.is_some()
                            || app.shown.confirm
                        {
                            return;
                        }
                        if app.shown.view.cursor != base {
                            app.error = Some("工作区已变化，请重新核对收录状态。".into());
                            cx.notify();
                            return;
                        }
                        app.submit(
                            Source::Resource(
                                base.clone(),
                                ResourceEdit::Collect {
                                    scope: root,
                                    item: id,
                                },
                            ),
                            w,
                            cx,
                        );
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parallel_time_counts_the_union_even_with_three_jobs_and_touching_edges() {
        use chrono::TimeDelta as D;
        let span = |a, b| [(D::minutes(a), 1), (D::minutes(b), -1)];
        let mut edges = [
            span(60, 120),
            span(0, 60),
            span(30, 90),
            span(45, 75),
            span(180, 195),
        ]
        .concat();
        assert_eq!(coverage(&mut edges), (135, 60));
        assert_eq!(coverage(&mut [span(0, 60), span(0, 60)].concat()), (60, 60));
        assert_eq!(coverage(&mut [span(0, 60), span(60, 90)].concat()), (90, 0));
        assert_eq!(coverage::<D>(&mut []), (0, 0));
    }

    #[test]
    fn completed_minutes_are_not_free_time() {
        let mut t = Totals::default();
        t.add(90, false);
        t.add(30, true);
        assert_eq!(
            (t.blocks, t.planned, t.done, t.remaining()),
            (2, 120, 90, 30)
        );
    }
    #[test]
    fn ownership_tone_survives_entering_a_child_and_directory_reordering() {
        let mut desk = crate::desk::tests::desk();
        let id = Id::from_u128(17);
        desk.scopes.push(mcbtodo_client::model::workspace::Scope {
            id,
            home: Some(desk.scope),
            rev: 1,
            name: "项目".into(),
            project: None,
        });
        let mut slots = HashMap::new();
        assign_colors(&mut slots, &desk);
        let before = slots[&id];
        desk.scope = id;
        desk.scopes.reverse();
        assign_colors(&mut slots, &desk);
        assert_eq!(slots[&id], before);
        assert_ne!(before, 0);
        for n in 1..8 {
            let mut other = desk.scopes[0].clone();
            other.id = Id::from_u128(17 + n * 9);
            desk.scopes.push(other);
        }
        assign_colors(&mut slots, &desk);
        assert_eq!(slots[&id], before);
        assert_eq!(
            slots
                .values()
                .collect::<std::collections::HashSet<_>>()
                .len(),
            slots.len()
        );
    }

    #[test]
    fn event_labels_are_legible_in_light_and_dark() {
        for dark in [false, true] {
            for i in 0..13 {
                let t = palette(i, dark);
                let a = crate::appearance::tests::luminance(t.fill);
                let b = crate::appearance::tests::luminance(t.ink);
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
            }
        }
    }
}
