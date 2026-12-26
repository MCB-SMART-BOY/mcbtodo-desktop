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
pub(crate) const WEEK_AXIS: f32 = 42.;
pub(crate) const WEEK_DAY_MIN: f32 = 91.;
pub(crate) const WEEK_MIN: f32 = WEEK_AXIS + 7. * WEEK_DAY_MIN;
pub(crate) const STANDARD_HOUR: f32 = 56.;
const COLUMNS: usize = 7;

// Align scrolling to whole dates and share the ruler with pointer hit testing.
pub(crate) fn week_columns(viewport: f32) -> (usize, f32) {
    let space = viewport - WEEK_AXIS;
    let visible = ((space / WEEK_DAY_MIN).floor() as usize).clamp(1, COLUMNS);
    (visible, (space / visible as f32).max(WEEK_DAY_MIN))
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
    ((available - 1.) / 2.).clamp(10., normal)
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
    for ch in label.chars() {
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

pub(crate) fn card_padding(width: f32) -> f32 {
    if width < 50. {
        1.
    } else if width < 78. {
        3.
    } else if width < 95. {
        4.
    } else {
        6.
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
    pub(crate) fn new(height: f32, projects: usize, width: f32) -> Self {
        let tracks = projects.min(((height - 62.) / 21.).clamp(1., 3.) as usize);
        let slots = ((height - 38. - 21. * tracks as f32) / 22.)
            .floor()
            .clamp(1., 3.) as usize;
        // Spend spare height on breathing room only after fitting every
        // visible row. A six-week month retains the same number of targets.
        let extra = height - (38. + 21. * tracks as f32 + 22. * slots as f32);
        let roomy = extra >= 6. + slots as f32 * 5.;
        Self {
            tracks,
            slots,
            narrow: width < 570.,
            header_height: if roomy { 36. } else { 30. },
            item_height: if roomy { 23. } else { 20. },
            gap: if roomy { 4. } else { 2. },
        }
    }

    pub(crate) fn min_height(self) -> f32 {
        self.header_height
            + 8.
            + 21. * self.tracks as f32
            + (self.item_height + self.gap) * self.slots as f32
    }
}
