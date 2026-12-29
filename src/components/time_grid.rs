//! Shared date geometry for the two storage modes. Lay out by elapsed
//! minutes, then convert to local civil time for labels and selection.
use super::*;
use chrono::{DateTime, Datelike, NaiveDate, TimeDelta, Utc};
use chrono_tz::Tz;
use mcbtodo_client::model::{
    Id,
    time::{DateSpan, date_window},
    workspace::TimeBlock,
};
/// Show both endpoints when the week straddles a month or year.
pub(crate) fn week_label(date: NaiveDate) -> String {
    let start = date
        .checked_sub_signed(TimeDelta::days(
            date.weekday().num_days_from_monday().into(),
        ))
        .unwrap_or(date);
    let end = start.checked_add_signed(TimeDelta::days(6)).unwrap_or(date);
    if start.year() != end.year() {
        format!(
            "{}–{}",
            start.format("%Y.%-m.%-d"),
            end.format("%Y.%-m.%-d")
        )
    } else if start.month() != end.month() {
        format!("{}–{}", start.format("%-m/%-d"), end.format("%-m/%-d"))
    } else {
        format!("{} 月", date.month())
    }
}

#[test]
fn week_label_identifies_both_years_and_months() {
    assert_eq!(
        week_label("2026-12-29".parse().unwrap()),
        "2026.12.28–2027.1.3"
    );
    assert_eq!(week_label("2026-11-30".parse().unwrap()), "11/30–12/6");
    assert_eq!(week_label("2026-12-15".parse().unwrap()), "12 月");
}

pub(crate) const WEEK_AXIS: f32 = 42.;
// 1051 - 201 (sidebar) - 246 (inspector) - 9 (paper) - 42 (ruler) = 7 × 79.
pub(crate) const WEEK_DAY_MIN: f32 = 79.;
pub(crate) const WEEK_MIN: f32 = WEEK_AXIS + 7. * WEEK_DAY_MIN;
pub(crate) const STANDARD_HOUR: f32 = 56.;
const COLUMNS: usize = 7;

// Align scrolling to whole dates and share the ruler with pointer hit testing.
pub(crate) fn week_columns(viewport: f32) -> (usize, f32) {
    let space = viewport - WEEK_AXIS;
    let visible = ((space / WEEK_DAY_MIN).floor() as usize).clamp(1, COLUMNS);
    (visible, (space / visible as f32).max(WEEK_DAY_MIN))
}

// A whole number of day columns can otherwise look like a complete week.
// Keep the indicator attached to the viewport, outside the scrolling grid.
pub(crate) fn with_horizontal_scrollbar(
    body: Div,
    scroll: &gpui_kit::ScrollHandle,
    grid_width: f32,
    viewport: f32,
) -> Div {
    use gpui_kit::base::{Scrollbar, ScrollbarMode};
    if grid_width > viewport + 0.5 {
        body.child(Scrollbar::horizontal(scroll).mode(ScrollbarMode::Always))
    } else {
        body
    }
}

#[test]
fn small_calendar_shows_four_whole_days_and_scrolls_to_sunday() {
    let viewport = 480. - rail_width(480., false) - trailing_gutter(480.) - 2.;
    let (visible, stride) = week_columns(viewport);
    assert_eq!(viewport, 431.);
    assert_eq!(visible, 4);
    let hidden = WEEK_AXIS + 7. * stride - viewport;
    assert_eq!(hidden, 3. * stride);
    assert_eq!(week_reveal(6, viewport, 0.), hidden);
    assert_eq!(week_reveal(0, viewport, hidden), 0.);
}

pub(crate) fn week_reveal(day: usize, viewport: f32, current: f32) -> f32 {
    let (visible, stride) = week_columns(viewport);
    let day = day.min(COLUMNS - 1);
    let first = ((current / stride).round() as usize).clamp(
        (day + 1).saturating_sub(visible),
        day.min(COLUMNS - visible),
    );
    first as f32 * stride
}
#[derive(Clone, Copy)]
pub(crate) struct DayAxis {
    origin: DateTime<Utc>,
    pub(crate) zone: Tz,
    pub(crate) minutes: u32,
}

