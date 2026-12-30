use super::{
    line::{Line, Typography},
    projection::{self, Fence},
    *,
};
use gpui_kit::{component::input::Rope, fill, size};

/// Scroll by source row plus a pixel inset. Unseen rows need neither
/// approximate wrap counts nor a separate text field.
#[derive(Default)]
pub(super) struct View {
    pub bounds: Bounds<Pixels>,
    pub drag: Option<usize>,
    scroll: Pixels,
    scrolling: bool,
    native_top: Option<usize>,
    first: usize,
    snapshot: Rope,
    rows: BTreeMap<usize, Line>,
    fences: Vec<Fence>,
    notes: BTreeSet<String>,
    active: Vec<Range<usize>>,
    caret: Option<usize>,
    goal: Option<(usize, Pixels)>,
    color: u32,
    compact: bool,
}

impl View {
    pub fn current(&self, field: &TextareaState) -> bool {
        !self.fences.is_empty() && self.snapshot == *field.text()
    }

    pub fn at_edge(&self, field: &TextareaState, edge: usize) -> Option<bool> {
        if !self.current(field) {
            return None;
        }
        let caret = self.caret_bounds(field.cursor())?;
        // Off-screen rows outside the shaping cache cannot share the
        // caret's visual row. Never let an invisible soft wrap recall history.
        Some(
            self.caret_bounds(edge)
                .is_some_and(|b| b.top() == caret.top()),
        )
    }

    pub fn pan(&mut self, delta: Pixels) {
        self.scroll += delta;
        self.scrolling = true;
    }

    // The native field remains mounted and maintains its own soft-wrap
    // map. Align to a source row, never a percentage of the two heights.
    pub fn sync_source(&mut self, s: &TextareaState) -> Option<f64> {
        if !std::mem::take(&mut self.scrolling) {
            return None;
        }
        let native = s.visible_row_range()?.start;
        let delta = if let Some(row) = s.row_bounds(self.first) {
            s.input_bounds().top() - row.top()
        } else {
            s.line_height()? * (native as f32 - self.first as f32)
        };
        self.native_top = None;
        Some(s.scroll_y_f64() + f64::from(f32::from(delta + self.scroll)))
    }

    pub fn literal(&self, row: usize) -> bool {
        self.fences.get(row).is_some_and(|f| *f != Fence::None)
    }

    fn measure(&mut self, index: usize, w: &mut Window, cx: &mut App) -> Pixels {
        let start = self.snapshot.line_start_offset(index);
        let mut fence = self.fences[index];
        let mut source = self.snapshot.slice_line(index);
        if let Fence::Equation { first, last } = fence {
            let left = self.snapshot.line_start_offset(first);
            let right = self.snapshot.line_end_offset(last);
            if self
                .active
                .iter()
                .any(|r| r.start <= right && r.end >= left)
            {
                fence = Fence::Code;
            } else if index == first {
                source = self.snapshot.slice_lines(first..last + 1);
            } else {
                fence = Fence::Hidden;
            }
        }
        let active: Vec<_> = self
            .active
            .iter()
            .filter_map(|range| {
                let end = start + source.len();
                (range.start <= end
                    && (range.end > start || (range.is_empty() && range.end == start)))
                    .then(|| range.start.saturating_sub(start)..range.end.min(end) - start)
            })
            .collect();

        if let Some(row) = self.rows.get_mut(&index)
            && row.fence == fence
            && source == row.source.as_str()
            && (row.active == active || projection::plain(&row.source, fence))
        {
            // A plain paragraph still paints the current caret row.
            row.active = active;
        } else {
            self.rows.insert(
                index,
                Line::shape(
                    source.to_string(),
                    active,
                    fence,
                    self.bounds.size.width,
                    Typography {
                        notes: &self.notes,
                        compact: self.compact,
                    },
                    w,
                    cx,
                ),
            );
        }
        let row = self.rows.get_mut(&index).unwrap();
        row.start = start;
        row.height()
    }

