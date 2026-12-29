//! Project each date onto its actual elapsed time. Civil labels can repeat
//! or skip, but lane ordering and hit testing must agree with UTC instants.
mod details;
mod rhythm;
mod schedule;
use super::*;
use crate::components::time_grid::{
    self, MonthLayout, STANDARD_HOUR, card_font, card_gutter, card_spacing, card_text, date_badge,
    event_bounds, hhmm,
};
use chrome::{control, minutes};
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;
use gpui_kit::{AppContext as _, ParentElement as _, Styled as _, point, relative};
use mcbtodo_client::model::{
    time::{DateSpan, date_window},
    workspace::Scope,
};
use navigation::CalendarDetails;
use schedule::{DragBlock, EventKind};
pub(super) use time_grid::DayAxis;
use time_grid::transition_minutes;

const COLUMNS: usize = 7;
use crate::desk::layout::WEEK_AXIS;
// Reserve exactly the same seven columns as the layout engine.
use time_grid::WEEK_MIN as WEEK_BREAKPOINT;

// The date picker always has seven dates. Only the time grid collapses;
// render, lane prioritization, drag preview and drop share its column span.
fn timeline_days(width: f32, date: NaiveDate) -> std::ops::Range<usize> {
    if width >= WEEK_BREAKPOINT {
        0..COLUMNS
    } else {
        let i = date.weekday().num_days_from_monday() as usize;
        i..i + 1
    }
}

// Use the actual scrolling viewport, in GPUI logical pixels. A minimal
// scale keeps the 30-minute targets usable in unusually short windows.
const MIN_HOUR: f32 = 31.;

fn week_unit(viewport: f32, hours: Option<u8>) -> f32 {
    hours.map_or(STANDARD_HOUR, |h| (viewport / f32::from(h)).max(MIN_HOUR))
}

fn scaled_offset(offset: f32, old: f32, new: f32) -> f32 {
    if old > 0. { offset / old * new } else { offset }
}

// Preserve the reader's position when the saved slot is already visible.
// For a very long event leave its start visible with some context above.
fn saved_slot_scroll(top: f32, height: f32, unit: f32, start: u32, end: u32) -> Option<f32> {
    let begin = start as f32 * unit / 60.;
    let finish = end as f32 * unit / 60.;
    if height > 0. && begin >= top && finish <= top + height {
        return None;
    }
    let margin = unit.min(height * 0.25);
    Some((begin - margin).max(0.))
}

fn limited_hours(viewport: f32, hours: Option<u8>) -> Option<String> {
    let requested = f32::from(hours?);
    (viewport > 0. && viewport < MIN_HOUR * requested)
        .then(|| format!("约 {:.1} h", viewport / MIN_HOUR))
}

impl Workbench {
    pub(super) fn fit_week(&mut self, height: f32) {
        if self.nav.mode != Mode::Week {
            return;
        }
        let viewport = f32::from(self.week_scroll.bounds().size.height);
        // Before GPUI lays out the headers and project strips, estimate the first frame only. The timeline measures itself.
        let viewport = if viewport > 0. {
            viewport
        } else {
            height * 0.72
        };
        let next = week_unit(viewport, crate::appearance::preferences().week_hours());
        let previous = self.nav.week_unit;
        if next != previous {
            let offset = self.week_scroll.offset();
            let top = scaled_offset(offset.y.into(), previous, next);
            self.week_scroll.set_offset(point(offset.x, px(top)));
            self.nav.week_unit = next;
        }
    }
    // An item may be outside working hours or below the old scroll position.
    // Align to its local time even when we enter the week from a different view.
    pub(super) fn reveal_week_time(&mut self, start: DateTime<Tz>, height: f32) {
        self.fit_week(height);
        let hour = DayAxis::new(start.date_naive(), start.timezone())
            .map_or(0., |axis| axis.minute(start.to_utc()) as f32 / 60.);
        let y = (hour - 1.).max(0.) * self.hour_height();
        self.week_scroll.set_offset(point(px(0.), px(-y)));
    }
    pub(super) fn week_slot_visible(&self, block: TimeBlock) -> bool {
        if self.page != Page::Board || self.nav.mode != Mode::Week {
            return false;
        }
        let date = self.shown.view.date;
        let start = block.start.with_timezone(&self.shown.zone).date_naive();
        let panes = self.panes(self.viewport_width());
        if panes.floating
            || monday(start) != monday(date)
            || !timeline_days(panes.paper_width(), date)
                .contains(&(start.weekday().num_days_from_monday() as usize))
        {
            return false;
        }
        self.slot_scroll(block, start, self.shown.zone).is_none()
    }

    fn slot_scroll(&self, block: TimeBlock, date: NaiveDate, zone: Tz) -> Option<f32> {
        let (start, end) = project_minutes(block, date, zone)?;
        let scroll = &self.week_scroll;
        saved_slot_scroll(
            -f32::from(scroll.offset().y),
            scroll.bounds().size.height.into(),
            self.hour_height(),
            start,
            end,
        )
    }

    pub(in crate::desk) fn reveal_saved_slot(&self, block: TimeBlock, date: NaiveDate, zone: Tz) {
        if let Some(top) = self.slot_scroll(block, date, zone) {
            let scroll = &self.week_scroll;
            let offset = scroll.offset();
            scroll.set_offset(point(offset.x, px(-top)));
        }
    }

    pub(super) fn open_day_parallel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let date = self.shown.view.date;
        let minutes = DayAxis::new(date, self.shown.zone).map_or(0, |axis| axis.minutes);
        self.show_parallel(date, 0, minutes, w, cx);
    }

    fn hour_height(&self) -> f32 {
        self.nav.week_unit.max(MIN_HOUR)
    }
}

pub(super) fn monday(date: NaiveDate) -> NaiveDate {
    date - TimeDelta::days(date.weekday().num_days_from_monday().into())
}

// Keep the same 6 × 7 calendar grid when moving across months.
const MONTH_WEEKS: usize = 6;

pub(super) fn month_start(date: NaiveDate) -> NaiveDate {
    monday(date.with_day(1).unwrap())
}

fn clipped(block: TimeBlock, date: NaiveDate, zone: Tz) -> Option<TimeBlock> {
    let (a, b) = date_window(DateSpan::new(date, date).ok()?, zone)?;
    let (start, end) = (block.start.max(a), block.end.min(b));
    (start < end).then_some(TimeBlock { start, end })
}

#[cfg(test)]
pub(super) fn day_minutes(block: TimeBlock, date: NaiveDate, zone: Tz) -> i64 {
    clipped(block, date, zone).map_or(0, |s| (s.end - s.start).num_minutes())
}

pub(super) fn project_minutes(block: TimeBlock, date: NaiveDate, zone: Tz) -> Option<(u32, u32)> {
    let axis = DayAxis::new(date, zone)?;
    let part = axis.clip(block)?;
    let start = axis.minute(part.start);
    Some((start, axis.minute(part.end).max(start + 1)))
}

fn clock(instant: DateTime<Utc>, day: NaiveDate, zone: Tz) -> u32 {
    let local = instant.with_timezone(&zone);
    if local.date_naive() > day {
        1440
    } else {
        local.num_seconds_from_midnight() / 60
    }
}

// When a repeated offset will not fit in a split lane, retain the
// occurrence and the clock. The full UTC offsets remain in the tooltip.
fn compact_start(instant: DateTime<Utc>, zone: Tz) -> String {
    use chrono::{LocalResult, TimeZone};
    let local = instant.with_timezone(&zone);
    let suffix = match zone.from_local_datetime(&local.naive_local()) {
        LocalResult::Ambiguous(first, _) if first == local => "¹",
        LocalResult::Ambiguous(..) => "²",
        _ => "",
    };
    format!("{}{suffix}", local.format("%R"))
}

// The same note serves a full-width schedule, a 30-pixel lane and the
// member chooser. Let the title wrap independently of its metadata.
pub(super) fn hover_note(text: &str) -> gpui_kit::component::tooltip::Tooltip {
    note_tooltip(text, false)
}

// Only a work note's first line is Markdown. Scope names, people, time
// offsets and IDs in its metadata must remain literal.
pub(super) fn hover_work(text: &str) -> gpui_kit::component::tooltip::Tooltip {
    note_tooltip(text, true)
}

fn note_tooltip(text: &str, work: bool) -> gpui_kit::component::tooltip::Tooltip {
    let text = text.to_owned();
    gpui_kit::component::tooltip::Tooltip::element(move |w, _| {
        let width = (f32::from(w.viewport_size().width) - 64.).clamp(100., 360.);
        let note = column()
            .max_w(px(width))
            .whitespace_normal()
            .text_size(px(12.5))
            .line_height(px(18.))
            .py_1();
        if let Some((heading, detail)) = text.split_once('\n') {
            note.gap_1()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(if work {
                    crate::reading::inline(heading)
                } else {
                    gpui_kit::StyledText::new(heading.to_owned())
                }))
                .child(div().text_size(px(12.)).child(detail.to_owned()))
        } else {
            note.child(text.clone())
        }
    })
}

