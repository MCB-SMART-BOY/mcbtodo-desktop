//! Read-only time comparison. It uses the board already visible to this
//! window. Impact and eligibility continue to come from the resident.
use super::*;
use chrono::{NaiveDate, Offset, Timelike};

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Kind {
    Current,
    Original,
    Proposed,
}
impl Kind {
    fn ink(self) -> u32 {
        match self {
            Self::Current => colors().accent,
            Self::Original => colors().text,
            Self::Proposed => colors().amber,
        }
    }
    fn fill(self) -> u32 {
        match self {
            Self::Current => colors().selected_tint,
            Self::Original => colors().soft,
            Self::Proposed => colors().amber_fill,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Current => "当前日程",
            Self::Original => "原时段",
            Self::Proposed => "预计时段",
        }
    }
}

#[derive(Clone, Copy)]
struct Slot<'a> {
    name: &'a str,
    kind: Kind,
    start: u32,
    end: u32,
    lane: usize,
    lanes: usize,
}

fn slot<'a>(
    name: &'a str,
    block: TimeBlock,
    day: NaiveDate,
    desk: &Desk,
    kind: Kind,
) -> Option<Slot<'a>> {
    let (start, end) = calendar::project_minutes(block, day, desk.zone)?;
    Some(Slot {
        name,
        kind,
        start,
        end,
        lane: 0,
        lanes: 1,
    })
}

