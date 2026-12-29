//! One canvas for the visible scope. Keep node positions shared with hit testing.
use super::layout::Chart;
use super::*;
use gpui_kit::{Bounds, PathBuilder, Point, Rgba, Window, canvas, fill, point, size};

type Pos = Point<f32>;
type Curve = [Pos; 4];

fn wash(hue: u32, alpha: f32) -> Rgba {
    Rgba {
        a: alpha,
        ..rgb(hue)
    }
}

fn disc(w: &mut Window, p: Pos, r: f32, color: Rgba) {
    let origin = point(px(p.x - r), px(p.y - r));
    let diameter = px(2. * r);
    w.paint_quad(fill(Bounds::new(origin, size(diameter, diameter)), color).corner_radii(px(r)));
}

fn curve(a: Pos, b: Pos, same_band: bool, focus: bool, frame: &Bounds<f32>) -> Curve {
    let d = b - a;
    let length = d.x.hypot(d.y);
    if same_band || length < 22. {
        // Lift short selected links clear of both markers to leave room for a tip.
        let unit = if length < 0.01 {
            point(1., 0.)
        } else {
            d / length
        };
        let bow = (length * 0.12).clamp(1.5, 16.);
        let lift = if focus {
            (20. - length * 0.5).max(bow)
        } else {
            bow
        };
        let mut side = point(unit.y, -unit.x) * lift;
        // Near the first/last day or band, bend back into the paper so even
        // a dependency between adjacent dots keeps its direction marker.
        if !frame.contains(&((a + b) * 0.5 + side)) {
            side = -side;
        }
        let tangent = unit * (length * 0.32 - (lift - bow) * 0.56);
        [a, a + tangent + side, b - tangent + side, b]
    } else {
        let shoulder = point(d.x * 0.36, d.y * 0.08);
        [a, a + shoulder, b - shoulder, b]
    }
}

fn trace(path: &mut PathBuilder, [a, u, v, b]: Curve) {
    path.move_to(a.map(px));
    path.cubic_bezier_to(b.map(px), u.map(px), v.map(px));
}

// Draw along the actual tangent, even for vertical or backwards dependencies.
// Prefer the less crowded end when many neighbours share a selected node.
fn arrow(path: &mut PathBuilder, [a, u, v, b]: Curve, incoming: bool) {
    let d = b - a;
    let t: f32 = if d.x.hypot(d.y) < 38. {
        0.5
    } else if incoming {
        0.34
    } else {
        0.66
    };
    let s = 1. - t;
    let left = a * (s * s) + u * (2. * s * t) + v * (t * t);
    let right = u * (s * s) + v * (2. * s * t) + b * (t * t);
    let center = left * s + right * t;
    let tangent = right - left;
    let unit = tangent / tangent.x.hypot(tangent.y).max(0.01);
    let wing = point(-unit.y, unit.x) * 3.1;
    let base = center - unit * 3.;
    path.move_to((center + unit * 4.).map(px));
    path.line_to((base + wing).map(px));
    path.line_to((base - wing).map(px));
    path.close();
}

fn paint(w: &mut Window, path: PathBuilder, color: Rgba) {
    if let Ok(shape) = path.build() {
        w.paint_path(shape, color);
    }
}