type Event<'a> = time_grid::Event<'a, Row>;
fn assign_lanes(events: &mut [Event<'_>]) {
    time_grid::assign_lanes(events, |row| row.item.id);
}

// Equal columns inside one connected set of simultaneous appointments.
// Keep a pair side by side while two glyphs still fit. At the narrowest
// widths collapse a whole group into one target in the parallel inspector.
#[derive(Debug, Clone, Copy)]
struct Lanes {
    visible: usize,
    fraction: f32,
}

impl Lanes {
    const MORE: f32 = 28.;
    const READABLE: f32 = 64.;

    fn for_column(width: f32, lanes: usize) -> Self {
        if lanes > 1 && width < Self::MORE + 24. {
            return Self {
                visible: 0,
                fraction: 1.,
            };
        }
        if lanes <= 2 || width >= lanes as f32 * Self::READABLE {
            return Self {
                visible: lanes,
                fraction: 1. / lanes as f32,
            };
        }
        let space = (width - Self::MORE).max(0.);
        let visible = (space / Self::READABLE).floor().max(1.) as usize;
        Self {
            visible,
            fraction: space / width.max(1.) / visible as f32,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct More {
    start: u32,
    end: u32,
    count: usize,
    preview: Vec<String>,
}

impl More {
    fn push(groups: &mut Vec<Self>, event: &Event) {
        if let Some(last) = groups.last_mut()
            && last.end > event.start
        {
            last.end = last.end.max(event.visual_end());
            last.count += 1;
            if last.preview.len() < 2 {
                last.preview
                    .push(crate::reading::plain(&event.row.item.title));
            }
        } else {
            groups.push(Self {
                start: event.start,
                end: event.visual_end(),
                count: 1,
                preview: vec![crate::reading::plain(&event.row.item.title)],
            });
        }
    }
}

// Enlarge the pointer target into unused space only. The painted interval,
// lane assignment, budget and drag duration all keep the original times.
fn event_padding(top: f32, height: f32, lower: f32, upper: f32) -> (f32, f32) {
    let extra = (22. - height).max(0.);
    let before = (top - lower).max(0.);
    let after = (upper - top - height).max(0.);
    let up = before.min((extra * 0.5).max(extra - after));
    (up, after.min(extra - up))
}

// Split any free interval between adjacent cards. Overlapping events never
// borrow from a shared interval, even when the overlap changes lane count.
fn event_limits(event: &Event, previous: u32, next: u32, day_length: u32, unit: f32) -> (f32, f32) {
    let lower = if previous == 0 {
        0.
    } else {
        (previous + event.start) as f32 * unit / 120.
    };
    let upper = if next == day_length {
        day_length as f32 * unit / 60.
    } else {
        (event.visual_end() + next) as f32 * unit / 120.
    };
    (lower, upper)
}

#[derive(Clone, Copy)]
struct Occurrence<'a> {
    row: &'a Row,
    source: Option<TimeBlock>,
}

impl std::ops::Deref for Occurrence<'_> {
    type Target = Row;
    fn deref(&self) -> &Self::Target {
        self.row
    }
}

struct Day<'a> {
    date: NaiveDate,
    axis: Option<DayAxis>,
    events: Vec<Event<'a>>,
    deadlines: Vec<&'a Row>,
}

impl<'a> Day<'a> {
    fn retain(&mut self, keep: impl Fn(&Row) -> bool) {
        self.deadlines.retain(|r| keep(r));
        self.events.retain(|e| keep(e.row));
        assign_lanes(&mut self.events);
    }

    // Swap an entire lane, never an individual card: a focused appointment
    // hidden in "+N" must become visible without colliding with its peers.
    fn prioritize(&mut self, focus: Option<Id>, width: f32) {
        let mut first = 0;
        while first < self.events.len() {
            let head = &self.events[first];
            let visible = Lanes::for_column(width, head.width).visible;
            let start = head.interval.start;
            let mut through = head.interval.end;
            let mut last = first + 1;
            while last < self.events.len() && self.events[last].interval.start < through {
                through = through.max(self.events[last].interval.end);
                last += 1;
            }
            let group = &mut self.events[first..last];
            if visible < group[0].width {
                let preferred = group
                    .iter()
                    .filter(|e| e.interval.start == start || Some(e.row.item.id) == focus)
                    .max_by_key(|e| {
                        (
                            Some(e.row.item.id) == focus,
                            e.interval.end,
                            std::cmp::Reverse(e.lane),
                        )
                    })
                    .map_or(0, |e| e.lane);
                if preferred >= visible {
                    for event in group {
                        if event.lane == 0 {
                            event.lane = preferred;
                        } else if event.lane == preferred {
                            event.lane = 0;
                        }
                    }
                }
            }
            first = last;
        }
    }

    // The focused item remains discoverable when the last row is folded
    // into "+N". The full-date inspector retains the chronological order.
    fn month_items(&self, slots: usize, focus: Option<Id>) -> Vec<Occurrence<'a>> {
        let mut rows: Vec<_> = self.items().collect();
        if slots > 0
            && slots < rows.len()
            && let Some(index) = rows.iter().position(|r| Some(r.item.id) == focus)
            && index >= slots
        {
            rows.swap(slots - 1, index);
        }
        rows
    }

    // The month cell and the selected date must count the same rows. A
    // scheduled deadline appears once, at its time, after due-only work.
    fn items(&self) -> impl Iterator<Item = Occurrence<'a>> + '_ {
        let scheduled: std::collections::HashSet<_> =
            self.events.iter().map(|e| e.row.item.id).collect();
        self.deadlines
            .iter()
            .copied()
            .filter(move |r| !scheduled.contains(&r.item.id))
            .map(|row| Occurrence { row, source: None })
            .chain(self.events.iter().map(|e| Occurrence {
                row: e.row,
                source: Some(e.source),
            }))
    }
}

fn days_from(board: Schedule<'_>, start: NaiveDate) -> [Day<'_>; COLUMNS] {
    let desk = board.desk;
    let zone = desk.zone;
    let mut days = std::array::from_fn(|i| {
        let date = start + TimeDelta::days(i as i64);
        Day {
            date,
            axis: DayAxis::new(date, zone),
            events: vec![],
            deadlines: vec![],
        }
    });
    for row in board.rows.iter().filter(|r| overview::on_calendar(r)) {
        if let Some(due) = row.item.due
            && let Some(day) = days.get_mut((due - start).num_days() as usize)
        {
            day.deadlines.push(row);
        }
        for block in row.item.blocks() {
            let first = (block.start.with_timezone(&zone).date_naive() - start)
                .num_days()
                .max(0);
            let last = (block.end.with_timezone(&zone).date_naive() - start)
                .num_days()
                .min(COLUMNS as i64 - 1);
            for n in first..=last {
                let day = &mut days[n as usize];
                let Some(axis) = day.axis else { continue };
                if let Some(event) = Event::clipped(row, block, axis) {
                    day.events.push(event);
                }
            }
        }
    }
    for day in &mut days {
        assign_lanes(&mut day.events);
    }
    days
}

/// A project has its own dates, even before it owns any scheduled work.
/// Only use the server's visible directory and current board.
pub(super) fn active_projects(board: Schedule<'_>) -> Vec<&Scope> {
    let desk = board.desk;
    if let Some(homes) = board.homes {
        return desk
            .scopes
            .iter()
            .filter(|s| s.project.is_some() && homes.contains(&s.id))
            .collect();
    }
    let mut homes: std::collections::HashSet<_> = board
        .rows
        .iter()
        .filter(|r| overview::on_calendar(r))
        .map(|r| r.item.home)
        .collect();
    homes.insert(desk.scope);
    desk.scopes
        .iter()
        .filter(|s| s.project.is_some() && (homes.contains(&s.id) || s.home == Some(desk.scope)))
        .collect()
}

fn project_deadline(
    s: &Scope,
    date: NaiveDate,
    narrow: bool,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    let id = s.id;
    let hint = format!("{}\n{date} 截止", s.name);
    let label = if narrow {
        "◇ 截止".into()
    } else {
        format!("◇ {} 截止", s.name)
    };
    caption(label)
        .id(format!("project-due-{date}-{id}"))
        .cursor_pointer()
        .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
        .hover(|s| s.underline())
        .on_click(cx.listener(move |app, _, w, cx| {
            app.show_calendar_details(CalendarDetails::Project(id), w, cx)
        }))
        .truncate()
        .text_size(px(12.))
        .text_color(rgb(colors().amber))
}

fn active_in_week<'a>(
    projects: &'a [&'a Scope],
    first: NaiveDate,
) -> impl Iterator<Item = &'a Scope> {
    let last = first + TimeDelta::days(COLUMNS as i64 - 1);
    projects.iter().copied().filter(move |s| {
        s.project
            .and_then(|p| p.active)
            .is_some_and(|r| r.start() <= last && r.through() >= first)
    })
}