    pub fn prepare(
        &mut self,
        bounds: Bounds<Pixels>,
        s: &TextareaState,
        compact: bool,
        w: &mut Window,
        cx: &mut App,
    ) {
        let changed = !self.current(s);
        if changed || self.color != colors().text {
            self.snapshot = s.text().clone();
            let raw = self.snapshot.to_string();
            self.fences = projection::fences(&raw);
            let notes = raw
                .lines()
                .zip(&self.fences)
                .filter_map(|(line, f)| {
                    let (id, _) = line.trim_start().strip_prefix("[^")?.split_once("]:")?;
                    (*f == Fence::None).then(|| id.to_lowercase())
                })
                .collect();
            if self.notes != notes {
                self.notes = notes;
                self.rows.retain(|_, r| !r.source.contains("[^"));
            }
            self.goal = None;
        }
        let focus = s.focus_handle(cx).is_focused(w);
        let moved = self.caret != Some(s.cursor());
        let resized = bounds.size != self.bounds.size;
        if bounds.size.width != self.bounds.size.width
            || self.color != colors().text
            || self.compact != compact
        {
            self.rows.clear();
            self.color = colors().text;
            self.compact = compact;
        }
        self.bounds = bounds;
        let cursor = self.snapshot.offset_to_point(s.cursor()).row;
        // Hold the layout still between mouse down and release. A line revealing
        // its delimiters under the drag would move the next hit target.
        if self.drag.is_none() || changed {
            self.active.clear();
            if focus {
                self.active
                    .extend(s.selections().into_iter().map(|(range, _)| range));
            }
        }
        let reveal = (moved || changed || resized) && self.drag.is_none();
        if self.drag.is_none() {
            self.caret = Some(s.cursor());
        }
        let count = self.fences.len();
        let native = s.visible_row_range().map(|range| range.start);
        if !reveal
            && !self.scrolling
            && self.drag.is_none()
            && let (Some(old), Some(new)) = (self.native_top, native)
            && old != new
        {
            self.first = new;
            self.scroll = s
                .row_bounds(new)
                .map_or(px(0.), |r| r.top() - s.input_bounds().top());
        }
        self.native_top = native;
        let mut first = self.first.min(count - 1);
        let mut y = bounds.top() + self.scroll;
        if reveal
            && (cursor < first || cursor > first + (bounds.size.height / px(12.)) as usize + 2)
        {
            first = cursor;
            y = if cursor < self.first {
                bounds.top()
            } else {
                bounds.bottom()
            };
        }
        // Follow the actual wrapped caret, including a single paragraph that
        // is taller than the viewport. A jump to the end only shapes its tail.
        if reveal && cursor >= first {
            let mut top = y;
            for i in first..cursor {
                top += self.measure(i, w, cx);
            }
            self.measure(cursor, w, cx);
            let row = &self.rows[&cursor];
            let caret = row.caret(s.cursor());
            let cy = top + (caret.top() - row.origin.y);
            if cy < bounds.top() {
                y += bounds.top() - cy;
            } else if cy + caret.size.height > bounds.bottom() {
                y += bounds.bottom() - cy - caret.size.height;
            }
        }
        while first + 1 < count && y + self.measure(first, w, cx) <= bounds.top() {
            y += self.rows[&first].height();
            first += 1;
        }
        let mut last = first;
        let mut bottom = y + self.measure(first, w, cx);
        while bottom < bounds.bottom() && last + 1 < count {
            last += 1;
            bottom += self.measure(last, w, cx);
        }
        if bottom < bounds.bottom() {
            y += bounds.bottom() - bottom;
        }
        while first > 0 && y > bounds.top() {
            first -= 1;
            y -= self.measure(first, w, cx);
        }
        y = y.min(bounds.top());
        self.first = first;
        self.scroll = y - bounds.top();
        // One neighbour on either side for vertical movement and dragging.
        if first > 0 {
            first -= 1;
            y -= self.measure(first, w, cx);
        }
        if last + 1 < count {
            last += 1;
            self.measure(last, w, cx);
        }
        self.rows.retain(|&i, _| (first..=last).contains(&i));
        for row in self.rows.values_mut() {
            row.place(point(bounds.left(), y));
            y += row.height();
        }
    }