impl DayAxis {
    pub(crate) fn new(date: NaiveDate, zone: Tz) -> Option<Self> {
        let (origin, end) = date_window(DateSpan::new(date, date).ok()?, zone)?;
        let minutes = (end - origin).num_minutes() as u32;
        (minutes > 0).then_some(Self {
            origin,
            zone,
            minutes,
        })
    }

    pub(crate) fn clip(self, block: TimeBlock) -> Option<TimeBlock> {
        let start = block.start.max(self.origin);
        let end = block
            .end
            .min(self.origin + TimeDelta::minutes(i64::from(self.minutes)));
        (start < end).then_some(TimeBlock { start, end })
    }

    pub(crate) fn minute(self, instant: DateTime<Utc>) -> u32 {
        (instant - self.origin)
            .num_minutes()
            .clamp(0, i64::from(self.minutes)) as u32
    }

    pub(crate) fn local(self, minute: u32) -> DateTime<Tz> {
        (self.origin + TimeDelta::minutes(i64::from(minute))).with_timezone(&self.zone)
    }

    pub(crate) fn period(self, start: u32, end: u32) -> String {
        if self.minutes == 1440 {
            format!("{}–{}", hhmm(start), hhmm(end))
        } else {
            format!(
                "{}–{}",
                self.local(start).format("%R %:z"),
                self.local(end).format("%R %:z")
            )
        }
    }
}

pub(crate) fn transition_minutes(block: TimeBlock, zone: Tz) -> Option<u32> {
    use chrono::Offset;
    let local = |dt: DateTime<Utc>| dt.with_timezone(&zone).offset().fix();
    (local(block.start) != local(block.end))
        .then(|| (block.end - block.start).num_minutes().max(1) as u32)
}

pub(crate) fn hhmm(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

pub(crate) struct Event<'a, T> {
    pub(crate) row: &'a T,
    /// Unclipped appointment used for moving a continuation across midnight.
    pub(crate) source: TimeBlock,
    pub(crate) interval: TimeBlock,
    pub(crate) start: u32,
    pub(crate) end: u32,
    pub(crate) lane: usize,
    pub(crate) width: usize,
    // Local hour repeats or skips; the wall endpoints alone are ambiguous.
    pub(crate) elapsed_on_transition: Option<u32>,
}

impl<'a, T> Event<'a, T> {
    pub(crate) fn clipped(row: &'a T, block: TimeBlock, axis: DayAxis) -> Option<Self> {
        let interval = axis.clip(block)?;
        Some(Self {
            row,
            source: block,
            interval,
            start: axis.minute(interval.start),
            end: axis.minute(interval.end),
            lane: 0,
            width: 1,
            elapsed_on_transition: transition_minutes(interval, axis.zone),
        })
    }

    // A short event doesn't reserve a whole half-hour. Use the very same
    // bounds for layout and painting, even on a repeated civil clock hour.
    pub(crate) fn visual_end(&self) -> u32 {
        self.end.max(self.start + 1)
    }
}