// Reclaim the full column at the end of each overlap cluster. Visual
// overlap never changes the plan's advisory or blocking classification.
fn arrange(slots: &mut [Slot<'_>]) {
    slots.sort_by_key(|s| (s.start, s.kind, s.end));
    let mut left = 0;
    while left < slots.len() {
        let mut ends = vec![];
        let mut right = left;
        let mut last = slots[left].end;
        while right < slots.len() && slots[right].start < last {
            let slot = &mut slots[right];
            slot.lane = ends
                .iter()
                .position(|&end| end <= slot.start)
                .unwrap_or(ends.len());
            if slot.lane == ends.len() {
                ends.push(slot.end)
            } else {
                ends[slot.lane] = slot.end
            }
            last = last.max(slot.end);
            right += 1;
        }
        for slot in &mut slots[left..right] {
            slot.lanes = ends.len();
        }
        left = right;
    }
}

fn clock(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

impl Workbench {
    pub(in crate::desk::ui) fn plan_comparison(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let mut bar = row()
            .h(px(45.))
            .px_5()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(title("计划审阅").text_size(px(15.)));
        let Some(p) = desk.plan.as_ref() else {
            return column().flex_1().child(bar).child(
                column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(title("尚未选择计划"))
                    .child(caption("选择一份共享计划后，在这里对照日程和工作。")),
            );
        };
        bar = bar.child(
            caption(format!(
                "{}  /  #{:.8}",
                desk.scope_label(),
                p.id.to_string()
            ))
            .ml_3()
            .flex_1()
            .truncate()
            .text_size(px(12.)),
        );
        let n = desk.plans.iter().position(|entry| entry.id == p.id);
        for step in [-1, 1] {
            if step == 1
                && let Some(i) = n
            {
                bar = bar
                    .child(caption(format!("{} / {}", i + 1, desk.plans.len())).text_size(px(12.)));
            }
            let mut jump = control(format!("compare-{step}")).px_1();
            let symbol = if step < 0 { Icon::Left } else { Icon::Right };
            if self.plan_available()
                && !desk.confirm
                && let Some(id) = adjacent(&desk.plans, Some(p.id), step)
            {
                let scope = desk.scope;
                jump = jump
                    .child(icon(symbol, colors().muted))
                    .on_click(cx.listener(move |app, _, w, cx| app.select_plan(scope, id, w, cx)));
            } else {
                jump = jump.child(icon(symbol, colors().disabled)).cursor_default();
            }
            bar = bar.child(jump);
        }
        let reverse = desk.confirm && p.status == PlanStatus::Applied;
        let preview = p.status == PlanStatus::Draft || reverse;
        let changes = p
            .rows
            .iter()
            .filter(|r| r.selected)
            .filter_map(|r| {
                editor::proposed_time(&r.edit, reverse, desk.zone)
                    .or_else(|| editor::proposed_time(&r.edit, !reverse, desk.zone))
            })
            .collect::<Vec<_>>();
        let items = self.nav.plan_items || changes.is_empty();
        let headline = p
            .rows
            .iter()
            .find(|r| r.selected && !r.title.is_empty())
            .map_or_else(|| proposal_label(p), |r| r.title.clone());
        let mut content = column()
            .id(format!("compare-body-{}-{items}", p.id))
            .overflow_y_scroll()
            .track_scroll(&self.comparison_scroll)
            .flex_1()
            .px_5()
            .pt_6()
            .pb_5()
            .child(
                div()
                    .text_size(px(21.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .line_height(px(32.))
                    .child(headline),
            )
            .child(
                caption(format!(
                    "{}  ·  {} 项变更  ·  {}",
                    plan_status(p.status, desk.confirm),
                    p.summary().selected,
                    desk.zone
                ))
                .mt_1()
                .text_size(px(12.)),
            );
        let mut tabs = row()
            .flex_none()
            .mt_4()
            .gap_4()
            .border_b_1()
            .border_color(rgb(colors().border));
        for (show_items, label) in [(false, "日程对照"), (true, "涉及工作")] {
            if !show_items && changes.is_empty() {
                continue;
            }
            let active = show_items == items;
            tabs = tabs.child(
                control(format!("comparison-tab-{show_items}"))
                    .h(px(38.))
                    .rounded(px(0.))
                    .when(active, |b| {
                        b.font_weight(FontWeight::SEMIBOLD)
                            .text_color(rgb(colors().text))
                            .border_b_2()
                            .border_color(rgb(colors().accent))
                    })
                    .child(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.nav.plan_items = show_items;
                        cx.notify();
                    })),
            );
        }
        content = content.child(tabs);
        if items {
            for (i, r) in p.rows.iter().enumerate() {
                if desk.confirm && !r.selected {
                    continue;
                }
                let target = r.id;
                let work = desk.view.rows.iter().find(|row| row.item.id == target);
                let mut entry = row()
                    .id(("compared-work", i))
                    .flex_none()
                    .py_3()
                    .gap_3()
                    .border_b_1()
                    .border_color(rgb(colors().rule))
                    .when(desk.focus == Some(target), |b| b.bg(rgb(colors().select)))
                    .child(caption(format!("{:02}", i + 1)))
                    .child(
                        column()
                            .flex_1()
                            .child(div().font_weight(FontWeight::MEDIUM).child(r.title.clone()))
                            .child(
                                caption(format!(
                                    "#{:.8}  ·  {}",
                                    target.to_string(),
                                    work.map_or("当前看板未列出", |row| inspect::status(
                                        row
                                    )
                                    .0)
                                ))
                                .text_size(px(11.)),
                            ),
                    )
                    .child(caption(if r.selected {
                        operation(&r.edit, reverse)
                    } else {
                        "已跳过"
                    }));
                if work.is_some() && self.plan_available() {
                    let seen = Observed::new(desk, p);
                    entry = entry
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            seen.apply(app, Intent::Inspect(target), w, cx)
                        }));
                }
                content = content.child(entry);
            }
        } else {
            let anchor = changes[0].start.with_timezone(&desk.zone).date_naive();
            let first = anchor.pred_opt().unwrap_or(anchor);
            let dates = (0..3)
                .filter_map(|n| first.checked_add_days(chrono::Days::new(n)))
                .collect::<Vec<_>>();
            let mut cols = Vec::new();
            let mut kinds = std::collections::BTreeSet::new();
            let mut shifted = Vec::new();
            let edited = p
                .rows
                .iter()
                .filter(|r| {
                    r.selected
                        && preview
                        && matches!(r.edit, Edit::Schedule { .. } | Edit::Unschedule { .. })
                })
                .filter_map(|r| {
                    let old = editor::proposed_time(&r.edit, !reverse, desk.zone)?;
                    Some((r.id, old.start, old.end))
                })
                .collect::<std::collections::HashSet<_>>();
            for &day in &dates {
                let mut slots = Vec::new();
                let mut add = |name, block, kind| {
                    if let Some(s) = slot(name, block, day, desk, kind) {
                        // Keep compact bars on the elapsed-minute scale. Repeat
                        // each ambiguous interval in full under the chart.
                        if agenda::ambiguous(block, desk.zone)
                            || block.start.with_timezone(&desk.zone).offset().fix()
                                != block.end.with_timezone(&desk.zone).offset().fix()
                        {
                            let line = format!(
                                "{} · {} · {}  {}",
                                kind.label(),
                                name,
                                block.start.with_timezone(&desk.zone).format("%F"),
                                agenda::time_label(desk, block)
                            );
                            if !shifted.contains(&line) {
                                shifted.push(line);
                            }
                        }
                        kinds.insert(kind);
                        slots.push(s);
                    }
                };
                for r in &desk.view.rows {
                    if r.item.inbox {
                        continue;
                    }
                    for block in r.item.blocks() {
                        let kind = if edited.contains(&(r.item.id, block.start, block.end)) {
                            Kind::Original
                        } else {
                            Kind::Current
                        };
                        add(&r.item.title, block, kind);
                    }
                }
                if preview {
                    for r in p.rows.iter().filter(|r| r.selected) {
                        if let Some(block) = editor::proposed_time(&r.edit, reverse, desk.zone) {
                            add(&r.title, block, Kind::Proposed);
                        }
                    }
                }
                arrange(&mut slots);
                cols.push(slots);
            }
            let variable = dates.iter().any(|&d| {
                calendar::DayAxis::new(d, desk.zone).is_none_or(|axis| axis.minutes != 1440)
            });
            let anchor_time = changes[0].start.with_timezone(&desk.zone).hour();
            let start = cols
                .iter()
                .flatten()
                .map(|s| s.start / 60)
                .min()
                .unwrap_or(anchor_time)
                .saturating_sub(1)
                .min(17);
            let end = cols
                .iter()
                .flatten()
                .map(|s| s.end.div_ceil(60))
                .max()
                .unwrap_or(anchor_time)
                .max(start + 7);
            // Fit a typical workday with its legend at normal window heights.
            // Longer or denser days keep a legible minimum and scroll.
            let hour_px = ((height - 320.) / (end - start) as f32)
                .clamp(38., 56.)
                .floor();
            let mut ruler = column().w(px(52.)).flex_none().pt(px(36.));
            for hour in start..end {
                ruler = ruler.child(
                    caption(format!("{hour:02}:00"))
                        .text_size(px(10.))
                        .h(px(hour_px))
                        .flex_none()
                        .pt_1(),
                );
            }
            let mut grid = row()
                .flex_none()
                .items_stretch()
                .mt_4()
                .gap_0()
                .when(!variable, |s| s.child(ruler));
            let inset = if variable { 44. } else { 0. };
            let day_width =
                ((width - if variable { 56. } else { 108. }) / dates.len() as f32 - inset).max(48.);
            for (date, slots) in dates.into_iter().zip(cols) {
                let axis = calendar::DayAxis::new(date, desk.zone);
                let mut day = column()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .border_l_1()
                    .border_color(rgb(colors().rule))
                    .child(
                        caption(format!(
                            "{}  周{}",
                            date.format("%-m 月 %-d 日"),
                            WEEK[date.weekday().num_days_from_monday() as usize]
                        ))
                        .text_center()
                        .h(px(36.))
                        .text_size(px(12.))
                        .flex_none(),
                    );
                for n in 0..(end - start) * 2 {
                    let minute = start * 60 + n * 30;
                    if variable && axis.is_none_or(|axis| minute >= axis.minutes) {
                        day =
                            day.child(div().flex_none().h(px(hour_px / 2.)).bg(rgb(colors().soft)));
                        continue;
                    }
                    day = day.child(
                        div()
                            .flex_none()
                            .h(px(hour_px / 2.))
                            .border_t_1()
                            .border_color(rgb(if n % 2 == 0 {
                                colors().border
                            } else {
                                colors().soft
                            })),
                    );
                }
                if variable && let Some(axis) = axis {
                    for hour in start..end {
                        if hour * 60 >= axis.minutes {
                            break;
                        }
                        let time = axis.local(hour * 60);
                        let mut label = column()
                            .absolute()
                            .left(px(3.))
                            .top(px(38. + (hour - start) as f32 * hour_px))
                            .child(
                                caption(time.format("%R").to_string())
                                    .text_size(px(10.))
                                    .line_height(px(14.)),
                            );
                        if axis.minutes != 1440 {
                            label = label.child(
                                caption(time.format("%:z").to_string())
                                    .text_size(px(10.))
                                    .line_height(px(14.)),
                            );
                        }
                        day = day.child(label);
                    }
                }
                for (i, s) in slots.into_iter().enumerate() {
                    let w = day_width / s.lanes as f32;
                    let ink = s.kind.ink();
                    let range = axis.map_or_else(
                        || format!("{}–{}", clock(s.start), clock(s.end)),
                        |axis| axis.period(s.start, s.end),
                    );
                    let hint = format!("{} · {}\n{} {range}", s.kind.label(), s.name, date);
                    let h = ((s.end - s.start) as f32 * hour_px / 60. - 3.).max(2.);
                    day = day.child(
                        column()
                            .id(format!("compare-{date}-{i}"))
                            .absolute()
                            .left(px(inset + w * s.lane as f32 + 2.))
                            .w(px((w - 4.).max(2.)))
                            .h(px(h))
                            .top(px(37. + (s.start - start * 60) as f32 * hour_px / 60.))
                            .overflow_hidden()
                            .rounded(px(4.))
                            .border_l_2()
                            .border_color(rgb(ink))
                            .bg(rgb(s.kind.fill()))
                            .px_1()
                            .pt(px(if h < 38. { 0. } else { 4. }))
                            .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
                            .child(
                                div()
                                    .truncate()
                                    .text_color(rgb(ink))
                                    .text_size(px(12.))
                                    .line_height(px(17.))
                                    .child(s.name.to_owned()),
                            )
                            .children((h >= 32.).then(|| {
                                caption(range)
                                    .truncate()
                                    .text_size(px(10.))
                                    .line_height(px(13.))
                            })),
                    );
                }
                grid = grid.child(day);
            }
            let mut legend = row().flex_none().mt_4().gap_4().flex_wrap();
            for kind in kinds {
                legend = legend.child(
                    row()
                        .gap_1()
                        .child(icon(
                            if kind == Kind::Proposed {
                                Icon::Plus
                            } else {
                                Icon::Calendar
                            },
                            kind.ink(),
                        ))
                        .child(
                            caption(kind.label())
                                .text_color(rgb(kind.ink()))
                                .text_size(px(12.)),
                        ),
                );
            }
            content = content.child(grid).child(legend);
            if !shifted.is_empty() {
                content = content
                    .child(caption("时区偏移与重复时段").mt_3())
                    .children(
                        shifted
                            .into_iter()
                            .map(|line| caption(line).text_color(rgb(colors().amber))),
                    );
            }
            content = content.child(
                caption("显示首个时段当天和相邻两日。其他日期及移除时段请看右侧差异。")
                    .mt_3()
                    .text_size(px(12.)),
            );
        }
        column().flex_1().child(bar).child(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_clocks_occupy_distinct_elapsed_positions_in_review() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::America::New_York;
        let day = "2026-11-01".parse().unwrap();
        let make = |start: &str, end: &str| {
            let block = TimeBlock {
                start: start.parse().unwrap(),
                end: end.parse().unwrap(),
            };
            slot("回拨", block, day, &desk, Kind::Current).unwrap()
        };
        let mut slots = [
            make("2026-11-01T05:05:00Z", "2026-11-01T05:30:00Z"),
            make("2026-11-01T05:30:00Z", "2026-11-01T06:30:00Z"),
            make("2026-11-01T06:05:00Z", "2026-11-01T06:30:00Z"),
        ];
        arrange(&mut slots);
        assert_eq!(
            slots.map(|s| (s.start, s.end, s.lanes)),
            [(65, 90, 1), (90, 150, 2), (125, 150, 2)]
        );
    }

    #[test]
    fn adjacent_windows_reclaim_width_without_losing_an_overlap() {
        let block = |start, end| Slot {
            name: "",
            start,
            end,
            kind: Kind::Current,
            lane: 0,
            lanes: 1,
        };
        let mut slots = [
            block(600, 630),
            block(510, 600),
            block(540, 570),
            block(570, 600),
        ];
        arrange(&mut slots);
        assert_eq!(
            slots.map(|s| (s.lane, s.lanes)),
            [(0, 2), (1, 2), (1, 2), (0, 1)]
        );
    }
}
