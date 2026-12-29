//! Shape once and share that exact layout between painting, pointer hits,
//! vertical movement and the platform's UTF-16 geometry queries.
use super::{
    objects::{Content, Object},
    projection::{Fence, Projection},
    *,
};
use gpui_kit::{Corners, TextAlign, TextRun, WrappedLine, fill, font, rgba, size};

pub(super) struct Line {
    pub origin: Point<Pixels>,
    pub start: usize,
    pub source: String,
    pub active: Vec<Range<usize>>,
    pub fence: Fence,
    view: Projection,
    line: WrappedLine,
    line_height: Pixels,
    inset: Pixels,
    objects: Vec<Object>,
    cells: Vec<Cell>,
    total: Pixels,
}

struct Cell {
    at: usize,
    x: Pixels,
    width: Pixels,
    line: Line,
}

#[derive(Clone, Copy)]
pub(super) struct Typography<'a> {
    pub notes: &'a BTreeSet<String>,
    pub compact: bool,
}

fn rect(x: Pixels, y: Pixels, w: Pixels, h: Pixels) -> Bounds<Pixels> {
    Bounds::new(point(x, y), size(w, h))
}

impl Line {
    pub fn shape(
        source: String,
        active: Vec<Range<usize>>,
        fence: Fence,
        width: Pixels,
        typography: Typography<'_>,
        w: &mut Window,
        cx: &mut App,
    ) -> Self {
        let c = colors();
        let folded = active.is_empty();
        let mut view = if folded
            && matches!(
                fence,
                Fence::Grid(_) | Fence::Rule | Fence::Equation { .. } | Fence::Hidden
            ) {
            Projection::default()
        } else {
            Projection::with_notes(&source, &active, fence, typography.notes)
        };
        let mut objects = Vec::new();
        use prose::render::{BODY, CELL, CODE, LEADING, heading};
        let header = matches!(fence, Fence::Cell { header: true });
        let cell = matches!(fence, Fence::Cell { .. });
        let (font_size, mut height): (f32, f32) = match fence {
            // Drafts retain the small text size and leading of the original
            // composer. A heading must still fit in a single short row.
            _ if typography.compact && view.heading > 0 => {
                let font = heading(view.heading).min(18.);
                (font, font + 7.)
            }
            _ if typography.compact => (13., 21.45),
            Fence::Cell { .. } => (CELL, 23.),
            Fence::Opening(_) => (12., 24.),
            Fence::Closing if folded => (CODE, 10.),
            _ if view.code => (CODE, 22.),
            _ if view.heading > 0 => {
                let font = heading(view.heading);
                (font, font + 10.)
            }
            Fence::BeforeHeading => (BODY, 20.),
            Fence::Callout { first, last, .. } => (
                BODY,
                LEADING + 6. * (u8::from(first) + u8::from(last)) as f32,
            ),
            // A blank source row remains a genuine hit target and an
            // independent stop for keyboard navigation, even when folded.
            _ if source.is_empty() => (BODY, if folded { 12. } else { 17. }),
            _ => (BODY, LEADING),
        };
        let mut text = String::with_capacity(source.len());
        let mut runs = Vec::new();
        for r in &mut view.runs {
            r.start = text.len();
            let value = if let Some(label) = r.label.as_deref() {
                label
            } else if r.style.ellipsis {
                "…"
            } else {
                &source[r.bytes.clone()]
            };
            if r.style.math {
                let obj = Content::Math(value.into(), false).measure(width, r.bytes.start, w, cx);
                // Reserve typographic space for a single atomic expression.
                // It only exists in the shaped layout, never in the rope.
                let unit = TextRun {
                    font: w.text_style().font(),
                    len: '\u{a0}'.len_utf8(),
                    ..Default::default()
                };
                let advance = w
                    .text_system()
                    .shape_line(
                        "\u{a0}".into(),
                        px(font_size),
                        std::slice::from_ref(&unit),
                        None,
                    )
                    .width
                    .max(px(1.));
                let count = ((obj.bounds.size.width + px(6.)) / advance).ceil() as usize;
                if count < 256 && advance * count < width - px(32.) {
                    text.extend(std::iter::repeat_n('\u{a0}', count));
                    height = height.max(f32::from(obj.bounds.size.height) + 4.);
                    runs.push(TextRun {
                        len: text.len() - r.start,
                        ..unit
                    });
                    objects.push(obj);
                    continue;
                }
                r.style.math = false;
            }
            let s = r.style;
            text.push_str(value);
            let mut face = if s.code {
                font("monospace")
            } else {
                w.text_style().font()
            };
            if s.bold || header {
                face.weight = FontWeight::SEMIBOLD;
            } else if s.link {
                face.weight = FontWeight::MEDIUM;
            }
            if s.italic {
                face = face.italic()
            }
            let ink = if let Fence::Callout { fg, .. } = fence
                && r.label.is_some()
            {
                fg
            } else if s.marker || s.strike || header || matches!(fence, Fence::Opening(_)) {
                c.muted
            } else if s.link {
                c.accent
            } else if view.quote {
                c.subtle
            } else {
                c.text
            };
            runs.push(TextRun {
                len: value.len(),
                font: face,
                color: rgb(ink).into(),
                background_color: if s.highlight {
                    Some(rgb(c.amber_fill).into())
                } else {
                    (s.code && !view.code).then(|| rgb(c.soft).into())
                },
                underline: (s.link && r.label.is_none()).then(|| gpui_kit::UnderlineStyle {
                    thickness: px(1.),
                    color: Some(rgba((c.accent << 8) | 0x55).into()),
                    ..Default::default()
                }),
                strikethrough: s.strike.then(|| gpui_kit::StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
            });
        }
        let inset = px(9.) * view.indent
            + px(if cell {
                12.
            } else if view.check.is_some() {
                25.
            } else if view.bullet || view.quote {
                16.
            } else if view.code {
                14.
            } else {
                2.
            });
        view.len = text.len();
        let wrap = (width - inset - px(if cell { 12. } else { 10. })).max(px(16.));
        let line = w
            .text_system()
            .shape_text(text.into(), px(font_size), &runs, Some(wrap), None)
            .ok()
            .and_then(|mut lines| lines.pop())
            .unwrap_or_default();
        let mut result = Self {
            origin: Default::default(),
            start: 0,
            source,
            active,
            fence,
            view,
            line,
            line_height: px(height),
            inset,
            objects: Vec::new(),
            cells: Vec::new(),
            total: px(0.),
        };
        result.total = result.line.size(result.line_height).height;
        for mut obj in objects {
            let slot = result.caret(obj.at);
            obj.bounds.origin = point(
                slot.left() + px(3.),
                slot.center().y - obj.bounds.size.height * 0.5,
            );
            result.objects.push(obj);
        }
        for (uri, at) in std::mem::take(&mut result.view.images) {
            let Some(png) = Content::png(uri) else {
                continue;
            };
            let mut image = png.measure(wrap, at, w, cx);
            image.bounds.origin = point(px(2.), result.total + px(4.));
            result.total += image.bounds.size.height + px(8.);
            result.objects.push(image);
        }
        if folded {
            match fence {
                Fence::Hidden => result.total = px(0.),
                Fence::Rule => result.total = px(1.),
                Fence::Grid(columns) => result.grid(columns, width, typography, w, cx),
                Fence::Equation { .. } => {
                    let tex = result.source.trim().trim_matches('$').trim();
                    let at = result.source.find(tex).unwrap_or(0);
                    let mut obj = Content::Math(tex.into(), true).measure(width, at, w, cx);
                    obj.bounds.origin =
                        point(((width - obj.bounds.size.width) * 0.5).max(px(0.)), px(8.));
                    result.total = obj.bounds.size.height + px(16.);
                    result.objects.push(obj);
                }
                _ => {}
            }
        }
        result
    }

    fn grid(
        &mut self,
        cols: blocks::Columns,
        width: Pixels,
        typography: Typography<'_>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let ranges = blocks::cells(&self.source);
        let count = cols.count.max(ranges.len());
        if count > 32 || width < px(34.) * count {
            // Don't overlap or drop data in very wide, unfinished tables.
            *self = Self::shape(
                std::mem::take(&mut self.source),
                Vec::new(),
                Fence::None,
                width,
                typography,
                w,
                cx,
            );
            return;
        }
        let column = (width - px(6.)) / count as f32;
        for (i, range) in ranges.into_iter().enumerate() {
            let mut cell = Self::shape(
                self.source[range.clone()].to_owned(),
                Vec::new(),
                Fence::Cell {
                    header: cols.header,
                },
                column,
                typography,
                w,
                cx,
            );
            let extra = (column - cell.line.width() - px(24.)).max(px(0.));
            let mask = 1u32.checked_shl(i as u32).unwrap_or(0);
            cell.inset += if cols.right & mask != 0 {
                extra
            } else if cols.center & mask != 0 {
                extra * 0.5
            } else {
                px(0.)
            };
            self.total = self.total.max(cell.total + px(12.));
            self.cells.push(Cell {
                at: range.start,
                x: column * i,
                width: column,
                line: cell,
            });
        }
    }

    pub fn place(&mut self, origin: Point<Pixels>) {
        self.origin = origin;
        for cell in &mut self.cells {
            cell.line.start = self.start + cell.at;
            cell.line.place(origin + point(cell.x, px(6.)));
        }
    }

    pub fn prepaint(&self, nodes: &mut Vec<gpui_kit::AnyElement>, w: &mut Window, cx: &mut App) {
        nodes.extend(self.objects.iter().map(|o| o.prepaint(self.origin, w, cx)));
        for cell in &self.cells {
            cell.line.prepaint(nodes, w, cx);
        }
    }

    pub fn height(&self) -> Pixels {
        self.total
    }
    pub fn below_caret(&self, caret: Bounds<Pixels>) -> Pixels {
        let text_end = self.origin.y + self.line.size(self.line_height).height;
        if caret.bottom() >= text_end {
            self.bottom()
        } else {
            caret.bottom()
        }
    }

    pub fn bottom(&self) -> Pixels {
        self.origin.y + self.height()
    }
    pub fn end(&self) -> usize {
        self.start + self.source.len()
    }
    fn left(&self) -> Pixels {
        self.origin.x + self.inset
    }

    fn wrap(&self, i: usize) -> (usize, Pixels) {
        if i == 0 {
            return (0, px(0.));
        }
        if let Some(b) = self.line.wrap_boundaries().get(i - 1) {
            let glyph = &self.line.runs()[b.run_ix].glyphs[b.glyph_ix];
            (glyph.index, glyph.position.x)
        } else {
            (self.line.len(), self.line.unwrapped_layout.width)
        }
    }

    fn visual(&self, index: usize) -> usize {
        self.line
            .wrap_boundaries()
            .partition_point(|b| self.line.runs()[b.run_ix].glyphs[b.glyph_ix].index <= index)
    }

    pub fn caret(&self, at: usize) -> Bounds<Pixels> {
        if let Some(cell) = self.cells.iter().rev().find(|cell| cell.line.start <= at) {
            return cell.line.caret(at);
        }
        let index = self.view.display(at.saturating_sub(self.start));
        let i = self.visual(index);
        let x = self.line.unwrapped_layout.x_for_index(index) - self.wrap(i).1;
        rect(
            self.left() + x,
            self.origin.y + self.line_height * i,
            px(1.5),
            self.line_height,
        )
    }

    pub fn hit(&self, p: Point<Pixels>) -> usize {
        if let Some(cell) = self
            .cells
            .iter()
            .find(|cell| p.x < self.origin.x + cell.x + cell.width)
        {
            return cell.line.hit(p);
        }
        if let Some(obj) = self
            .objects
            .iter()
            .find(|o| o.bounds.contains(&(p - self.origin)))
        {
            return self.start + obj.at;
        }
        let i = (((p.y - self.origin.y) / self.line_height) as usize)
            .min(self.line.wrap_boundaries().len());
        let (start, x) = self.wrap(i);
        let (end, right) = self.wrap(i + 1);
        let at = p.x - self.left() + x;
        let layout = &self.line.unwrapped_layout;
        // A hit on the final glyph edits its contents. Blank space beyond
        // it appends after any hidden closing marker, e.g. after **word**.
        if at >= right && i == self.line.wrap_boundaries().len() {
            return self.end();
        }
        let (index, left) = if at <= x {
            (start, false)
        } else if at >= right {
            (end, true)
        } else {
            let mut index = layout
                .closest_index_for_x(at)
                .clamp(start.min(end), start.max(end));
            // The nearest-glyph API returns len throughout the last glyph.
            // Use its actual advance to distinguish its leading half as well.
            if index == layout.len
                && let Some(last) = layout.index_for_x(at)
                && at - layout.x_for_index(last) < right - at
            {
                index = last;
            }
            (index, at < layout.x_for_index(index))
        };
        self.start + self.view.source(index, left)
    }

    pub fn check(&self, p: Point<Pixels>) -> Option<usize> {
        self.view
            .check
            .filter(|_| {
                p.x >= self.left() - px(24.)
                    && p.x < self.left()
                    && p.y < self.origin.y + self.line_height
            })
            .map(|at| self.start + at)
    }

    pub fn fragments(&self, range: Range<usize>) -> Vec<Bounds<Pixels>> {
        if range.is_empty() || range.start > self.end() || range.end <= self.start {
            return Vec::new();
        }
        let first = self.view.display(range.start.saturating_sub(self.start));
        let last = self.view.display(range.end - self.start);
        let layout = &self.line.unwrapped_layout;
        let x1 = layout.x_for_index(first);
        let x2 = layout.x_for_index(last);
        let mut out = Vec::new();
        for i in self.visual(first)..=self.visual(last) {
            let x = self.wrap(i).1;
            let left = x1.max(x);
            let mut right = x2.min(self.wrap(i + 1).1);
            if range.end > self.end() && i == self.line.wrap_boundaries().len() {
                right += px(5.);
            }
            if right > left {
                out.push(rect(
                    self.left() + left - x,
                    self.origin.y + self.line_height * i,
                    right - left,
                    self.line_height,
                ));
            }
        }
        out
    }

    pub fn paint(
        &self,
        width: Pixels,
        selections: &[(Range<usize>, bool)],
        marked: Option<&Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        let c = colors();
        let panel = rect(
            self.origin.x,
            self.origin.y,
            (width - px(6.)).max(px(0.)),
            self.total,
        );
        let rule = |y| rect(panel.left(), y, panel.size.width, px(1.));
        let ends = |first: bool, last: bool| {
            let top = if first { px(6.) } else { px(0.) };
            let bottom = if last { px(6.) } else { px(0.) };
            Corners {
                top_left: top,
                top_right: top,
                bottom_left: bottom,
                bottom_right: bottom,
            }
        };
        if self.active.is_empty() {
            match self.fence {
                Fence::Rule => {
                    w.paint_quad(fill(panel, rgb(c.rule)));
                    return;
                }
                Fence::Grid(cols) => {
                    if cols.header {
                        w.paint_quad(fill(panel, rgb(c.soft)).corner_radii(ends(true, false)));
                    }
                    for cell in &self.cells {
                        cell.line.paint(cell.width, selections, marked, w, cx);
                    }
                    if !cols.header {
                        w.paint_quad(fill(
                            rule(panel.bottom() - px(1.)),
                            rgba((c.rule << 8) | 0xbc),
                        ));
                    }
                    return;
                }
                _ => {}
            }
        }
        let point = point(self.left(), self.origin.y);
        if self.view.rule {
            w.paint_quad(fill(rule(panel.center().y), rgb(c.rule)));
        } else if self.view.code {
            w.paint_quad(fill(panel, rgb(c.field)).corner_radii(ends(
                matches!(self.fence, Fence::Opening(_)),
                matches!(self.fence, Fence::Closing),
            )));
        } else if let Fence::Callout {
            bg,
            fg,
            first,
            last,
        } = self.fence
        {
            w.paint_quad(fill(panel, rgb(bg)).corner_radii(ends(first, last)));
            w.paint_quad(fill(
                rect(panel.left(), panel.top(), px(2.), panel.size.height),
                rgba((fg << 8) | 0x7f),
            ));
        } else if self.view.quote {
            w.paint_quad(fill(
                rect(
                    panel.left() + px(2.),
                    panel.top(),
                    px(2.),
                    panel.size.height,
                ),
                rgb(c.edge),
            ));
        } else if self.active.iter().any(Range::is_empty) && !self.source.is_empty() {
            let caret = self.caret(self.start + self.active[0].start);
            w.paint_quad(
                fill(
                    rect(
                        panel.left(),
                        caret.top(),
                        panel.size.width,
                        caret.size.height,
                    ),
                    rgba((c.muted << 8) | 0x0d),
                )
                .corner_radii(px(4.)),
            );
        }
        if self.view.bullet {
            w.paint_quad(
                fill(
                    rect(
                        self.left() - px(11.),
                        self.origin.y + self.line_height * 0.5 - px(2.),
                        px(5.),
                        px(5.),
                    ),
                    rgb(c.muted),
                )
                .corner_radii(px(3.)),
            );
        }
        if let Some(at) = self.view.check {
            let checked = self.source.as_bytes()[at] != b' ';
            let b = rect(
                self.left() - px(22.),
                self.origin.y + self.line_height * 0.5 - px(7.),
                px(14.),
                px(14.),
            );
            if checked {
                w.paint_quad(fill(b, rgb(c.accent)).corner_radii(px(4.)));
                let style = TextRun {
                    font: w.text_style().font().bold(),
                    color: rgb(c.inverse).into(),
                    len: "✓".len(),
                    ..Default::default()
                };
                let mark = w
                    .text_system()
                    .shape_line("✓".into(), px(12.), &[style], None);
                let origin = gpui_kit::point(b.center().x - mark.width * 0.5, b.top());
                let _ = mark.paint(origin, px(14.), TextAlign::Left, None, w, cx);
            } else {
                w.paint_quad(
                    gpui_kit::outline(b, rgb(c.edge), Default::default()).corner_radii(px(4.)),
                );
            }
        }
        let _ = self
            .line
            .paint_background(point, self.line_height, TextAlign::Left, None, w, cx);
        for b in selections
            .iter()
            .flat_map(|(range, _)| self.fragments(range.clone()))
        {
            w.paint_quad(fill(b, rgb(c.select)).corner_radii(px(2.)));
        }
        let _ = self
            .line
            .paint(point, self.line_height, TextAlign::Left, None, w, cx);
        if let Some(range) = marked {
            for b in self.fragments(range.clone()) {
                w.paint_quad(fill(
                    rect(b.left(), b.bottom() - px(3.), b.size.width, px(1.)),
                    rgb(c.accent),
                ));
            }
        }
    }
}