    pub fn prepaint(&self, w: &mut Window, cx: &mut App) -> Vec<gpui_kit::AnyElement> {
        let mut nodes = Vec::new();
        for row in self
            .rows
            .values()
            .filter(|r| r.bottom() > self.bounds.top() && r.origin.y < self.bounds.bottom())
        {
            row.prepaint(&mut nodes, w, cx);
        }
        nodes
    }

    pub fn line_at(&self, p: Point<Pixels>) -> Option<&Line> {
        self.rows
            .values()
            .find(|r| r.height() > px(0.) && p.y < r.bottom())
            .or_else(|| self.rows.values().next_back())
    }

    pub fn hit(&self, p: Point<Pixels>) -> Option<usize> {
        self.line_at(p).map(|row| row.hit(p))
    }

    pub fn vertical(&mut self, from: usize, down: bool, page: bool) -> Option<usize> {
        let cursor = self.caret_bounds(from)?;
        let x = self
            .goal
            .filter(|(at, _)| *at == from)
            .map_or(cursor.left(), |(_, x)| x);
        let y = if page {
            let step = self.bounds.size.height.max(cursor.size.height);
            self.pan(if down { -step } else { step });
            if down {
                self.bounds.bottom()
            } else {
                self.bounds.top() - px(1.)
            }
        } else if down {
            self.rows
                .get(&self.snapshot.offset_to_point(from).row)?
                .below_caret(cursor)
                + px(1.)
        } else {
            cursor.top() - px(1.)
        };
        let next = if y < self.bounds.top() && self.first == 0 && self.scroll >= px(0.) {
            0
        } else if self
            .rows
            .values()
            .next_back()
            .is_some_and(|r| y >= r.bottom() && r.end() == self.snapshot.len())
        {
            self.snapshot.len()
        } else {
            self.hit(point(x, y))?
        };
        self.goal = Some((next, x));
        Some(next)
    }

    pub fn caret_bounds(&self, at: usize) -> Option<Bounds<Pixels>> {
        let row = self.snapshot.offset_to_point(at).row;
        self.rows.get(&row).map(|line| line.caret(at))
    }

    pub fn fragments(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        self.rows
            .values()
            .flat_map(|r| r.fragments(range.clone()))
            .collect()
    }

    pub fn paint(
        &self,
        field: &Entity<TextareaState>,
        marked: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let b = self.bounds;
        let s = field.read(cx);
        let focused = s.focus_handle(cx).is_focused(w);
        let selections = s.selections();
        for r in self
            .rows
            .values()
            .filter(|r| r.bottom() > b.top() && r.origin.y < b.bottom())
        {
            r.paint(b.size.width, &selections, marked.as_ref(), w, cx);
        }
        if focused {
            for (range, reversed) in selections {
                let cursor = if reversed { range.start } else { range.end };
                let Some(mut caret) = self.caret_bounds(cursor) else {
                    continue;
                };
                caret.origin.y += px(3.);
                caret.size.height -= px(6.);
                w.paint_quad(fill(caret, rgb(colors().accent)));
            }
        }
        let count = self.fences.len() as f32;
        let visible = self
            .rows
            .values()
            .filter(|r| r.bottom() > b.top() && r.origin.y < b.bottom())
            .count() as f32;
        if count > visible {
            let h = (b.size.height * (visible / count))
                .max(px(18.))
                .min(b.size.height);
            let dy = (b.size.height - h) * (self.first as f32 / (count - visible)).min(1.);
            w.paint_quad(
                fill(
                    Bounds::new(point(b.right() - px(4.), b.top() + dy), size(px(3.), h)),
                    gpui_kit::rgba((colors().edge << 8) | 0x7f),
                )
                .corner_radii(px(2.)),
            );
        }
    }
}