fn strip(
    app: &Workbench,
    projects: &[&Scope],
    monday: NaiveDate,
    cap: usize,
    cx: &mut Context<Workbench>,
) -> Option<Div> {
    let board = app.schedule();
    let sunday = monday + TimeDelta::days(COLUMNS as i64 - 1);
    let mut tracks = column().flex_none().gap_0p5().py_0p5();
    let mut count = 0;
    for project in projects {
        let Some(range) = project.project.and_then(|p| p.active) else {
            continue;
        };
        if range.start() > sunday || range.through() < monday {
            continue;
        }
        let left = (range.start().max(monday) - monday).num_days() as f32;
        let right = (range.through().min(sunday) - monday).num_days() as f32 + 1.;
        let id = project.id;
        let tone = app.scope_tone(id);
        let (accent, bg) = (tone.ink, tone.fill);
        let before = if range.start() < monday { "‹  " } else { "" };
        let after = if range.through() > sunday {
            "  ›"
        } else {
            ""
        };
        let mut total = 0;
        let mut done = 0;
        for r in board
            .rows
            .iter()
            .filter(|r| r.item.home == id && overview::on_calendar(r))
        {
            total += 1;
            done += usize::from(!r.item.status.is_active());
        }
        let progress = if total > 0 {
            format!("    {done}/{total}")
        } else {
            String::new()
        };
        let hint = format!(
            "{}   {} 至 {}   已完成 {done}/{total} 项",
            project.name,
            range.start(),
            range.through()
        );
        tracks = tracks.child(
            div().h(px(19.)).relative().w_full().child(
                div()
                    .absolute()
                    .left(relative(left / COLUMNS as f32))
                    .w(relative((right - left) / COLUMNS as f32))
                    .px_0p5()
                    .child(
                        div()
                            .id(format!("bar-{monday}-{id}"))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors().hover)).text_color(rgb(colors().text)))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.show_calendar_details(CalendarDetails::Project(id), w, cx)
                            }))
                            .truncate()
                            .h(px(19.))
                            .line_height(px(18.))
                            .px_1()
                            .rounded(px(5.))
                            .border_l_2()
                            .border_color(rgb(accent))
                            .bg(rgb(bg))
                            .text_size(px(12.))
                            .text_color(rgb(accent))
                            .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                            .child(format!("{before}{}{progress}{after}", project.name)),
                    ),
            ),
        );
        count += 1;
        if count >= cap {
            break;
        }
    }
    (count > 0).then_some(tracks)
}

fn appointment_label(title: &str, date: NaiveDate) -> &str {
    title
        .strip_suffix(&format!(" · {}", date.format("%m/%d")))
        .filter(|s| !s.is_empty())
        .unwrap_or(title)
}

