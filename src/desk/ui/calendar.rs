//! One calendar projection over the selected Scope. The grid uses civil
//! hours, but duration and day membership are computed on absolute instants.
mod details;
mod rhythm;
mod schedule;
use super::*;
use chrome::{control, minutes};
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Timelike, Utc};
use chrono_tz::Tz;
use gpui_kit::{AppContext as _, ParentElement as _, Styled as _, point, relative};
use mcbtodo_client::model::{
    time::{DateSpan, date_window},
    workspace::{Cursor, Scope},
};
use navigation::CalendarDetails;
use schedule::DragBlock;

const COLUMNS: usize = 7;
// Use the actual scrolling viewport, in GPUI logical pixels. A minimal
// scale keeps the 30-minute targets usable in unusually short windows.
const MIN_HOUR: f32 = 31.;

fn week_unit(viewport: f32, hours: u8) -> f32 {
    (viewport / f32::from(hours.max(1))).ceil().max(MIN_HOUR)
}

impl Workbench {
    pub(super) fn fit_week(&mut self, height: f32) {
        if self.nav.mode != Mode::Week {
            return;
        }
        let viewport = f32::from(self.week_scroll.bounds().size.height);
        // Before GPUI lays out the headers, project strips and optional
        // tray, estimate the first frame only. The timeline measures itself.
        let viewport = if viewport > 0. {
            viewport
        } else {
            height * 0.72
        };
        let next = week_unit(viewport, crate::appearance::preferences().week_hours());
        let previous = self.nav.week_unit;
        if next != previous {
            if previous > 0. {
                let top = self.week_scroll.offset().y.to_f64() as f32 / previous;
                self.week_scroll.set_offset(point(px(0.), px(top * next)));
            }
            self.nav.week_unit = next;
        }
    }
    // An item may be outside working hours or below the old scroll position.
    // Align to its local time even when we enter the week from a different view.
    pub(super) fn reveal_week_time(&mut self, start: DateTime<Tz>, height: f32) {
        self.fit_week(height);
        let hour = start.num_seconds_from_midnight() as f32 / 3600.;
        let y = (hour - 1.).max(0.) * self.hour_height();
        self.week_scroll.set_offset(point(px(0.), px(-y)));
    }
    fn hour_height(&self) -> f32 {
        self.nav.week_unit.max(MIN_HOUR)
    }
}

fn monday(date: NaiveDate) -> NaiveDate {
    date - TimeDelta::days(date.weekday().num_days_from_monday().into())
}

fn month_bounds(date: NaiveDate) -> (NaiveDate, usize) {
    let first = date.with_day(1).unwrap();
    let start = monday(first);
    let next = first + chrono::Months::new(1);
    (start, ((next - start).num_days() as usize).div_ceil(7))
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

fn clock(instant: DateTime<Utc>, day: NaiveDate, zone: Tz) -> u32 {
    let local = instant.with_timezone(&zone);
    if local.date_naive() > day {
        1440
    } else {
        local.num_seconds_from_midnight() / 60
    }
}

fn hhmm(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

// The same note serves a full-width schedule, a 30-pixel lane and the
// member chooser. Let the title wrap independently of its metadata.
pub(super) fn hover_note(text: &str) -> gpui_kit::component::tooltip::Tooltip {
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
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading.to_owned()),
                )
                .child(div().text_size(px(12.)).child(detail.to_owned()))
        } else {
            note.child(text.clone())
        }
    })
}

struct Event<'a> {
    row: &'a Row,
    start: u32,
    end: u32,
    lane: usize,
    width: usize,
}

impl Event<'_> {
    // A short event doesn't reserve a whole half-hour. Use the very same
    // bounds for layout and painting, even on a repeated civil clock hour.
    fn visual_end(&self) -> u32 {
        self.end.max(self.start + 1).min(1440)
    }
}

