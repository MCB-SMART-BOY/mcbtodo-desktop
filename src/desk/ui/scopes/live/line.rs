//! Shape once and share that exact layout between painting, pointer hits,
//! vertical movement and the platform's UTF-16 geometry queries.
use super::{
    projection::{Fence, Projection},
    *,
};
use gpui_kit::{TextAlign, TextRun, WrappedLine, fill, font, rgba, size};

pub(super) struct Line {
    pub origin: Point<Pixels>,
    pub start: usize,
    pub source: String,
    pub active: Vec<Range<usize>>,
    pub fence: Fence,
    view: Projection,
    line: WrappedLine,
    height: Pixels,
    inset: Pixels,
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
        w: &Window,
    ) -> Self {
        let c = colors();
        let view = Projection::new(&source, &active, fence);
        let mut text = String::with_capacity(source.len());
        let mut runs = Vec::new();
        for r in &view.runs {
            let s = r.style;
            text.push_str(&source[r.bytes.clone()]);
            let mut face = if s.code {
                font("monospace")
            } else {
                w.text_style().font()
            };
            if s.bold {
                face = face.bold()
            }
            if s.italic {
                face = face.italic()
            }
            let ink = if s.marker || s.strike {
                c.muted
            } else if s.link {
                c.accent
            } else if s.code {
                c.violet
            } else if view.quote {
                c.subtle
            } else {
                c.text
            };
            runs.push(TextRun {
                len: r.bytes.len(),
                font: face,
                color: rgb(ink).into(),
                background_color: (s.code && !view.code).then(|| rgb(c.soft).into()),
                underline: s.link.then(|| gpui_kit::UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                strikethrough: s.strike.then(|| gpui_kit::StrikethroughStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
            });
        }
        let inset = px(if view.check.is_some() {
            24.
        } else if view.bullet || view.quote {
            15.
        } else if view.code {
            10.
        } else {
            2.
        });
        let scale = reading_scale(width.into());
        let (font_size, height) = match view.heading {
            1 => (22. + 3. * scale, 40.),
            2 => (19. + 2. * scale, 36.),
            3..=6 => (16. + scale, 31.),
            _ if view.code => (13., 24.),
            _ => (14. + scale, 28.),
        };
        let wrap = (width - inset - px(10.)).max(px(20.));
        let line = w
            .text_system()
            .shape_text(text.into(), px(font_size), &runs, Some(wrap), None)
            .ok()
            .and_then(|mut lines| lines.pop())
            .unwrap_or_default();
        Self {
            origin: Default::default(),
            start: 0,
            source,
            active,
            fence,
            view,
            line,
            height: px(height),
            inset,
        }
    }

    pub fn height(&self) -> Pixels {
        self.line.size(self.height).height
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
        let index = self.view.display(at.saturating_sub(self.start));
        let i = self.visual(index);
        let x = self.line.unwrapped_layout.x_for_index(index) - self.wrap(i).1;
        rect(
            self.left() + x,
            self.origin.y + self.height * i,
            px(1.5),
            self.height,
        )
    }

    pub fn hit(&self, p: Point<Pixels>) -> usize {
        let i =
            (((p.y - self.origin.y) / self.height) as usize).min(self.line.wrap_boundaries().len());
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
            .filter(|_| p.x < self.left() && p.y < self.origin.y + self.height)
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
                    self.origin.y + self.height * i,
                    right - left,
                    self.height,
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
        let point = point(self.left(), self.origin.y);
        if self.view.code {
            w.paint_quad(fill(
                rect(self.origin.x, self.origin.y, width, self.height()),
                rgb(c.soft),
            ));
        } else if self.view.quote {
            w.paint_quad(fill(
                rect(
                    self.origin.x,
                    self.origin.y + px(2.),
                    px(3.),
                    self.height() - px(4.),
                ),
                rgb(c.edge),
            ));
        }
        if self.view.bullet {
            w.paint_quad(
                fill(
                    rect(
                        self.origin.x + px(4.),
                        self.origin.y + self.height * 0.5 - px(2.),
                        px(5.),
                        px(5.),
                    ),
                    rgb(c.subtle),
                )
                .corner_radii(px(3.)),
            );
        }
        if let Some(at) = self.view.check {
            let checked = self.source.as_bytes()[at] != b' ';
            let b = rect(
                self.origin.x + px(2.),
                self.origin.y + self.height * 0.5 - px(7.),
                px(14.),
                px(14.),
            );
            if checked {
                w.paint_quad(fill(b, rgb(c.accent)).corner_radii(px(3.)));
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
                    gpui_kit::outline(b, rgb(c.muted), Default::default()).corner_radii(px(3.)),
                );
            }
        }
        let _ = self
            .line
            .paint_background(point, self.height, TextAlign::Left, None, w, cx);
        for b in selections
            .iter()
            .flat_map(|(range, _)| self.fragments(range.clone()))
        {
            w.paint_quad(fill(b, rgba((c.accent << 8) | 0x42)));
        }
        let _ = self
            .line
            .paint(point, self.height, TextAlign::Left, None, w, cx);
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