// Fit an initial glyph plus an ellipsis in a narrow parallel lane.
impl Workbench {
    fn day_header(
        &self,
        day: &Day,
        today: NaiveDate,
        width: f32,
        elapsed: TimeDelta,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let date = day.date;
        let stats =
            overview::totals_matching(self.schedule(), date, date, |r| self.week_matches(r));
        let weekday = WEEK[date.weekday().num_days_from_monday() as usize];
        let cell = (width - WEEK_AXIS) / COLUMNS as f32;
        let shifted = day.axis.filter(|axis| axis.minutes != 1440);
        let day_text = if cell < 68. {
            weekday.to_owned()
        } else {
            format!("周{weekday}")
        };
        let short = day
            .events
            .iter()
            .filter(|event| {
                event_bounds(event.start, event.visual_end(), self.hour_height()).1 < 16.
            })
            .count();
        let actual = (elapsed > TimeDelta::zero()).then(|| rhythm::duration_text(elapsed));
        let mut tip = format!(
            "{date}  ·  {} 项  ·  已排 {}  ·  并行 {}\n计划累计 {}  ·  剩余 {}",
            stats.blocks,
            minutes(stats.covered),
            minutes(stats.parallel),
            minutes(stats.planned),
            minutes(stats.remaining())
        );
        if let Some(actual) = actual {
            tip.push_str(&format!("\n实际累计 {actual}"));
        }
        if let Some(axis) = shifted {
            tip.push_str(&format!(
                "\n{} · 当地这一天共 {} 小时，按列内时刻显示",
                axis.zone,
                axis.minutes as f32 / 60.
            ));
        }
        if stats.parallel > 0 && date == self.shown.view.date {
            tip.push_str("\nShift + P 查看并行日程");
        }
        if short > 0 {
            tip.push_str(&format!(
                "\n含 {short} 项短时安排，打开当日列表可逐项查看和调整"
            ));
        }
        let selected = date == self.shown.view.date;
        let compact = cell < 68.;
        let mut label = row()
            .justify_center()
            .gap(px(5.))
            .text_color(rgb(colors().text));
        if compact {
            label = label.flex_col().gap_0();
        }
        label = label
            .child(
                caption(day_text)
                    .text_size(px(11.))
                    .line_height(px(17.))
                    .text_color(rgb(if stats.parallel > 0 {
                        colors().amber
                    } else {
                        colors().muted
                    })),
            )
            .child(date_badge(date, today, selected));
        if !compact && let Some(axis) = shifted {
            label =
                label.child(caption(format!("{} h", axis.minutes as f32 / 60.)).text_size(px(10.)));
        }
        let single = timeline_days(width, date).len() == 1;
        if single && !selected {
            tip.push_str("\n切换至这一天。拖到日期可跨日改期。");
        }
        column()
            .id(format!("week-head-{date}"))
            .aria_label(tip.clone())
            .aria_selected(selected)
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .justify_center()
            .items_center()
            .bg(rgb(colors().panel))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)))
            .on_click(cx.listener(move |app, _, w, cx| {
                if single && date != app.shown.view.date {
                    // Changing the displayed day must not open a sheet over it.
                    if !app.sending && app.form.is_none() && !app.shown.confirm {
                        app.remember();
                        app.nav.calendar_details = CalendarDetails::Date;
                        app.set_date(date, w, cx);
                    }
                } else {
                    app.show_date(date, w, cx);
                }
            }))
            .on_drop(cx.listener(move |app, item: &DragBlock, w, cx| {
                app.drop_slot(item, date, None, w, cx);
            }))
            .tooltip(move |w, cx| hover_note(&tip).build(w, cx))
            .child(label)
    }

    fn week_grid(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let visible = timeline_days(width, self.shown.view.date);
        let desk = &self.shown;
        let first = monday(desk.view.date);
        let mut days = days_from(self.schedule(), first);
        let selection = self.week_actor();
        let rhythm = rhythm::Rhythm::new(self.schedule(), &days, selection.as_ref());
        if selection.is_some() {
            for day in &mut days {
                day.retain(|r| self.week_matches(r));
            }
        }
        let today = Utc::now().with_timezone(&desk.zone).date_naive();
        let narrow = width < 720.;
        let axis = WEEK_AXIS;
        for day in &mut days[visible.clone()] {
            day.prioritize(desk.focus, (width - axis) / visible.len() as f32);
        }
        // Prototype `.hour`: 10px, right aligned, 7px breathing room.
        let axis_label = |s: &'static str| {
            caption(s)
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .bg(rgb(colors().panel))
                .occlude()
                .w(px(axis))
                .text_right()
                .pr(px(7.))
                .text_size(px(10.))
                .text_color(rgb(colors().muted))
                .flex_none()
        };
        let limited = limited_hours(
            self.week_scroll.bounds().size.height.into(),
            crate::appearance::preferences().week_hours(),
        );
        let header = row()
            .relative()
            .h(px(56.))
            .gap_0()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(div().w(px(axis)).flex_none())
            .children(days.iter().enumerate().map(|(i, d)| {
                self.day_header(d, today, width, rhythm.elapsed(i, selection.as_ref()), cx)
            }))
            .child(
                column()
                    .absolute()
                    .left_0()
                    .top_0()
                    .occlude()
                    .bg(rgb(colors().panel))
                    .h_full()
                    .w(px(axis))
                    .flex_none()
                    .child(div().flex_1().min_h_0().child(rhythm.legend(
                        self,
                        height,
                        selection.is_some(),
                        cx,
                    )))
                    .children(limited.map(|msg| {
                        caption(msg)
                            .text_size(px(10.))
                            .line_height(px(12.))
                            .text_center()
                            .text_color(rgb(colors().amber))
                    })),
            );
        let mut grid = column()
            .flex_1()
            .overflow_hidden()
            .child(header)
            .children(rhythm.band(
                first,
                width,
                height,
                selection.as_ref(),
                self.nav.week_expanded,
                cx,
            ));
        let projects = active_projects(self.schedule());
        let cap = if height < 555. {
            1
        } else if height < 760. {
            2
        } else {
            3
        };
        if let Some(bars) = strip(self, &projects, first, cap, cx) {
            grid = grid.child(
                row()
                    .gap_0()
                    .flex_none()
                    .relative()
                    .child(div().w(px(axis)).flex_none())
                    .child(bars.flex_1().border_l_1().border_color(rgb(colors().rule)))
                    .child(axis_label("项目")),
            );
        }
        let days = &days[visible];
        if let [day] = days {
            grid = grid.child(
                row()
                    .flex_none()
                    .h(px(32.))
                    .px_3()
                    .gap_2()
                    .border_b_1()
                    .border_color(rgb(colors().rule))
                    .child(caption(format!(
                        "{} · {} 个时段",
                        day.date.format("%-m月%-d日"),
                        day.events.len()
                    )))
                    .child(div().flex_1())
                    .child(
                        control("inspect-current-day")
                            .aria_label("查看当日安排")
                            .child("当日安排")
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.show_date(app.shown.view.date, w, cx)
                            })),
                    ),
            );
        }
        let project_due = |date| {
            projects
                .iter()
                .copied()
                .filter(move |s| s.project.is_some_and(|p| p.due == Some(date)))
        };
        if days
            .iter()
            .any(|d| !d.deadlines.is_empty() || project_due(d.date).next().is_some())
        {
            grid = grid.child(
                row()
                    .gap_0()
                    .flex_none()
                    .h(px(24.))
                    .border_b_1()
                    .border_color(rgb(colors().rule))
                    .relative()
                    .child(div().w(px(axis)).flex_none())
                    .children(days.iter().map(|day| {
                        let mut col = column()
                            .h_full()
                            .justify_center()
                            .flex_1()
                            .px_1()
                            .border_l_1()
                            .border_color(rgb(colors().rule));
                        let date = day.date;
                        let count = day.deadlines.len() + project_due(date).count();
                        if count > 1 {
                            col =
                                col.child(
                                    caption(format!("{count} 项"))
                                        .id(format!("due-{date}"))
                                        .text_color(rgb(colors().amber))
                                        .cursor_pointer()
                                        .hover(|s| s.underline())
                                        .on_click(cx.listener(move |app, _, w, cx| {
                                            app.show_date(date, w, cx)
                                        })),
                                );
                        } else if let Some(s) = project_due(date).next() {
                            col = col.child(project_deadline(s, date, narrow, cx));
                        } else if let Some(event) = day.deadlines.first() {
                            let hint = self.appointment_note(event);
                            col = col.child(
                                self.event_button(event, date, EventKind::Due, cx)
                                    .tooltip(move |w, cx| hover_work(&hint).build(w, cx))
                                    .text_color(rgb(colors().amber))
                                    .text_size(px(12.))
                                    .hover(|s| s.bg(rgb(colors().hover)))
                                    .child(div().truncate().child(crate::reading::decorated(
                                        "◇ ",
                                        &event.item.title,
                                        "",
                                    ))),
                            );
                        }
                        col
                    }))
                    .child(axis_label("截止")),
            );
        }
        grid.child(self.timeline(days, width, cx))
    }

    fn open_appointment(
        &mut self,
        id: Id,
        date: NaiveDate,
        source: Option<TimeBlock>,
        anchor: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some()
            || self.sending
            || !self.agenda_rows().iter().any(|r| r.item.id == id)
        {
            return;
        }
        self.choose_appointment(id, date, anchor, w, cx);
        self.panels.segment_focus = source.map(|b| (id, b));
        #[cfg(feature = "team")]
        if self
            .selected()
            .is_some_and(|r| r.item.id == id && r.item.execution.runs.len() > 1)
        {
            self.team_panel.history = Some(id);
        }
    }

    // Show the complete source title across the week, month and tray.
    // Keep the original plan across midnight, even on day two.
    fn appointment_note(&self, row: &Row) -> String {
        let desk = &self.shown;
        let mut tip = format!(
            "{}\n{}   ·   {}",
            row.item.title,
            scope_caption(desk, row.item.home),
            inspect::status(row).0
        );
        for block in row.item.blocks() {
            tip.push_str(&format!(
                "\n计划 {}  {}",
                block.start.with_timezone(&desk.zone).format("%m/%d"),
                agenda::time_label(desk, block)
            ));
        }
        if let Some(due) = row.item.due {
            tip.push_str(&format!("\n{due} 截止"));
        }
        #[cfg(feature = "team")]
        {
            if row.item.execution.assignment.executor.is_some() {
                tip.push_str(&format!(
                    "\n执行者  {}",
                    rhythm::Actor::for_row(desk, row).full_name(self)
                ));
            }
            if let Some(run) = row.item.execution.runs.last() {
                tip.push_str(&format!("\n{}", self.run_description(run)));
                if row.item.execution.runs.len() > 1 {
                    tip.push_str(&format!(
                        "\n查看全部 {} 次执行",
                        row.item.execution.runs.len()
                    ));
                }
            }
        }
        tip
    }

    fn week_event(
        &self,
        date: NaiveDate,
        event: &Event,
        column_width: f32,
        lanes: Lanes,
        limits: (f32, f32),
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let row = event.row;
        let focus = self.nav.calendar_details == CalendarDetails::Work
            && Some(row.item.id) == desk.focus
            && self.selected_segment(row).is_none_or(|b| b == event.source);
        let complete = !row.item.status.is_active();
        let tone = self.scope_tone(row.item.home);
        let stripe = if complete { colors().edge } else { tone.line };
        let (top, height) = event_bounds(event.start, event.visual_end(), self.hour_height());
        let (up, down) = event_padding(top, height, limits.0, limits.1);
        let width = column_width * lanes.fraction;
        let gutter = card_gutter(width);
        let tiny = height < 12. || width < 24.;
        let compact = width < 78. || height < 25.;
        let short = height < 17.;
        let offset =
            event.elapsed_on_transition.is_some() || agenda::ambiguous(event.interval, desk.zone);
        let start_label = if offset {
            event
                .interval
                .start
                .with_timezone(&desk.zone)
                .format("%R %:z")
                .to_string()
        } else {
            hhmm(clock(event.interval.start, date, desk.zone))
        };
        let clock = event.elapsed_on_transition.map_or_else(
            || start_label.clone(),
            |elapsed| format!("{start_label} · {elapsed} 分"),
        );
        let tip = self.appointment_note(row);
        #[cfg(feature = "team")]
        let executor = self.event_executor(row);
        // Schedule, completion and selection are independent of run approval.
        let fill = if tiny {
            rgb(if focus { colors().focus } else { stripe })
        } else if focus {
            rgb(colors().selected_tint)
        } else {
            rgb(if complete {
                colors().event_fill
            } else {
                tone.fill
            })
        };
        let target = self
            .event_button(row, date, EventKind::Week(event.source), cx)
            .size_full()
            .aria_label(tip.clone());
        let target = if self.form.is_none() && !cx.has_active_drag() {
            target.tooltip(move |w, cx| hover_work(&tip).build(w, cx))
        } else {
            target
        };
        let mut card = column()
            .w_full()
            .flex_none()
            .h(px(height))
            .rounded(px(5.))
            .bg(fill)
            .hover(|s| s.border_color(rgb(if focus { colors().focus } else { colors().edge })));
        if !tiny {
            card = card
                .relative()
                .border(px(if focus {
                    1.
                } else if short {
                    0.
                } else {
                    1.
                }))
                .border_color(rgb(if focus {
                    colors().focus
                } else if complete {
                    colors().border
                } else {
                    tone.fill
                }))
                .overflow_hidden();
            card = card.child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .h_full()
                    .w(px(2.))
                    .bg(rgb(stripe)),
            );
            let label = appointment_label(&row.item.title, date);
            let (padding, available) = card_spacing(width - gutter * 2.);
            let text_size = if offset && available < 70. && height < 30. {
                10.5
            } else {
                card_font(available, height, compact)
            };
            let line = (text_size + 5.).min(height);
            let (lines, timed) = card_text(label, available, height, text_size, line);
            let start_label = if offset && available < 78. {
                compact_start(event.interval.start, desk.zone)
            } else {
                start_label
            };
            let lines = if offset && !timed { 1 } else { lines };
            let label = if !timed && lines == 1 && (available >= 66. || offset) {
                let prefix = if offset && available < 70. {
                    format!("{} ", start_label.strip_prefix('0').unwrap_or(&start_label))
                } else {
                    format!("{start_label}  ")
                };
                crate::reading::decorated(&prefix, label, "")
            } else {
                time_grid::styled_card_title(label.to_owned(), available, text_size, lines)
            };
            let mut title = if lines > 1 {
                div()
                    .whitespace_normal()
                    .line_clamp(lines)
                    .text_ellipsis()
                    .max_h(px(lines as f32 * line))
            } else {
                div().truncate()
            }
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex_none()
            .text_size(px(text_size))
            .line_height(px(line))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(if complete {
                colors().muted
            } else {
                colors().text
            }))
            .child(label);
            if complete {
                title = title.line_through();
            }
            let used = line * lines as f32 + if timed { 14. } else { 0. };
            // Budget the third line *before* centering. The selected outline
            // occupies three logical pixels and glyphs need a bottom inset.
            let spare = height - used - 5.;
            let transition_line = event.elapsed_on_transition.is_some() && available < 110.;
            let third_line = timed && spare >= 14. && transition_line;
            #[cfg(feature = "team")]
            let actor_line = executor
                .as_ref()
                .filter(|_| timed && !third_line && available >= 35. && spare >= 14.);
            #[cfg(feature = "team")]
            let third_line = third_line || actor_line.is_some();
            let inset = ((spare - if third_line { 14. } else { 0. }) / 2.).clamp(0., 6.);
            card = card.px(px(padding)).pt(px(inset)).child(title);
            let clock = if timed && !offset && available >= 63. {
                agenda::time_label(desk, event.interval)
            } else {
                clock
            };
            let extra_duration = event
                .elapsed_on_transition
                .filter(|_| transition_line && third_line);
            #[cfg(feature = "team")]
            let clock = if actor_line.is_none()
                && !offset
                && timed
                && available >= 92.
                && let Some(actor) = &executor
            {
                format!("{start_label}   {}", actor.label)
            } else {
                clock
            };
            if timed {
                let gap = (height - inset - used - 2.).clamp(0., 5.);
                card = card.child(
                    caption(
                        if (available >= 78. || !offset) && extra_duration.is_none() {
                            clock
                        } else {
                            start_label
                        },
                    )
                    .truncate()
                    .flex_none()
                    .mt(px(if third_line { 0. } else { gap }))
                    .line_height(px(14.))
                    .text_size(px(10.))
                    .text_color(rgb(colors().muted)),
                );
            }
            if let Some(elapsed) = extra_duration {
                card = card.child(
                    caption(format!("{elapsed} 分"))
                        .truncate()
                        .flex_none()
                        .line_height(px(14.))
                        .text_size(px(11.))
                        .text_color(rgb(colors().muted)),
                );
            }
            #[cfg(feature = "team")]
            if let Some(actor) = actor_line {
                card = card.child(actor.caption());
            }
        }
        div()
            .absolute()
            .left(relative(event.lane as f32 * lanes.fraction))
            .w(relative(lanes.fraction))
            .top(px(top - up))
            .h(px(height + up + down))
            .px(px(gutter))
            .overflow_hidden()
            .child(target.pt(px(up)).child(card))
    }

    fn more_events(&self, date: NaiveDate, group: More, cx: &mut Context<Self>) -> Stateful<Div> {
        let (top, height) = event_bounds(group.start, group.end, self.hour_height());
        let hint = format!(
            "{}   ·   另有 {} 项\n{}\n查看该时段全部并行日程",
            DayAxis::new(date, self.shown.zone)
                .map_or_else(String::new, |axis| axis.period(group.start, group.end)),
            group.count,
            group.preview.join("\n")
        );
        let mut badge = column()
            .id(format!("more-{date}-{}", group.start))
            .absolute()
            .top(px(top))
            .right(px(1.))
            .h(px(height))
            .w(px(Lanes::MORE - 2.))
            .rounded(px(4.))
            .items_center()
            .justify_center()
            .overflow_hidden()
            .aria_label(hint.clone())
            .bg(rgb(colors().selected_tint))
            .text_color(rgb(colors().accent))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(colors().select)).underline())
            .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
            .on_click(cx.listener(move |app, _, w, cx| {
                app.show_parallel(date, group.start, group.end, w, cx)
            }));
        if height >= 14. {
            badge = badge.child(div().text_size(px(11.)).line_height(px(13.)).child(
                if group.count < 100 {
                    format!("+{}", group.count)
                } else {
                    "99+".into()
                },
            ));
        }
        badge
    }

    fn month_cell(
        &self,
        day: &Day,
        today: NaiveDate,
        projects: &[&Scope],
        layout: MonthLayout,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let date = day.date;
        let selected = self.shown.view.date;
        let narrow = layout.narrow;
        let due: Vec<_> = projects
            .iter()
            .copied()
            .filter(|s| s.project.is_some_and(|p| p.due == Some(date)))
            .collect();
        let hidden_projects = active_in_week(projects, monday(date))
            .skip(layout.tracks)
            .filter(|s| s.project.is_some_and(|p| p.on(date) && p.due != Some(date)))
            .count();
        let focus = self
            .shown
            .focus
            .filter(|_| self.nav.calendar_details == CalendarDetails::Work && date == selected);
        let work = day.month_items(layout.slots.saturating_sub(due.len()), focus);
        let count = work.len() + due.len();
        let hidden = count.saturating_sub(layout.slots) + hidden_projects;
        let summary = format!(
            "{date}  ·  {} 条日程 · {} 个项目截止，另有 {hidden} 项未展开",
            work.len(),
            due.len()
        );
        let numeral = date_badge(date, today, date == selected)
            .size(px(22.))
            .text_size(px(13.))
            .line_height(px(18.));
        let mut head = row()
            .gap_0()
            .min_w_0()
            .text_color(rgb(if date.month() == selected.month() {
                colors().text
            } else {
                colors().muted
            }))
            .px(px(if narrow { 2. } else { 8. }))
            .h(px(layout.header_height))
            .flex_none()
            .justify_between()
            .border_t_2()
            .border_color(rgb(if date == selected {
                colors().focus
            } else {
                colors().panel
            }))
            .child(numeral);
        if hidden > 0 {
            head = head.child(
                caption(format!("+{hidden}"))
                    .id(format!("month-more-{date}"))
                    .aria_label(summary.clone())
                    .text_size(px(11.))
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(colors().accent))
                    .hover(|s| s.underline())
                    .on_click(cx.listener(move |app, _, w, cx| app.show_date(date, w, cx))),
            );
        }
        let mut cell = column()
            .id(format!("month-cell-{date}"))
            .aria_label(summary.clone())
            .min_w_0()
            .overflow_hidden()
            .flex_1()
            .border_l_1()
            .border_color(rgb(colors().rule))
            .bg(rgb(colors().panel))
            .pb_1()
            .cursor_pointer()
            .tooltip(move |w, cx| hover_note(&summary).build(w, cx))
            .hover(move |s| {
                if date == selected {
                    s
                } else {
                    s.bg(rgb(colors().hover))
                }
            })
            .drag_over::<DragBlock>(|s, _, _, _| {
                s.bg(rgb(colors().select))
                    .border_1()
                    .border_color(rgb(colors().text))
            })
            .on_drop(cx.listener(move |app, item: &DragBlock, w, cx| {
                app.drop_slot(item, date, None, w, cx)
            }))
            .on_click(cx.listener(move |app, _, w, cx| app.show_date(date, w, cx)))
            .child(head)
            .child(div().h(px(21. * layout.tracks as f32)).flex_none());
        let inset = if narrow { 2. } else { 8. };
        for project in due.iter().take(layout.slots) {
            cell = cell.child(
                project_deadline(project, date, narrow, cx)
                    .flex_none()
                    .h(px(layout.item_height))
                    .line_height(px(layout.item_height))
                    .mt(px(layout.gap))
                    .px(px(inset)),
            );
        }
        for Occurrence { row: work, source } in work
            .into_iter()
            .take(layout.slots.saturating_sub(due.len()))
        {
            let deadline = work.item.due == Some(date);
            let label = appointment_label(&work.item.title, date);
            let mut prefix = if deadline {
                "◇ ".to_owned()
            } else {
                String::new()
            };
            if let Some(block) = source
                && !work.item.extra_blocks.is_empty()
            {
                prefix.push_str(&compact_start(block.start, self.shown.zone));
                prefix.push(' ');
            }
            let label =
                crate::reading::decorated(&prefix, label, if deadline { " 截止" } else { "" });
            let mut tip = self.appointment_note(work);
            if deadline {
                tip.push_str("\n点击查看工作，选择「截止」修改日期。");
            }
            let active = work.item.status.is_active();
            let current = self.nav.calendar_details == CalendarDetails::Work
                && self.shown.focus == Some(work.item.id);
            let mut title = div().truncate().child(label);
            if !active {
                title = title.line_through().text_color(rgb(colors().muted));
            }
            let owner = self.scope_tone(work.item.home);
            let mut line = crate::components::row()
                .gap(px(if narrow { 3. } else { 6. }))
                .min_w_0()
                .w_full()
                .h_full()
                .px(px(if narrow { 2. } else { 4. }));
            #[cfg(feature = "team")]
            let run = work
                .item
                .execution
                .runs
                .last()
                .map(|r| icons::icon_at(run_icon(r.status), run_ink(r.status), 12.));
            #[cfg(not(feature = "team"))]
            let run: Option<Div> = None;
            if narrow && run.is_none() {
                line = line
                    .border_l_2()
                    .border_color(rgb(owner.line))
                    .gap_0()
                    .px(px(1.));
            } else if let Some(icon) = run {
                // A run's status is independent of work completion. Preserve
                // the owner's color and the struck title through review.
                line = line.border_l_2().border_color(rgb(owner.line)).child(icon);
            } else if active {
                line = line.child(
                    div()
                        .flex_none()
                        .size(px(6.))
                        .rounded_full()
                        .bg(rgb(owner.line)),
                );
            } else {
                line = line.child(icons::icon_at(Icon::Check, colors().muted, 12.));
            }
            line = line.child(title.flex_1().min_w_0());
            let surface = if current {
                colors().select
            } else if active {
                owner.fill
            } else {
                colors().soft
            };
            cell = cell.child(
                self.event_button(
                    work,
                    date,
                    source.map_or(EventKind::Due, EventKind::Month),
                    cx,
                )
                .aria_label(tip.clone())
                .tooltip(move |w, cx| hover_work(&tip).build(w, cx))
                .mx(px(inset))
                .mt(px(layout.gap))
                .h(px(layout.item_height))
                .flex_none()
                .line_height(px(17.))
                .rounded(px(6.))
                .bg(rgb(surface))
                .border_1()
                .border_color(rgb(if current { colors().focus } else { surface }))
                .text_size(px(11.))
                .text_color(rgb(if deadline && active {
                    colors().amber
                } else {
                    colors().subtle
                }))
                .hover(move |s| {
                    if current {
                        s
                    } else {
                        s.border_color(rgb(colors().edge))
                    }
                })
                .child(line),
            );
        }
        cell
    }

    fn month_grid(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let start = month_start(desk.view.date);
        let rows = MONTH_WEEKS;
        let today = Utc::now().with_timezone(&desk.zone).date_naive();
        let projects = active_projects(self.schedule());
        let header_height = 56.;
        let viewport = height - header_height;
        let anchor = Some((desk.view.date, viewport.round() as u32));
        if self.panels.month_anchor.replace(anchor) != anchor {
            let target = (desk.view.date - start).num_days() as usize / COLUMNS;
            self.nav.month_scroll.scroll_to_item(target);
        }
        let header = row()
            .gap_0()
            .h(px(header_height))
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().rule))
            .children(WEEK.map(|d| {
                caption(format!("周{d}"))
                    .flex_1()
                    .text_center()
                    .text_size(px(11.))
                    .text_color(rgb(colors().muted))
            }));
        let mut weeks = column()
            .id("month-scroll")
            .flex_1()
            .track_scroll(&self.nav.month_scroll)
            .overflow_y_scroll();
        for i in 0..rows {
            let first = start + TimeDelta::days(i as i64 * 7);
            let days = days_from(self.schedule(), first);
            let busiest = days
                .iter()
                .map(|day| {
                    let due = projects
                        .iter()
                        .filter(|s| s.project.is_some_and(|p| p.due == Some(day.date)))
                        .count();
                    day.items().count() + due
                })
                .max()
                .unwrap_or_default();
            let layout =
                MonthLayout::for_week(active_in_week(&projects, first).count(), busiest, width);
            let mut cells = row()
                .relative()
                .gap_0()
                .items_stretch()
                .flex_grow(1.)
                .flex_shrink_0()
                .min_h(px(layout.min_height()))
                .border_b_1()
                .border_color(rgb(colors().rule))
                .children(
                    days.iter()
                        .map(|day| self.month_cell(day, today, &projects, layout, cx)),
                );
            if let Some(bars) = strip(self, &projects, first, layout.tracks, cx) {
                cells = cells.child(
                    bars.absolute()
                        .left_0()
                        .top(px(layout.header_height))
                        .w_full(),
                );
            }
            weeks = weeks.child(cells);
        }
        column()
            .size_full()
            .child(header)
            .child(weeks.children(self.to_schedule(width, cx)))
    }

    pub(super) fn calendar_grid(
        &self,
        month: bool,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let grid = if month {
            self.month_grid(width, height, cx)
        } else {
            self.week_grid(width, height, cx)
        };
        // The work card is paper; the grid sits on the same surface.
        grid.bg(rgb(colors().panel))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::{Cursor, View, WorkItem};

    #[test]
    fn narrow_titles_leave_space_for_ellipsis_and_keep_hour_targets_readable() {
        let width = (480. - WEEK_AXIS) / COLUMNS as f32;
        let lane = width * Lanes::for_column(width, 2).fraction;
        let (_, available) = card_spacing(lane - 2. * card_gutter(lane));
        let font = card_font(available, 42., true);
        assert!(font >= 10. && 2. * font < available);
        // Normal weekly blocks use the 12px type scale, even on a wide day.
        assert_eq!(card_font(105., 62., false), 12.);
        assert_eq!(card_font(64., 15., true), 11.);
        let title = "核对季度安排与交付内容 · 12/14";
        assert_eq!(
            appointment_label(title, "2026-12-14".parse().unwrap()),
            "核对季度安排与交付内容"
        );
        assert_eq!(
            appointment_label(title, "2026-12-15".parse().unwrap()),
            title
        );
        let (lines, _) = card_text(title, available, 42., font, font + 2.);
        assert!(lines >= 2 && lines as f32 * (font + 2.) < 42.);
    }

    #[test]
    fn date_suffix_is_hidden_for_display_only_before_measuring_markdown() {
        let title = "**读书** · 12/14";
        let day = "2026-12-14".parse().unwrap();
        let label = appointment_label(title, day);
        assert_eq!(label, "**读书**");
        assert_eq!(card_text(label, 50., 32., 12., 14.), (1, true));
        assert_eq!(appointment_label(title, day.succ_opt().unwrap()), title);
    }

    #[test]
    fn tall_or_parallel_cards_wrap_titles_and_keep_their_clock_when_it_fits() {
        let long = "整理本周多人参与的项目回顾与分工记录";
        assert_eq!(card_text(long, 56., 35., 12., 14.), (2, false));
        assert_eq!(card_text(long, 56., 62., 12., 14.), (3, true));
        assert_eq!(card_text(long, 20., 70., 12., 14.), (1, false));
        assert_eq!(card_text("读书", 65., 68., 12., 14.), (1, true));
        assert_eq!(card_text("制作主视觉海报", 44., 108., 12., 14.), (3, true));
        assert_eq!(card_text("Coffee", 65., 58., 12., 14.), (1, true));
    }

    #[test]
    fn saved_schedule_reveals_the_evening_without_repositioning_a_visible_slot() {
        let morning = 7. * STANDARD_HOUR;
        let height = 150.;
        let evening = 20 * 60 + 15;
        let top = saved_slot_scroll(morning, height, STANDARD_HOUR, evening, evening + 60).unwrap();
        assert!(top < 20.25 * STANDARD_HOUR && top + height > 21.25 * STANDARD_HOUR);
        assert_eq!(
            saved_slot_scroll(top, height, STANDARD_HOUR, evening, evening + 60),
            None
        );
        assert_eq!(
            saved_slot_scroll(top, height, STANDARD_HOUR, 0, 15),
            Some(0.)
        );
        assert_eq!(
            saved_slot_scroll(morning, height, STANDARD_HOUR, 450, 520),
            None
        );
    }

    #[test]
    fn week_standard_and_adaptive_zoom_preserve_the_top_clock() {
        for height in [124., 210., 420., 589., 720., 1080., 1536., 2160.] {
            assert_eq!(week_unit(height, None), 56.);
            assert!(limited_hours(height, None).is_none());
            for hours in [6, 7, 8, 10, 12] {
                let unit = week_unit(height, Some(hours));
                let top = scaled_offset(-7.25 * STANDARD_HOUR, STANDARD_HOUR, unit);
                assert!((top / unit + 7.25).abs() < 0.00001);
                assert_eq!(scaled_offset(top, 0., unit), top);
                if height < MIN_HOUR * f32::from(hours) {
                    assert_eq!(unit, MIN_HOUR);
                    assert!(limited_hours(height, Some(hours)).is_some());
                } else {
                    assert!((height / unit - f32::from(hours)).abs() < 0.00001);
                    assert_eq!(limited_hours(height, Some(hours)), None);
                }
            }
        }
        assert_eq!(limited_hours(124., Some(12)).as_deref(), Some("约 4.0 h"));
    }

    #[test]
    fn parallel_columns_keep_pairs_visible_and_open_dense_groups_by_count() {
        assert_eq!(Lanes::for_column(36., 2).visible, 0);
        assert_eq!(Lanes::for_column(36., 1).visible, 1);
        let pair = Lanes::for_column(62., 2);
        assert_eq!((pair.visible, pair.fraction), (2, 0.5));
        let triple = Lanes::for_column(150., 3);
        assert_eq!(triple.visible, 1);
        assert_eq!(Lanes::for_column(192., 3).visible, 3);
        let many = Lanes::for_column(150., 6);
        assert_eq!(many.visible, 1);
        assert!((150. * many.fraction * many.visible as f32 + Lanes::MORE - 150.).abs() < 0.01);
        let desk = calendar_fixture();
        let mut day = days_from((&desk).into(), desk.view.date)
            .into_iter()
            .next()
            .unwrap();
        let interval = day.events[0].interval;
        for event in &mut day.events {
            event.interval = interval;
            event.start = 480;
            event.end = 540;
        }
        assign_lanes(&mut day.events);
        let mut hidden = vec![];
        for e in &day.events {
            if e.lane >= many.visible {
                More::push(&mut hidden, e);
            }
        }
        assert_eq!(hidden.len(), 1);
        assert_eq!(
            (hidden[0].start, hidden[0].end, hidden[0].count),
            (480, 540, 4)
        );
        assert_eq!(hidden[0].preview, ["11", "12"]);
        assert_eq!(day.items().count(), 5);
        let selected = Id::from_u128(15);
        let monthly = day.month_items(2, Some(selected));
        assert_eq!(monthly[1].item.id, selected);
        assert_eq!(monthly.len(), day.items().count());
        assert_eq!(day.items().last().unwrap().item.id, selected);
        assert_eq!(day.month_items(0, Some(selected)).len(), monthly.len());
        let target = Id::from_u128(13);
        day.prioritize(Some(target), 150.);
        assert_eq!(
            day.events
                .iter()
                .find(|e| e.row.item.id == target)
                .unwrap()
                .lane,
            0
        );
        let mut lanes: Vec<_> = day.events.iter().map(|e| e.lane).collect();
        lanes.sort();
        assert_eq!(lanes, [0, 1, 2, 3, 4]);
    }

    #[test]
    fn short_adjacent_events_do_not_reserve_artificial_half_hours() {
        let desk = calendar_fixture();
        let mut week = days_from((&desk).into(), desk.view.date);
        let events = &mut week[0].events;
        let base = events[0].interval.start;
        for (i, e) in events.iter_mut().enumerate() {
            e.interval.start = base + TimeDelta::minutes(5 * i as i64);
            e.interval.end = e.interval.start + TimeDelta::minutes(5);
            e.start = 420 + 5 * i as u32;
            e.end = e.start + 5;
        }
        assign_lanes(events);
        for event in events {
            assert_eq!((event.lane, event.width), (0, 1));
            let (y, height) = event_bounds(event.start, event.visual_end(), 80.);
            assert!(y + height <= event.end as f32 * 80. / 60.);
        }
    }

    #[test]
    fn ordinary_events_leave_two_pixels_above_and_below_the_interval() {
        assert_eq!(event_bounds(540, 630, 56.), (506., 80.));
        assert_eq!(event_bounds(630, 750, 56.), (590., 108.));
    }

    #[test]
    fn tiny_event_targets_expand_only_in_unused_space_without_shifting_the_interval() {
        let desk = calendar_fixture();
        let mut week = days_from((&desk).into(), desk.view.date);
        let event = &mut week[0].events[0];
        for unit in [MIN_HOUR, STANDARD_HOUR, 81.75] {
            for start in [0, 420, 1439] {
                event.start = start;
                event.end = start + 1;
                let (top, h) = event_bounds(start, event.end, unit);
                let (lower, upper) = event_limits(event, 0, 1440, 1440, unit);
                let (up, down) = event_padding(top, h, lower, upper);
                assert!((h + up + down - 22.).abs() < 0.001);
                assert!(top - up >= 0. && top + h + down <= 24. * unit + 0.001);
            }
            event.start = 421;
            event.end = 425;
            let (top, h) = event_bounds(event.start, event.end, unit);
            for (prior, next) in [(421, 425), (419, 428), (422, 424)] {
                let (lo, hi) = event_limits(event, prior, next, 1440, unit);
                let (up, down) = event_padding(top, h, lo, hi);
                assert!(top - up >= lo.min(top) - 0.001);
                assert!(top + h + down <= hi.max(top + h) + 0.001);
            }
        }
    }

    #[test]
    fn monthly_gutters_are_chosen_for_the_actual_day_cell() {
        for paper in [390., 742., 830., 839.] {
            assert!(MonthLayout::for_week(0, 4, paper).narrow);
        }
        assert!(!MonthLayout::for_week(0, 4, 840.).narrow);
    }

    #[test]
    fn monthly_tracks_never_obscure_the_last_visible_row() {
        for count in 0..10 {
            for projects in 0..10 {
                let layout = MonthLayout::for_week(projects, count, 390.);
                assert!(layout.narrow);
                assert_eq!(layout.tracks, projects.min(3));
                assert_eq!(layout.slots, count.min(4));
                let rows = layout.slots as f32 * (layout.item_height + layout.gap);
                assert!(
                    layout.min_height()
                        >= layout.header_height + layout.tracks as f32 * 21. + rows + 8.
                );
            }
        }
        assert_eq!(MonthLayout::for_week(0, 0, 840.).min_height(), 100.);
        assert_eq!(MonthLayout::for_week(0, 4, 840.).min_height(), 152.);
        assert_eq!(MonthLayout::for_week(0, 5, 840.).min_height(), 152.);
    }

    #[test]
    fn work_sort_keeps_filter_and_mark_order_and_ties_break_by_id() {
        use navigation::ItemSort;
        let mut desk = calendar_fixture();
        let date = desk.view.date;
        let rows = &mut Arc::make_mut(&mut desk.view).rows;
        rows.retain(|r| !r.item.inbox);
        rows[0].item.due = Some(date.succ_opt().unwrap());
        rows[1].item.due = Some(date);
        rows[1].item.title = "同名".into();
        rows[2].item.title = "同名".into();
        rows[2].item.due = Some(date);
        rows[1].item.block = None;
        rows[2].item.block = None;
        rows.swap(1, 2);
        let marked = [12, 10].map(Id::from_u128);
        let mut nav = Navigation {
            mode: Mode::Items,
            marked: marked.to_vec(),
            ..Default::default()
        };
        let ids = |nav: &Navigation| {
            nav.indices(&desk)
                .into_iter()
                .map(|i| desk.view.rows[i].item.id.as_u128())
                .collect::<Vec<_>>()
        };
        nav.item_sort = ItemSort::Deadline;
        assert_eq!(ids(&nav), [11, 12, 10, 13, 15]);
        nav.item_sort = ItemSort::Start;
        assert_eq!(ids(&nav), [10, 13, 15, 11, 12]);
        nav.item_sort = ItemSort::Title;
        nav.filter = Filter::Unscheduled;
        assert_eq!(ids(&nav), [11, 12]);
        nav.query = "同名".into();
        assert_eq!(ids(&nav), [11, 12]);
        assert_eq!(nav.marked, marked);
    }

    #[test]
    fn month_shows_complete_weeks_across_years() {
        let date = |s: &str| s.parse::<NaiveDate>().unwrap();
        for (day, first) in [
            ("2026-12-18", "2026-11-30"),
            ("2027-05-18", "2027-04-26"),
            ("2027-02-28", "2027-02-01"),
        ] {
            let start = month_start(date(day));
            assert_eq!(start, date(first));
            let end = start + TimeDelta::days((MONTH_WEEKS * COLUMNS - 1) as i64);
            assert_eq!(end.weekday(), chrono::Weekday::Sun);
            assert!(
                end >= date(day).with_day(1).unwrap() + chrono::Months::new(1) - TimeDelta::days(1)
            );
        }
    }

    #[test]
    fn compact_timeline_keeps_the_reference_day_and_wide_layout_shows_seven() {
        let first = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        for day in 0..COLUMNS {
            let date = first + TimeDelta::days(day as i64);
            for width in [300., 390., 490., WEEK_BREAKPOINT - 1.] {
                assert_eq!(timeline_days(width, date), day..day + 1);
            }
            for width in [WEEK_BREAKPOINT, 609., 640., 676., 980.] {
                assert_eq!(timeline_days(width, date), 0..COLUMNS);
            }
        }
    }

    #[test]
    fn repeated_hour_keeps_elapsed_minutes_and_a_visible_block() {
        let block = TimeBlock {
            start: "2026-11-01T05:30:00Z".parse().unwrap(),
            end: "2026-11-01T06:30:00Z".parse().unwrap(),
        };
        let zone = chrono_tz::America::New_York;
        assert_eq!(transition_minutes(block, zone), Some(60));
        assert_eq!(transition_minutes(block, chrono_tz::UTC), None);
        let day = block.start.with_timezone(&zone).date_naive();
        let s = clock(block.start, day, zone);
        assert_eq!(s, clock(block.end, day, zone));
        let mut desk = calendar_fixture();
        desk.zone = zone;
        Arc::make_mut(&mut desk.view).rows[0].item.block = Some(block);
        let days = days_from((&desk).into(), day);
        let event = days[0].events.iter().find(|e| e.start == s).unwrap();
        assert_eq!(event.visual_end() - s, 60);
    }

    #[test]
    fn both_occurrences_of_autumn_clocks_have_distinct_labels_and_positions() {
        let mut desk = calendar_fixture();
        let zone = chrono_tz::America::New_York;
        desk.zone = zone;
        let day = "2026-11-01".parse().unwrap();
        let view = Arc::make_mut(&mut desk.view);
        view.date = day;
        let early = TimeBlock {
            start: "2026-11-01T05:05:00Z".parse().unwrap(),
            end: "2026-11-01T05:30:00Z".parse().unwrap(),
        };
        let late = TimeBlock {
            start: early.start + TimeDelta::hours(1),
            end: early.end + TimeDelta::hours(1),
        };
        view.rows[0].item.block = Some(early);
        view.rows[1].item.block = Some(late);
        assert_eq!(agenda::time_label(&desk, early), "01:05–01:30 -04:00");
        assert_eq!(agenda::time_label(&desk, late), "01:05–01:30 -05:00");
        assert_eq!(compact_start(early.start, zone), "01:05¹");
        assert_eq!(compact_start(late.start, zone), "01:05²");
        let days = days_from((&desk).into(), day);
        let positions: Vec<_> = days[0]
            .events
            .iter()
            .map(|e| (e.start, e.end, e.width))
            .collect();
        assert_eq!(positions, [(65, 90, 1), (125, 150, 1)]);
        let stats = overview::totals(&desk, day, day);
        assert_eq!((stats.covered, stats.parallel), (50, 0));
        let crossing = TimeBlock {
            start: early.end,
            end: late.end,
        };
        assert_eq!(project_minutes(crossing, day, zone), Some((90, 150)));
        Arc::make_mut(&mut desk.view).rows[2].item.block = Some(crossing);
        let days = days_from((&desk).into(), day);
        let positions: Vec<_> = days[0]
            .events
            .iter()
            .map(|e| (e.start, e.end, e.width))
            .collect();
        assert_eq!(positions, [(65, 90, 1), (90, 150, 2), (125, 150, 2)]);
        let stats = overview::totals(&desk, day, day);
        assert_eq!((stats.covered, stats.parallel), (85, 25));
    }

    #[test]
    fn durations_use_elapsed_time_and_drops_require_unambiguous_clocks() {
        let zone = chrono_tz::America::New_York;
        let day = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let block = TimeBlock {
            start: "2026-11-01T04:00:00Z".parse().unwrap(),
            end: "2026-11-02T05:00:00Z".parse().unwrap(),
        };
        assert_eq!(day_minutes(block, day, zone), 25 * 60);
        assert_eq!(day_minutes(block, day.succ_opt().unwrap(), zone), 0);
        assert_eq!(
            place_block(day.and_hms_opt(1, 30, 0).unwrap(), None, zone),
            None
        );
        let spring = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        assert_eq!(
            place_block(spring.and_hms_opt(2, 30, 0).unwrap(), None, zone),
            None
        );
        assert_eq!(
            place_block(spring.and_hms_opt(1, 30, 0).unwrap(), None, zone)
                .map(|b| b.end.with_timezone(&zone).naive_local()),
            spring.and_hms_opt(3, 30, 0)
        );
        let precise = TimeBlock {
            start: block.start,
            end: block.start + TimeDelta::seconds(3605),
        };
        let moved = place_block(day.and_hms_opt(0, 30, 0).unwrap(), Some(precise), zone).unwrap();
        assert_eq!(moved.end - moved.start, TimeDelta::seconds(3605));
        let shift = mcbtodo_client::desk::shift_block;
        let next = shift(moved, 1, zone).unwrap();
        assert_eq!(next.start - moved.start, TimeDelta::hours(25));
        assert_eq!(next.end - next.start, TimeDelta::seconds(3605));
        let ambiguous = place_block(
            day.pred_opt().unwrap().and_hms_opt(1, 30, 0).unwrap(),
            None,
            zone,
        )
        .unwrap();
        assert!(shift(ambiguous, 1, zone).is_none());
        assert_eq!(
            moved.end,
            "2026-11-01T05:30:05Z".parse::<DateTime<Utc>>().unwrap()
        );
    }

    pub(super) fn calendar_fixture() -> Desk {
        let zone = chrono_tz::Asia::Shanghai;
        let date: NaiveDate = "2026-12-14".parse().unwrap();
        let instant = |minutes| {
            (date
                .and_hms_opt(0, 0, 0)
                .unwrap()
                .and_local_timezone(zone)
                .unwrap()
                + TimeDelta::minutes(minutes))
            .to_utc()
        };
        let root = Id::from_u128(1);
        let row = |n, start, end, inbox| Row {
            item: WorkItem {
                id: Id::from_u128(n),
                home: root,
                rev: 1,
                title: n.to_string(),
                status: Default::default(),
                inbox,
                due: None,
                block: Some(TimeBlock {
                    start: instant(start),
                    end: instant(end),
                }),
                extra_blocks: vec![],
                execution: Default::default(),
            },
            requires: vec![],
            dependents: vec![],
            blocked_by: vec![],
            outside_blockers: None,
            ready: true,
            today: true,
            overdue: false,
            yesterday: false,
            unscheduled: false,
        };
        let view = View {
            cursor: Cursor {
                root,
                epoch: Id::from_u128(2),
                seq: 3,
                digest: String::new(),
            },
            timezone: zone.to_string(),
            date,
            rows: vec![
                row(10, -30, 30, false),
                row(11, 0, 60, false),
                row(12, 30, 55, false),
                row(13, 60, 120, false),
                row(14, 90, 140, true),
                row(15, 1410, 1500, false),
            ],
        };
        Desk::from_view("socket".into(), "vault".into(), zone, None, view)
    }

    #[test]
    fn segments_preserve_the_source_across_midnight_and_repeat_within_one_day() {
        let mut desk = calendar_fixture();
        let row = &mut Arc::make_mut(&mut desk.view).rows[0];
        let id = row.item.id;
        let first = row.item.block.unwrap();
        let added = TimeBlock {
            start: first.start + TimeDelta::days(1),
            end: first.end + TimeDelta::days(1),
        };
        row.item.extra_blocks.push(added);
        let week = days_from((&desk).into(), desk.view.date);
        let same_day: Vec<_> = week[0]
            .events
            .iter()
            .filter(|e| e.row.item.id == id)
            .collect();
        assert_eq!(same_day.len(), 2);
        assert_eq!((same_day[0].source, same_day[1].source), (first, added));
        assert_eq!(
            week[1].items().find(|e| e.item.id == id).unwrap().source,
            Some(added)
        );
        assert_eq!(
            overview::totals(&desk, desk.view.date, desk.view.date).blocks,
            6
        );
        assert_eq!(
            week[1]
                .events
                .iter()
                .filter(|e| e.row.item.id == id)
                .count(),
            1
        );
        assert_eq!(week[0].items().filter(|r| r.item.id == id).count(), 2);
    }

    #[test]
    fn date_details_match_week_and_month_including_deadlines_and_midnight() {
        let mut desk = calendar_fixture();
        let date = desk.view.date;
        let next = date.succ_opt().unwrap();
        let view = Arc::make_mut(&mut desk.view);
        view.rows[0].item.due = Some(date);
        view.rows[1].item.due = Some(next);
        view.rows[4].item.due = Some(next); // inbox
        let ids = |desk: &Desk| {
            details::details_rows(desk.into(), None)
                .into_iter()
                .map(|r| r.item.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&desk), [10, 11, 12, 13, 15].map(Id::from_u128));
        Arc::make_mut(&mut desk.view).date = next;
        let first = month_start(next);
        let offset = (next - first).num_days() as usize;
        let week = days_from(
            (&desk).into(),
            first + TimeDelta::weeks((offset / COLUMNS) as i64),
        );
        let cell = &week[offset % COLUMNS];
        assert_eq!(cell.date, next);
        assert_eq!(ids(&desk), [11, 15].map(Id::from_u128));
        assert_eq!(cell.items().count(), ids(&desk).len());
        assert_eq!(
            details::details_rows((&desk).into(), Some(Id::from_u128(1))).len(),
            5
        );
        Arc::make_mut(&mut desk.view).date = next.succ_opt().unwrap();
        assert!(ids(&desk).is_empty());
    }

    #[test]
    fn filtered_week_month_and_inspector_use_only_visible_occurrences_across_years() {
        let mut desk = calendar_fixture();
        let end: NaiveDate = "2026-12-31".parse().unwrap();
        let next = end.succ_opt().unwrap();
        let view = Arc::make_mut(&mut desk.view);
        let delta = end - view.date;
        view.date = next;
        for row in &mut view.rows {
            if let Some(b) = &mut row.item.block {
                b.start += delta;
                b.end += delta;
            }
            row.item.due = Some(next);
        }
        let visible = &mut view.rows[5].item;
        let mut second = visible.block.unwrap();
        second.start += TimeDelta::hours(3);
        second.end += TimeDelta::hours(3);
        visible.extra_blocks.push(second);
        let board = Schedule {
            desk: &desk,
            rows: &desk.view.rows[5..],
            homes: None,
        };
        for start in [end, month_start(next)] {
            let projected = days_from(board, start);
            let day = projected.iter().find(|d| d.date == next).unwrap();
            assert_eq!(
                day.items().map(|r| r.row.item.id).collect::<Vec<_>>(),
                [Id::from_u128(15); 2]
            );
            assert_eq!(day.deadlines.len(), 1);
        }
        assert!(
            details::details_rows(board, None)
                .iter()
                .all(|r| r.item.id == Id::from_u128(15))
        );
        assert_eq!(details::details_rows(board, None).len(), 2);
        assert_eq!(desk.view.rows.len(), 6);
    }

    #[test]
    fn pending_strip_excludes_the_inbox_completed_work_and_old_blocks() {
        let mut desk = calendar_fixture();
        let view = Arc::make_mut(&mut desk.view);
        let date = view.date;
        view.rows[0].unscheduled = true; // stale block may need review, but already has a time
        view.rows[1].item.status = mcbtodo_client::model::WorkItemStatus::Completed;
        view.rows[1].item.block = None;
        view.rows[4].item.block = None; // inbox
        assert!(schedule::pending(&desk.view.rows).is_empty());
        let view = Arc::make_mut(&mut desk.view);
        view.rows[2].item.block = None;
        view.rows[3].item.block = None;
        view.rows[3].item.due = Some(date);
        let nav = navigation::Navigation::default();
        assert_eq!(nav.item_section(&view.rows[0]).1, "已过时段");
        assert_eq!(nav.item_section(&view.rows[1]).1, "已完成");
        assert_eq!(nav.item_section(&view.rows[2]).1, "待安排");
        assert_eq!(nav.item_section(&view.rows[4]).1, "收件箱");
        let ids = schedule::pending(&desk.view.rows)
            .iter()
            .map(|r| r.item.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [13, 12].map(Id::from_u128));
    }

    #[test]
    fn week_clips_cross_day_events_skips_inbox_and_reclaims_overlap_lanes() {
        let desk = calendar_fixture();
        let date = desk.view.date;
        let days = days_from((&desk).into(), date);
        let layout: Vec<_> = days[0]
            .events
            .iter()
            .map(|e| (e.start, e.end, e.lane, e.width))
            .collect();
        assert_eq!(
            layout,
            [
                (0, 30, 0, 2),
                (0, 60, 1, 2),
                (30, 55, 0, 2),
                (60, 120, 0, 1),
                (1410, 1440, 0, 1)
            ]
        );
        let stats = overview::totals(&desk, date, date.succ_opt().unwrap());
        assert_eq!((stats.blocks, stats.planned, stats.done), (5, 265, 0));
        assert_eq!((stats.covered, stats.parallel), (210, 55));
        assert_eq!(days[1].events[0].row.item.id, Id::from_u128(15));
    }
}