fn assign_lanes(events: &mut [Event<'_>]) {
    events.sort_by_key(|e| (e.start, e.end, e.row.item.id));
    // Reclaim full width as soon as the entire overlapping group has ended.
    let mut group = 0;
    let mut through = 0;
    let mut ends = Vec::<u32>::new();
    for i in 0..events.len() {
        if events[i].start >= through {
            for e in &mut events[group..i] {
                e.width = ends.len();
            }
            group = i;
            ends.clear();
        }
        let e = &mut events[i];
        let end = e.visual_end();
        through = through.max(end);
        e.lane = ends
            .iter()
            .position(|&t| t <= e.start)
            .unwrap_or(ends.len());
        if e.lane == ends.len() {
            ends.push(end);
        } else {
            ends[e.lane] = end;
        }
    }
    for e in &mut events[group..] {
        e.width = ends.len();
    }
}

// Equal columns inside one connected set of simultaneous appointments.
// Keep a pair side by side even on a narrow phone-sized grid. Larger
// clusters get a separate rail for "+N" instead of illegible slivers.
#[derive(Debug, Clone, Copy)]
struct Lanes {
    visible: usize,
    fraction: f32,
}

impl Lanes {
    const MORE: f32 = 28.;
    const READABLE: f32 = 43.;

    fn for_column(width: f32, lanes: usize) -> Self {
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
                last.preview.push(event.row.item.title.clone());
            }
        } else {
            groups.push(Self {
                start: event.start,
                end: event.visual_end(),
                count: 1,
                preview: vec![event.row.item.title.clone()],
            });
        }
    }
}

fn event_bounds(start: u32, end: u32, unit: f32) -> (f32, f32) {
    let top = start as f32 * unit / 60.;
    let span = (end - start) as f32 * unit / 60.;
    let inset = (span * 0.08).min(1.);
    (top + inset, (span - 2. * inset).max(1.))
}

struct Day<'a> {
    date: NaiveDate,
    events: Vec<Event<'a>>,
    deadlines: Vec<&'a Row>,
}

impl<'a> Day<'a> {
    fn retain(&mut self, keep: impl Fn(&Row) -> bool) {
        self.deadlines.retain(|r| keep(r));
        self.events.retain(|e| keep(e.row));
        assign_lanes(&mut self.events);
    }

    // The month cell and the selected date must count the same rows. A
    // scheduled deadline appears once, at its time, after due-only work.
    fn items(&self) -> impl Iterator<Item = &'a Row> + '_ {
        self.deadlines
            .iter()
            .copied()
            .filter(move |r| !self.events.iter().any(|e| e.row.item.id == r.item.id))
            .chain(self.events.iter().map(|e| e.row))
    }
}

fn days_from(desk: &Desk, start: NaiveDate) -> [Day<'_>; COLUMNS] {
    let mut days = std::array::from_fn(|i| Day {
        date: start + TimeDelta::days(i as i64),
        events: vec![],
        deadlines: vec![],
    });
    let zone = desk.zone;
    for row in desk.view.rows.iter().filter(|r| overview::on_calendar(r)) {
        if let Some(due) = row.item.due
            && let Some(day) = days.get_mut((due - start).num_days() as usize)
        {
            day.deadlines.push(row);
        }
        let Some(block) = row.item.block else {
            continue;
        };
        let first = (block.start.with_timezone(&zone).date_naive() - start)
            .num_days()
            .max(0);
        let last = (block.end.with_timezone(&zone).date_naive() - start)
            .num_days()
            .min(COLUMNS as i64 - 1);
        for n in first..=last {
            let day = &mut days[n as usize];
            let Some(part) = clipped(block, day.date, zone) else {
                continue;
            };
            let start = clock(part.start, day.date, zone);
            let end = clock(part.end, day.date, zone);
            day.events.push(Event {
                row,
                start,
                end,
                lane: 0,
                width: 1,
            });
        }
    }
    for day in &mut days {
        assign_lanes(&mut day.events);
    }
    days
}