pub(super) fn paper(
    chart: std::rc::Rc<Chart>,
    selected: Option<usize>,
    zoom: f32,
) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, w, _| {
            let c = colors();
            let origin = bounds.origin.map(f32::from);
            let frame = bounds.map(f32::from).inset(4.);
            let clip = w.content_mask().bounds.dilate(px(26.)).map(f32::from);
            let focus = selected.filter(|&i| i < chart.nodes.len());
            for (i, band) in chart.bands.iter().enumerate() {
                let y = bounds.origin.y + px(band.y * zoom);
                let h = px(band.height * zoom);
                let strip = Bounds::new(point(bounds.origin.x, y), size(bounds.size.width, h));
                if focus.is_some_and(|id| chart.nodes[id].band == i) {
                    w.paint_quad(fill(strip, wash(tint(band.family), 0.065)));
                } else if i % 2 == 1 {
                    w.paint_quad(fill(strip, wash(c.text, 0.022)));
                }
                let line = Bounds::new(strip.origin, size(bounds.size.width, px(1.)));
                w.paint_quad(fill(line, wash(c.edge, 0.16)));
            }
            for (x, _) in &chart.ticks {
                let p = bounds.origin + point(px(*x * zoom), px(0.));
                let line = Bounds::new(p, size(px(1.), bounds.size.height));
                w.paint_quad(fill(line, wash(c.edge, 0.18)));
            }

            let positions: Vec<_> = chart
                .nodes
                .iter()
                .map(|n| origin + point(n.x, n.y) * zoom)
                .collect();
            let zoom_detail = (zoom.sqrt() - 1.).min(2.5);
            let sparse = positions.len() <= 48;
            let radius = if sparse { 4.3 } else { 2.05 } + zoom_detail;
            let width = px(if sparse { 1.35 } else { 0.85 } + 0.18 * zoom_detail);
            let mut tips = PathBuilder::fill();
            let mut has_tips = false;
            let mut paths: Vec<Option<PathBuilder>> = chart.bands.iter().map(|_| None).collect();
            let mut direct = [Vec::new(), Vec::new()];
            let mut neighbours = vec![None; positions.len()];
            let hues = [c.accent, c.positive];

            // One pass, at most one background stroke per band. Reject a link
            // only if both endpoints lie outside the same expanded clip edge.
            for &(from, to) in &chart.links {
                let a = positions[from];
                let b = positions[to];
                if a.x.max(b.x) < clip.origin.x
                    || a.x.min(b.x) > clip.right()
                    || a.y.max(b.y) < clip.origin.y
                    || a.y.min(b.y) > clip.bottom()
                {
                    continue;
                }
                let band = chart.nodes[from].band;
                let active = focus == Some(to) || focus == Some(from);
                let line = curve(a, b, band == chart.nodes[to].band, active, &frame);
                if active {
                    let outgoing = focus == Some(from);
                    let rank = usize::from(outgoing);
                    neighbours[if outgoing { to } else { from }] = Some(hues[rank]);
                    direct[rank].push(line);
                } else {
                    if sparse {
                        arrow(&mut tips, line, false);
                        has_tips = true;
                    }
                    trace(
                        paths[band].get_or_insert_with(|| PathBuilder::stroke(width)),
                        line,
                    );
                }
            }
            let dark = rgb(c.panel).g < 0.5;
            let opacity = if dark { 0.17 } else { 0.22 } + zoom_detail * 0.045;
            let alpha = if sparse {
                0.5
            } else if focus.is_some() {
                opacity * 0.80
            } else {
                opacity
            };
            for (band, path) in chart.bands.iter().zip(paths) {
                if let Some(path) = path {
                    paint(w, path, wash(tint(band.family), alpha));
                }
            }
            if has_tips {
                paint(w, tips, wash(c.text, 0.56));
            }
            let fade = if !sparse && focus.is_some() {
                0.74
            } else {
                0.96
            };
            for (i, &p) in positions.iter().enumerate() {
                if clip.contains(&p) && focus != Some(i) && neighbours[i].is_none() {
                    let family = chart.bands[chart.nodes[i].band].family;
                    disc(w, p, radius, wash(tint(family), fade));
                }
            }

            let Some(chosen) = focus else { return };
            for (rank, lines) in direct.iter().enumerate() {
                if lines.is_empty() {
                    continue;
                }
                let mut halo = PathBuilder::stroke(px(3.7));
                let mut wire = PathBuilder::stroke(px(1.7));
                let mut tips = PathBuilder::fill();
                for &line in lines {
                    trace(&mut halo, line);
                    trace(&mut wire, line);
                    arrow(&mut tips, line, rank == 0);
                }
                paint(w, halo, wash(c.panel, 0.82));
                paint(w, wire, rgb(hues[rank]));
                paint(w, tips, rgb(hues[rank]));
            }
            for (p, hue) in positions.iter().zip(neighbours) {
                if let Some(hue) = hue
                    && clip.contains(p)
                {
                    disc(w, *p, radius + 1.9, rgb(c.panel));
                    disc(w, *p, radius + 0.9, rgb(hue));
                }
            }
            let p = positions[chosen];
            if clip.contains(&p) {
                disc(w, p, radius + 5., wash(c.text, 0.14));
                disc(w, p, radius + 3.3, rgb(c.text));
                disc(w, p, radius + 1.8, rgb(c.panel));
                disc(
                    w,
                    p,
                    radius + 0.4,
                    rgb(tint(chart.bands[chart.nodes[chosen].band].family)),
                );
            }
        },
    )
    .absolute()
    .size_full()
}
