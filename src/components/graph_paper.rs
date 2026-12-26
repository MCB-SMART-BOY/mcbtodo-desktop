//! Fixed-size graph paper shared by both workspace renderers.
use super::colors;
use gpui_kit::{
    Bounds, BoxShadow, IntoElement, PathBuilder, Styled as _, canvas, fill, point, px, rgb, rgba,
    size,
};

pub(crate) const NODE_W: f32 = 168.;
pub(crate) const NODE_H: f32 = 95.;

pub(crate) fn node_shadow(scale: f32) -> Vec<BoxShadow> {
    let c = colors();
    let tint = rgba((c.shadow << 8) | (5 * c.shadow_strength));
    vec![BoxShadow::new(px(0.), px(2. * scale), tint.into()).blur_radius(px(5. * scale))]
}

pub(crate) fn dots() -> impl IntoElement {
    canvas(
        |_, _, _| {},
        |bounds, _, window, _| {
            let dot = size(px(1.6), px(1.6));
            let tint = rgb(colors().border);
            let mut y = px(8.2);
            while y < bounds.size.height {
                let mut x = px(8.2);
                while x < bounds.size.width {
                    window.paint_quad(
                        fill(Bounds::new(bounds.origin + point(x, y), dot), tint)
                            .corner_radii(px(0.8)),
                    );
                    x += px(18.);
                }
                y += px(18.);
            }
        },
    )
    .absolute()
    .size_full()
}

pub(crate) const BOX_W: f32 = 760.;
pub(crate) const BOX_H: f32 = 520.;
pub(crate) const RING_MIN_W: f32 = 616.;
pub(crate) const RING_LIMIT: usize = 6;

// Positions refer to node centers in the shared card and connector frame.
pub(crate) fn position(index: usize, count: usize) -> (f32, f32) {
    let y = (218. + NODE_H * 0.5) / BOX_H;
    if index == 0 {
        return (0.5, y);
    }
    let angle = std::f32::consts::TAU * (index - 1) as f32 / count as f32;
    (
        0.5 + 260. / BOX_W * angle.sin(),
        y - 180. / BOX_H * angle.cos(),
    )
}

pub(crate) fn connectors(
    count: usize,
    incoming: usize,
    focus: Option<usize>,
    zoom: f32,
) -> impl IntoElement {
    let edges = (0..count)
        .map(|i| if i < incoming { (i + 1, 0) } else { (0, i + 1) })
        .collect();
    ring_edges(count, edges, focus.map(|i| i + 1), zoom)
}

/// Coordinates are in logical units. Routing is independent of theme and
/// zoom, and all labels remain in the card rectangles.
pub(crate) type Vertex = (f32, f32);

/// Liang–Barsky clipping against an open rectangle. Treat the clearance
/// margin as open, so paths can follow a tangent without hiding under a card.
pub(crate) fn cuts(a: Vertex, b: Vertex, center: Vertex, half: Vertex) -> bool {
    let (mut enter, mut leave) = (0f32, 1f32);
    for (from, to, c, radius) in [(a.0, b.0, center.0, half.0), (a.1, b.1, center.1, half.1)] {
        let d = to - from;
        if d.abs() < 0.001 {
            if (from - c).abs() >= radius {
                return false;
            }
        } else {
            let lo = (c - radius - from) / d;
            let hi = (c + radius - from) / d;
            enter = enter.max(lo.min(hi));
            leave = leave.min(lo.max(hi));
        }
    }
    enter < leave
}

fn port(center: Vertex, next: Vertex) -> Vertex {
    let dx = next.0 - center.0;
    let dy = next.1 - center.1;
    let scale = (dx.abs() / (NODE_W * 0.5)).max(dy.abs() / (NODE_H * 0.5));
    (center.0 + dx / scale, center.1 + dy / scale)
}

/// A ring contains at most eight cards. Straight spokes need only one
/// intersection check. A blocked chord gets the shortest clear path via
/// the corners of padded cards, with a slight penalty for extra bends.
fn route(centers: &[Vertex], src: usize, dst: usize) -> Vec<Vertex> {
    let (a, b) = (centers[src], centers[dst]);
    let (hw, hh) = (NODE_W * 0.5 + 4., NODE_H * 0.5 + 4.);
    let clear = |from, to| {
        !centers.iter().enumerate().any(|(i, &center)| {
            !(i == src && from == a || i == dst && to == b)
                && cuts(from, to, center, (hw - 0.1, hh - 0.1))
        })
    };
    if clear(a, b) {
        return vec![port(a, b), port(b, a)];
    }
    let mut vertices = vec![a, b];
    for &(x, y) in centers {
        vertices.extend([
            (x - hw, y - hh),
            (x - hw, y + hh),
            (x + hw, y - hh),
            (x + hw, y + hh),
        ]);
    }
    let n = vertices.len();
    let mut costs = vec![f32::INFINITY; n];
    let mut parent = vec![None; n];
    let mut visited = vec![false; n];
    costs[0] = 0.;
    while let Some(i) = (0..n)
        .filter(|&i| !visited[i] && costs[i].is_finite())
        .min_by(|&i, &j| costs[i].total_cmp(&costs[j]))
    {
        if i == 1 {
            break;
        }
        visited[i] = true;
        let from = vertices[i];
        for (j, &to) in vertices.iter().enumerate() {
            if visited[j] {
                continue;
            }
            let cost = costs[i] + (from.0 - to.0).hypot(from.1 - to.1) + 6.;
            if cost < costs[j] && clear(from, to) {
                costs[j] = cost;
                parent[j] = Some(i);
            }
        }
    }
    if parent[1].is_none() {
        return vec![];
    }
    let mut line = vec![b];
    let mut i = 1;
    while let Some(prev) = parent[i] {
        line.push(vertices[prev]);
        i = prev;
    }
    line.reverse();
    let end = line.len() - 1;
    line[0] = port(a, line[1]);
    line[end] = port(b, line[end - 1]);
    line
}