fn selected_bg(date: NaiveDate, selected: NaiveDate) -> u32 {
    if date == selected {
        colors().blue_fill
    } else if date.weekday().num_days_from_monday() >= 5 {
        colors().panel
    } else {
        colors().bg
    }
}

fn date_badge(day: NaiveDate, selected: NaiveDate, today: NaiveDate) -> Div {
    let active = day == selected;
    let ink = if active {
        colors().bg
    } else if day == today {
        colors().blue
    } else {
        colors().text
    };
    let badge = div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .flex_none()
        .rounded_full()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(ink))
        .child(day.day().to_string());
    if active {
        badge.bg(rgb(if day == today {
            colors().red
        } else {
            colors().blue
        }))
    } else if day == today {
        badge
            .border_1()
            .border_color(rgb(colors().red))
            .text_color(rgb(colors().red))
    } else if day.month() != selected.month() {
        badge.text_color(rgb(colors().muted))
    } else {
        badge
    }
}

pub(super) fn scope_color(desk: &Desk, id: Id) -> (u32, u32) {
    let t = overview::scope_tone(desk, id);
    (t.ink, t.fill)
}

/// A project has its own dates, even before it owns any scheduled work.
/// Only use the server's visible directory and current board.
pub(super) fn active_projects(desk: &Desk) -> Vec<&Scope> {
    let mut homes: std::collections::HashSet<_> = desk
        .view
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
        .id(format!("project-due-{date}"))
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

fn strip(
    desk: &Desk,
    projects: &[&Scope],
    monday: NaiveDate,
    cap: usize,
    cx: &mut Context<Workbench>,
) -> Option<Div> {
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
        let (accent, bg) = scope_color(desk, id);
        let before = if range.start() < monday { "‹  " } else { "" };
        let after = if range.through() > sunday {
            "  ›"
        } else {
            ""
        };
        let mut total = 0;
        let mut done = 0;
        for r in desk
            .view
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
// Leave shaping and grapheme-safe truncation to GPUI.
fn card_font(available: f32, height: f32, compact: bool) -> f32 {
    let normal = if height < 18. {
        11.
    } else if compact {
        12.
    } else {
        13.
    };
    ((available - 1.) / 2.).clamp(10., normal)
}

// Avoid wasting a tall parallel lane on a single clipped line. Preserve
// clock space when two title lines and the time comfortably fit together.
fn card_text(label: &str, width: f32, height: f32, size: f32, line: f32) -> (usize, bool) {
    let mut timed = width >= 34. && height >= line + 17.;
    if width < 2. * size {
        return (1, timed);
    }
    let ink: f32 = label
        .chars()
        .map(|c| if c.is_ascii() { 0.57 } else { 1. })
        .sum();
    let needed = ((ink * size / width).ceil() as usize).clamp(1, 3);
    if needed > 1 && width < 80. && height < line * 2. + 18. && height >= line * 2. + 3. {
        timed = false;
    }
    let budget = height - if timed { 18. } else { 3. };
    let lines = ((budget / line).floor() as usize).clamp(1, needed);
    (lines, timed)
}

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
        let selected = self.shown.view.date;
        let stats = overview::totals_matching(&self.shown, date, date, |r| self.week_matches(r));
        let weekday = WEEK[date.weekday().num_days_from_monday() as usize];
        let cell = (width - schedule::axis(width)) / 7.;
        let day_text = if cell < 70. {
            weekday.to_owned()
        } else {
            format!("周{weekday}")
        };
        let actual = (elapsed > TimeDelta::zero()).then(|| rhythm::duration_text(elapsed));
        let mut load = if stats.blocks == 0
            && let Some(actual) = &actual
        {
            format!("实 {actual}")
        } else if stats.blocks == 0 {
            "—".to_owned()
        } else if stats.covered == 0 {
            "<1 分".to_owned()
        } else if cell >= 100. && stats.parallel == 0 {
            format!("{} 项  ·  {}", stats.blocks, minutes(stats.covered))
        } else {
            minutes(stats.covered)
        };
        let ink = if stats.parallel > 0 {
            if cell >= 124. {
                load.push_str(&format!("  并行 {}", minutes(stats.parallel)));
            } else {
                load.push_str(" ∥");
            }
            colors().violet
        } else if stats.blocks == 0 && actual.is_some() {
            colors().mint
        } else {
            colors().subtle
        };
        let mut tip = format!(
            "{date}  ·  已排 {}  ·  并行 {}  ·  累计工时 {}",
            minutes(stats.covered),
            minutes(stats.parallel),
            minutes(stats.planned)
        );
        if let Some(actual) = actual {
            tip.push_str(&format!("\n实际累计 {actual}"));
        }
        let mut progress = row()
            .gap_0()
            .w_full()
            .flex_none()
            .rounded_full()
            .overflow_hidden()
            .h(px(3.))
            .bg(rgb(colors().rule));
        // Equal 24-hour baselines make busy days visible across the week.
        if stats.covered > 0 {
            progress = progress.child(
                div()
                    .h_full()
                    .flex_none()
                    .w(relative(
                        ((stats.covered - stats.parallel) as f32 / 1440.).min(1.),
                    ))
                    .bg(rgb(if date == selected {
                        colors().blue
                    } else {
                        colors().sky
                    })),
            );
            if stats.parallel > 0 {
                progress = progress.child(
                    div()
                        .h_full()
                        .min_w(px(3.))
                        .flex_none()
                        .w(relative(stats.parallel as f32 / 1440.))
                        .bg(rgb(colors().violet)),
                );
            }
        }
        column()
            .id(format!("week-head-{date}"))
            .flex_1()
            .h_full()
            .overflow_hidden()
            .justify_center()
            .items_center()
            .border_l_1()
            .border_color(rgb(colors().rule))
            .bg(rgb(selected_bg(date, selected)))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)))
            .on_click(cx.listener(move |app, _, w, cx| app.show_date(date, w, cx)))
            .tooltip(move |w, cx| hover_note(&tip).build(w, cx))
            .child(
                row()
                    .gap(px(if cell < 60. { 0. } else { 4. }))
                    .child(date_badge(date, selected, today))
                    .child(
                        caption(day_text)
                            .text_size(px(if cell < 85. { 11.5 } else { 13.5 }))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(15.))
                            .text_color(rgb(if date == selected {
                                colors().blue
                            } else {
                                colors().muted
                            })),
                    ),
            )
            .child(
                caption(load)
                    .w_full()
                    .text_center()
                    .truncate()
                    .text_size(px(if cell < 75. { 10. } else { 12. }))
                    .font_weight(FontWeight::MEDIUM)
                    .line_height(px(14.))
                    .text_color(rgb(ink)),
            )
            .child(div().w_full().pt(px(3.)).px(px(6.)).child(progress))
    }

    fn week_grid(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let first = monday(desk.view.date);
        let mut days = days_from(desk, first);
        let selection = self.week_actor();
        let rhythm = rhythm::Rhythm::new(desk, &days, selection.as_ref());
        if selection.is_some() {
            for day in &mut days {
                day.retain(|r| self.week_matches(r));
            }
        }
        let today = Utc::now().with_timezone(&desk.zone).date_naive();
        let narrow = width < 720.;
        let axis = schedule::axis(width);
        let axis_label = |s: &'static str| {
            caption(s)
                .w(px(axis))
                .text_center()
                .text_size(px(12.))
                .flex_none()
        };
        let header = row()
            .h(px(if height < 475. { 51. } else { 58. }))
            .gap_0()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(rhythm.legend(self, width, height, selection.is_some(), cx))
            .children(days.iter().enumerate().map(|(i, d)| {
                self.day_header(d, today, width, rhythm.elapsed(i, selection.as_ref()), cx)
            }));
        let mut grid = column().size_full().child(header).children(rhythm.band(
            first,
            width,
            height,
            selection.as_ref(),
            self.nav.week_expanded,
            cx,
        ));
        let projects = active_projects(desk);
        let cap = if height < 555. {
            1
        } else if height < 760. {
            2
        } else {
            3
        };
        if let Some(bars) = strip(desk, &projects, first, cap, cx) {
            grid = grid.child(
                row()
                    .gap_0()
                    .flex_none()
                    .child(axis_label("项目"))
                    .child(bars.flex_1().border_l_1().border_color(rgb(colors().rule))),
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
                    .child(axis_label("截止"))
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
                                self.event_button(event, date, "deadline", cx)
                                    .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                                    .text_color(rgb(colors().amber))
                                    .text_size(px(12.))
                                    .hover(|s| s.bg(rgb(colors().hover)))
                                    .child(
                                        div().truncate().child(format!("◇ {}", event.item.title)),
                                    ),
                            );
                        }
                        col
                    })),
            );
        }
        grid.child(self.timeline(&days, width, cx))
            .children(self.to_schedule(width, cx))
    }

    fn open_appointment(
        &mut self,
        id: Id,
        date: NaiveDate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some() || self.sending {
            return;
        }
        self.pick_event(id, date, w, cx);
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
            agenda::scope_name(desk, row.item.home),
            inspect::status(row).0
        );
        if let Some(block) = row.item.block {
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
        column: f32,
        lanes: Lanes,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let row = event.row;
        let focus = self.nav.calendar_details == CalendarDetails::Work
            && Some(row.item.id) == desk.focus
            && !self.nav.hide_details;
        let complete = !row.item.status.is_active();
        let tone = overview::scope_tone(desk, row.item.home);
        let stripe = if complete { colors().edge } else { tone.line };
        let (top, height) = event_bounds(event.start, event.visual_end(), self.hour_height());
        let width = column * lanes.fraction;
        let tiny = height < 12. || width < 24.;
        let compact = width < 78. || height < 25.;
        let clock = format!("{}–{}", hhmm(event.start), hhmm(event.end));
        let tip = self.appointment_note(row);
        #[cfg(feature = "team")]
        let executor = self.event_executor(row);
        let fill = if tiny {
            rgb(stripe)
        } else if complete {
            rgb(colors().panel)
        } else {
            // Use a subtle, opaque tint to mask the grid line beneath a card.
            rgb(colors().bg).blend(gpui_kit::rgba(
                stripe << 8 | if focus { 0x30 } else { 0x1b },
            ))
        };
        let mut card = self
            .event_button(row, date, "week-event", cx)
            .size_full()
            .rounded(px(if compact { 4. } else { 6. }))
            .bg(fill)
            .border_l_2()
            .border_color(rgb(stripe))
            .tooltip(move |w, cx| hover_note(&tip).build(w, cx))
            .hover(|s| s.border_1().border_l_2().border_color(rgb(stripe)));
        if focus {
            card = card
                .border_1()
                .border_l_2()
                .border_color(rgb(colors().blue));
        }
        if !tiny {
            let label = appointment_label(&row.item.title, date);
            let padding = if width < 50. {
                1.
            } else if width < 95. {
                3.
            } else {
                5.
            };
            let available = width - padding * 2. - 6.;
            let text_size = card_font(available, height, compact);
            let line = (text_size + 2.0_f32).min(height);
            let (lines, timed) = card_text(label, available, height, text_size, line);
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
            .font_weight(if compact {
                FontWeight::MEDIUM
            } else {
                FontWeight::SEMIBOLD
            })
            .text_color(rgb(if complete {
                colors().muted
            } else {
                colors().text
            }))
            .child(label.to_owned());
            if complete {
                title = title.line_through();
            }
            let used = line * lines as f32 + if timed { 14. } else { 0. };
            let inset = ((height - used - 2.) / 2.).clamp(0., 5.);
            card = card.px(px(padding)).pt(px(inset)).child(title);
            #[cfg(feature = "team")]
            let actor_line = executor
                .as_ref()
                .filter(|_| available >= 35. && height - used - inset >= 17.);
            #[cfg(feature = "team")]
            let clock = if actor_line.is_none()
                && timed
                && available >= 92.
                && let Some((actor, _)) = &executor
            {
                format!("{}   {actor}", hhmm(event.start))
            } else {
                clock
            };
            if timed {
                card = card.child(
                    caption(if available >= 72. {
                        clock
                    } else {
                        hhmm(event.start)
                    })
                    .truncate()
                    .flex_none()
                    .line_height(px(14.))
                    .text_size(px(11.5))
                    .text_color(rgb(colors().subtle)),
                );
            }
            #[cfg(feature = "team")]
            let used = if let Some((label, ink)) = actor_line {
                card = card.child(
                    caption(label)
                        .truncate()
                        .flex_none()
                        .line_height(px(14.))
                        .text_size(px(11.))
                        .text_color(rgb(*ink)),
                );
                used + 14.
            } else {
                used
            };
            if !complete && !row.ready && available >= 50. && height - used - inset >= 18. {
                card = card.child(
                    caption("等待前置")
                        .text_size(px(11.))
                        .line_height(px(15.))
                        .text_color(rgb(colors().muted)),
                );
            }
        }
        div()
            .absolute()
            .left(relative(event.lane as f32 * lanes.fraction))
            .w(relative(lanes.fraction))
            .top(px(top))
            .h(px(height))
            .px(px(if compact { 1. } else { 2. }))
            .overflow_hidden()
            .child(card)
    }

    fn more_events(&self, date: NaiveDate, group: More, cx: &mut Context<Self>) -> Stateful<Div> {
        let (top, height) = event_bounds(group.start, group.end, self.hour_height());
        let hint = format!(
            "{}–{}   ·   另有 {} 项\n{}\n查看该时段全部并行日程",
            hhmm(group.start),
            hhmm(group.end),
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
            .bg(rgb(colors().blue_fill))
            .text_color(rgb(colors().blue))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(colors().select)))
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
        narrow: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let date = day.date;
        let selected = self.shown.view.date;
        let count = day.items().count();
        let mut head = row()
            .gap_0()
            .min_w_0()
            .px(px(if narrow { 0. } else { 6. }))
            .h(px(30.))
            .flex_none()
            .justify_between()
            .child(date_badge(date, selected, today));
        if count > 0 {
            head = head.child(
                caption(if narrow {
                    count.to_string()
                } else {
                    format!("{count} 项")
                })
                .text_size(px(if narrow { 11. } else { 12. }))
                .pr_1(),
            );
        }
        let mut cell = column()
            .id(format!("month-cell-{date}"))
            .min_w_0()
            .overflow_hidden()
            .flex_1()
            .border_l_1()
            .border_color(rgb(colors().rule))
            .bg(rgb(selected_bg(date, selected)))
            .pb_1()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)))
            .drag_over::<DragBlock>(|s, _, _, _| {
                s.bg(rgb(colors().select))
                    .border_1()
                    .border_color(rgb(colors().blue))
            })
            .on_drop(cx.listener(move |app, item: &DragBlock, w, cx| {
                app.drop_slot(Some(item), date, None, w, cx)
            }))
            .on_click(cx.listener(move |app, _, w, cx| app.show_date(date, w, cx)))
            .child(head)
            .child(div().flex_1());
        if let Some(s) = projects
            .iter()
            .find(|s| s.project.is_some_and(|p| p.due == Some(date)))
        {
            cell = cell.child(project_deadline(s, date, narrow, cx).px(px(if narrow {
                2.
            } else {
                8.
            })));
        } else if let Some(work) = day
            .deadlines
            .first()
            .copied()
            .or_else(|| day.events.first().map(|e| e.row))
        {
            if day.deadlines.is_empty() && count > 1 {
                let stats = overview::totals(&self.shown, date, date);
                cell = cell.child(
                    caption(if narrow {
                        minutes(stats.covered)
                    } else {
                        format!("已排 {}", minutes(stats.covered))
                    })
                    .px(px(if narrow { 2. } else { 8. }))
                    .truncate()
                    .text_size(px(12.)),
                );
            } else {
                let (ink, label) = if day.deadlines.is_empty() {
                    (
                        overview::scope_tone(&self.shown, work.item.home).ink,
                        work.item.title.clone(),
                    )
                } else {
                    (colors().amber, format!("◇ {} 截止", work.item.title))
                };
                let tip = self.appointment_note(work);
                cell = cell.child(
                    self.event_button(work, date, "month-event", cx)
                        .tooltip(move |w, cx| hover_note(&tip).build(w, cx))
                        .px(px(if narrow { 2. } else { 8. }))
                        .text_size(px(12.))
                        .text_color(rgb(ink))
                        .hover(|s| s.text_color(rgb(colors().text)))
                        .child(div().truncate().child(label)),
                );
            }
        }
        cell
    }

    fn month_grid(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let (start, rows) = month_bounds(desk.view.date);
        let today = Utc::now().with_timezone(&desk.zone).date_naive();
        let projects = active_projects(desk);
        let cell_height = ((height - 38.) / rows as f32).max(90.);
        let tracks = ((cell_height - 62.) / 21.).clamp(1., 3.) as usize;
        let header = row()
            .gap_0()
            .h(px(38.))
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().border))
            .children(WEEK.map(|d| caption(format!("周{d}")).flex_1().text_center()));
        let mut weeks = column()
            .id("month-scroll")
            .flex_1()
            .track_scroll(&self.nav.month_scroll)
            .overflow_y_scroll();
        for i in 0..rows {
            let first = start + TimeDelta::days(i as i64 * 7);
            let days = days_from(desk, first);
            let mut cells = row()
                .relative()
                .gap_0()
                .items_stretch()
                .flex_1()
                .min_h(px(62. + 21. * tracks as f32))
                .border_b_1()
                .border_color(rgb(colors().border))
                .children(
                    days.iter()
                        .map(|day| self.month_cell(day, today, &projects, width < 570., cx)),
                );
            if let Some(bars) = strip(desk, &projects, first, tracks, cx) {
                cells = cells.child(bars.absolute().left_0().top(px(30.)).w_full());
            }
            weeks = weeks.child(cells);
        }
        column().size_full().child(header).child(weeks)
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
        grid.bg(rgb(colors().bg))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::{View, WorkItem};

    #[test]
    fn narrow_titles_leave_space_for_ellipsis_and_keep_hour_targets_readable() {
        let width = (480. - schedule::axis(480.)) / COLUMNS as f32;
        let available = width * Lanes::for_column(width, 2).fraction - 8.;
        let font = card_font(available, 42., true);
        assert!(font >= 10. && 2. * font < available);
        assert_eq!(card_font(105., 62., false), 13.);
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
    fn tall_or_parallel_cards_wrap_titles_and_keep_their_clock_when_it_fits() {
        let long = "整理本周多人参与的项目回顾与分工记录";
        assert_eq!(card_text(long, 56., 35., 12., 14.), (2, false));
        assert_eq!(card_text(long, 56., 62., 12., 14.), (3, true));
        assert_eq!(card_text(long, 20., 70., 12., 14.), (1, false));
        assert_eq!(card_text("读书", 65., 68., 12., 14.), (1, true));
        assert_eq!(card_text("Coffee", 65., 58., 12., 14.), (1, true));
    }

    #[test]
    fn week_scales_with_the_measured_viewport_at_all_zoom_levels() {
        for height in [420., 589., 720., 1080., 1536., 2160.] {
            for hours in [6, 7, 8, 10, 12] {
                let scale = week_unit(height, hours);
                let visible = height / scale;
                assert!(visible <= f32::from(hours));
                assert!(visible >= f32::from(hours) - 0.4);
            }
        }
        assert_eq!(week_unit(176., 12), MIN_HOUR);
        assert_eq!(week_unit(1600., 8), 200.);
    }

    #[test]
    fn parallel_columns_keep_pairs_visible_and_open_dense_groups_by_count() {
        let pair = Lanes::for_column(62., 2);
        assert_eq!((pair.visible, pair.fraction), (2, 0.5));
        let triple = Lanes::for_column(150., 3);
        assert_eq!(triple.visible, 3);
        let many = Lanes::for_column(150., 6);
        assert_eq!(many.visible, 2);
        assert!((150. * many.fraction * many.visible as f32 + Lanes::MORE - 150.).abs() < 0.01);
        let desk = calendar_fixture();
        let mut day = days_from(&desk, desk.view.date).into_iter().next().unwrap();
        for event in &mut day.events {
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
            (480, 540, 3)
        );
        assert_eq!(hidden[0].preview, ["12", "13"]);
        assert_eq!(day.items().count(), 5);
    }

    #[test]
    fn short_adjacent_events_do_not_reserve_artificial_half_hours() {
        let desk = calendar_fixture();
        let mut week = days_from(&desk, desk.view.date);
        let events = &mut week[0].events;
        for (i, e) in events.iter_mut().enumerate() {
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
    fn month_shows_complete_weeks_across_years() {
        let date = |s: &str| s.parse::<NaiveDate>().unwrap();
        assert_eq!(month_bounds(date("2026-12-18")), (date("2026-11-30"), 5));
        assert_eq!(month_bounds(date("2027-05-18")), (date("2027-04-26"), 6));
        assert_eq!(month_bounds(date("2027-02-28")), (date("2027-02-01"), 4));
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
    fn date_details_match_week_and_month_including_deadlines_and_midnight() {
        let mut desk = calendar_fixture();
        let date = desk.view.date;
        let next = date.succ_opt().unwrap();
        let view = Arc::make_mut(&mut desk.view);
        view.rows[0].item.due = Some(date);
        view.rows[1].item.due = Some(next);
        view.rows[4].item.due = Some(next); // inbox
        let ids = |desk: &Desk| {
            details::details_rows(desk, None)
                .into_iter()
                .map(|r| r.item.id)
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(&desk), [10, 11, 12, 13, 15].map(Id::from_u128));
        Arc::make_mut(&mut desk.view).date = next;
        let first = month_bounds(next).0;
        let offset = (next - first).num_days() as usize;
        let week = days_from(&desk, first + TimeDelta::weeks((offset / COLUMNS) as i64));
        let cell = &week[offset % COLUMNS];
        assert_eq!(cell.date, next);
        assert_eq!(ids(&desk), [11, 15].map(Id::from_u128));
        assert_eq!(cell.items().count(), ids(&desk).len());
        assert_eq!(
            details::details_rows(&desk, Some(Id::from_u128(1))).len(),
            5
        );
        Arc::make_mut(&mut desk.view).date = next.succ_opt().unwrap();
        assert!(ids(&desk).is_empty());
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
        assert!(schedule::pending(&desk).is_empty());
        let view = Arc::make_mut(&mut desk.view);
        view.rows[2].item.block = None;
        view.rows[3].item.block = None;
        view.rows[3].item.due = Some(date);
        let nav = navigation::Navigation::default();
        assert_eq!(nav.item_section(&view.rows[0]).1, "已过时段");
        assert_eq!(nav.item_section(&view.rows[1]).1, "已完成");
        assert_eq!(nav.item_section(&view.rows[2]).1, "待安排");
        assert_eq!(nav.item_section(&view.rows[4]).1, "收件箱");
        let ids = schedule::pending(&desk)
            .iter()
            .map(|r| r.item.id)
            .collect::<Vec<_>>();
        assert_eq!(ids, [13, 12].map(Id::from_u128));
    }

    #[test]
    fn week_clips_cross_day_events_skips_inbox_and_reclaims_overlap_lanes() {
        let desk = calendar_fixture();
        let date = desk.view.date;
        let days = days_from(&desk, date);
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