pub(crate) fn assign_lanes<T>(events: &mut [Event<'_, T>], key: impl Fn(&T) -> Id) {
    events.sort_by_key(|e| (e.interval.start, e.interval.end, key(e.row)));
    // Reclaim full width as soon as the entire overlapping group has ended.
    let mut group = 0;
    let mut through = DateTime::<Utc>::MIN_UTC;
    let mut ends = Vec::new();
    for i in 0..events.len() {
        if events[i].interval.start >= through {
            for e in &mut events[group..i] {
                e.width = ends.len();
            }
            group = i;
            ends.clear();
        }
        let e = &mut events[i];
        let end = e.interval.end;
        through = through.max(end);
        e.lane = ends
            .iter()
            .position(|&t| t <= e.interval.start)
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

// Leave shaping and grapheme-safe truncation to GPUI.
pub(crate) fn card_font(available: f32, height: f32, compact: bool) -> f32 {
    let normal = if height < 18. || (compact && available < 45.) {
        11.
    } else {
        12.
    };
    // A half-column at the minimum week width fits three 10.5px
    // glyphs. Don't force a fourth line for a seven-character title.
    let cells = if available >= 31. { 3. } else { 2. };
    ((available - 1.) / cells).clamp(10., normal)
}

// Avoid wasting a tall parallel lane on a single clipped line. Preserve
// clock space when two title lines and the time comfortably fit together.
pub(crate) fn card_text(
    label: &str,
    width: f32,
    height: f32,
    size: f32,
    line: f32,
) -> (usize, bool) {
    let mut timed = width >= 34. && height >= line + 17.;
    if width < 2. * size {
        return (1, timed);
    }
    // Each CJK glyph needs a whole cell on its line. Dividing the total
    // glyph width by the lane width loses the unused end of every line.
    let mut needed = 1;
    let mut used = 0.;
    // Markdown delimiters and link destinations do not occupy card space.
    for ch in crate::reading::plain(label).chars() {
        let glyph = if ch.is_ascii() { 0.57 * size } else { size };
        if used + glyph > width {
            needed += 1;
            if needed == 3 {
                break;
            }
            used = 0.;
        }
        used += glyph;
    }
    if needed > 1 && width < 80. && height < line * 2. + 18. && height >= line * 2. + 3. {
        timed = false;
    }
    let budget = height - if timed { 18. } else { 3. };
    let lines = ((budget / line).floor() as usize).clamp(1, needed);
    (lines, timed)
}

pub(crate) fn styled_card_title(
    source: String,
    width: f32,
    size: f32,
    lines: usize,
) -> gpui_kit::StyledText {
    let original_len = source.len();
    let label = card_title(source, width, size, lines);
    if label.len() != original_len {
        // Only literal Han titles receive deliberate line breaks. Do not
        // collapse those breaks when flattening Markdown to a single line.
        gpui_kit::StyledText::new(label)
    } else {
        crate::reading::inline(&label)
    }
}

/// Balance short Han titles only if every glyph fits. Let the text shaper
/// handle mixed scripts, punctuation, and titles that need an ellipsis.
fn card_title(label: String, width: f32, size: f32, lines: usize) -> String {
    let capacity = (width / size) as usize;
    if lines < 2
        || capacity < 3
        || !label
            .chars()
            .all(|c| matches!(c, '㐀'..='䶿' | '一'..='鿿'))
    {
        return label;
    }
    let count = label.chars().count();
    if count.div_ceil(capacity) != lines || count % capacity != 1 {
        return label;
    }
    let mut source = label.chars();
    let mut result = String::with_capacity(label.len() + lines - 1);
    for i in 0..lines {
        if i > 0 {
            result.push('\n');
        }
        let longer = i >= (lines - count % lines) / 2 && i < (lines + count % lines) / 2;
        result.extend(source.by_ref().take(count / lines + usize::from(longer)));
    }
    result
}

#[test]
fn inline_markup_never_takes_the_clocks_line_on_a_short_card() {
    let measure = |title| card_text(title, 50., 32., 12., 14.);
    assert_eq!(measure("读书"), (1, true));
    for source in [
        "**读书**",
        "[读书](https://example.org/a/long/path)",
        "读`书`",
    ] {
        assert_eq!(measure(source), measure("读书"));
    }
    assert_eq!(measure("**整理本周笔记**"), (2, false));
}

#[test]
fn short_titles_do_not_leave_one_han_character_on_its_own() {
    assert_eq!(card_title("宣传例会".into(), 38., 11., 2), "宣传\n例会");
    assert_eq!(
        card_title("制作主视觉海报".into(), 44., 12., 3),
        "制作\n主视觉\n海报"
    );
    for label in ["设计 UI", "主视觉·海报", "制作主视觉海报", "开会"] {
        assert_eq!(card_title(label.into(), 44., 12., 2), label);
    }
}

pub(crate) fn card_gutter(lane: f32) -> f32 {
    if lane < 42. { 1. } else { 3. }
}

/// The width passed here is the painted card, already excluding the
/// outer lane gutter. Budget both 1.5px focus borders to avoid reflow.
pub(crate) fn card_spacing(width: f32) -> (f32, f32) {
    let padding = if width < 50. {
        1.
    } else if width < 78. {
        3.
    } else if width < 95. {
        4.
    } else {
        6.
    };
    (padding, (width - padding * 2. - 3.).max(0.))
}

#[test]
fn two_parallel_titles_fit_their_actual_week_card_on_small_windows() {
    for viewport in [421., 431., WEEK_MIN, 839.] {
        let lane = week_columns(viewport).1 / 2.;
        let (_, available) = card_spacing(lane - 2. * card_gutter(lane));
        for (label, height, expected) in [
            ("宣传例会", 52., "宣传\n例会"),
            ("制作主视觉海报", 108., "制作\n主视觉\n海报"),
        ] {
            let font = card_font(available, height, true);
            let (lines, _) = card_text(label, available, height, font, font + 5.);
            let title = card_title(label.into(), available, font, lines);
            assert_eq!(title, expected, "viewport {viewport}");
            assert!(
                title
                    .lines()
                    .all(|line| (line.chars().count() as f32) * font <= available)
            );
        }
    }
}

pub(crate) fn event_bounds(start: u32, end: u32, unit: f32) -> (f32, f32) {
    let top = start as f32 * unit / 60.;
    let span = (end - start) as f32 * unit / 60.;
    let inset = if span < 18. {
        (span * 0.05).min(0.5)
    } else {
        2.
    };
    (top + inset, span - 2. * inset)
}

pub(crate) fn date_badge(day: NaiveDate, today: NaiveDate, selected: bool) -> Div {
    // A solid disc denotes today and a tint marks the selected date.
    let badge = div()
        .flex()
        .items_center()
        .justify_center()
        .size(px(26.))
        .flex_none()
        .rounded_full()
        .text_size(px(16.))
        .line_height(px(22.))
        .font_weight(FontWeight::MEDIUM)
        .child(day.day().to_string());
    if day == today {
        badge
            .bg(rgb(colors().ink))
            .text_color(rgb(colors().inverse))
    } else if selected {
        badge
            .bg(rgb(colors().select))
            .text_color(rgb(colors().accent))
    } else {
        badge
    }
}

#[derive(Clone, Copy)]
pub(crate) struct MonthLayout {
    pub(crate) tracks: usize,
    pub(crate) slots: usize,
    pub(crate) narrow: bool,
    pub(crate) header_height: f32,
    pub(crate) item_height: f32,
    pub(crate) gap: f32,
}

impl MonthLayout {
    /// The busiest date determines this week's height in both calendars.
    /// A fifth appointment folds into the date inspector, not into the next week.
    pub(crate) fn for_week(projects: usize, max_items: usize, width: f32) -> Self {
        Self {
            tracks: projects.min(3),
            slots: max_items.min(4),
            // Each date gets one seventh of the paper. Reserve the title's
            // reading width before adding a separate state glyph and gutters.
            narrow: width / 7. < 120.,
            header_height: 36.,
            item_height: 23.,
            gap: 4.,
        }
    }

    pub(crate) fn min_height(self) -> f32 {
        (self.header_height
            + 8.
            + 21. * self.tracks as f32
            + (self.item_height + self.gap) * self.slots as f32)
            .max(100.)
    }
}