pub(crate) fn paint_arrow(
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    points: &[Vertex],
    reverse: bool,
    active: bool,
    zoom: f32,
    window: &mut gpui_kit::Window,
) {
    if points.len() < 2 {
        return;
    }
    let at = |(x, y): Vertex| origin + point(px(x * zoom), px(y * zoom));
    let mut path = PathBuilder::stroke(px((if active { 1.4 * zoom } else { zoom }).max(0.65)));
    path.move_to(at(points[0]));
    for &p in &points[1..] {
        path.line_to(at(p));
    }
    let mut arrow = |(x, y): Vertex, (tx, ty): Vertex| {
        let (dx, dy) = (x - tx, y - ty);
        let length = dx.hypot(dy).max(0.1);
        let (u, v) = (dx / length, dy / length);
        let s = length.min(6.);
        path.move_to(at((x - s * u + 3. * v, y - s * v - 3. * u)));
        path.line_to(at((x, y)));
        path.line_to(at((x - s * u - 3. * v, y - s * v + 3. * u)));
    };
    let end = points.len() - 1;
    arrow(points[end], points[end - 1]);
    if reverse {
        arrow(points[0], points[1]);
    }
    if let Ok(path) = path.build() {
        window.paint_path(
            path,
            rgb(if active {
                colors().accent
            } else {
                colors().edge
            }),
        );
    }
}

/// Merge two reciprocal references into one double-headed route. The focus
/// is a node index and never changes the path or its direction.
pub(crate) fn ring_edges(
    count: usize,
    edges: Vec<(usize, usize)>,
    focus: Option<usize>,
    zoom: f32,
) -> impl IntoElement {
    let mut pairs = Vec::new();
    for &(a, b) in &edges {
        let both = edges.contains(&(b, a));
        if a == b || both && a > b {
            continue;
        }
        pairs.push((focus == Some(a) || focus == Some(b), a, b, both));
    }
    pairs.sort_unstable();
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let centers = (0..=count)
                .map(|i| {
                    let (x, y) = position(i, count);
                    (
                        f32::from(bounds.size.width) * x / zoom,
                        f32::from(bounds.size.height) * y / zoom,
                    )
                })
                .collect::<Vec<_>>();
            for (active, a, b, both) in pairs {
                paint_arrow(
                    bounds.origin,
                    &route(&centers, a, b),
                    both,
                    active,
                    zoom,
                    window,
                );
            }
        },
    )
    .absolute()
    .size_full()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_keeps_each_neighbor_inside_the_canvas_and_away_from_other_nodes() {
        for count in 0..=RING_LIMIT {
            for (w, h) in [(BOX_W, BOX_H), (RING_MIN_W, 390.)] {
                for i in 0..=count {
                    let (x, y) = position(i, count);
                    assert!(x.min(1. - x) * w >= NODE_W / 2.);
                    assert!(y.min(1. - y) * h >= NODE_H / 2.);
                    for j in 0..i {
                        let (u, v) = position(j, count);
                        assert!(
                            (x - u).abs() * w >= NODE_W + 8. || (y - v).abs() * h >= NODE_H + 8.
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn every_document_chord_avoids_other_cards_and_reaches_its_ports() {
        for count in 1..=7 {
            let centers = (0..=count)
                .map(|i| {
                    let (x, y) = position(i, count);
                    (x * BOX_W, y * BOX_H)
                })
                .collect::<Vec<_>>();
            for a in 0..=count {
                for b in 0..=count {
                    if a == b {
                        continue;
                    }
                    let line = route(&centers, a, b);
                    assert!(line.len() >= 2, "missing {count} {a}->{b}");
                    for segment in line.windows(2) {
                        for &center in &centers {
                            assert!(
                                !cuts(
                                    segment[0],
                                    segment[1],
                                    center,
                                    (NODE_W / 2. - 0.1, NODE_H / 2. - 0.1)
                                ),
                                "{count} {a}->{b} {line:?} over {center:?}"
                            );
                        }
                    }
                    for (index, p) in [(a, line[0]), (b, *line.last().unwrap())] {
                        let (x, y) = centers[index];
                        assert!(
                            (((p.0 - x).abs() / NODE_W).max((p.1 - y).abs() / NODE_H) - 0.5).abs()
                                < 0.001
                        );
                    }
                }
            }
        }
    }
}
