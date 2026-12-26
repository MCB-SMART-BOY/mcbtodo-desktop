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
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let at = |i| {
                let (x, y) = position(i, count);
                (
                    f32::from(bounds.size.width) * x,
                    f32::from(bounds.size.height) * y,
                )
            };
            let point_at = |x, y| bounds.origin + point(px(x), px(y));
            for i in 0..count {
                let (from, to) = if i < incoming {
                    (at(i + 1), at(0))
                } else {
                    (at(0), at(i + 1))
                };
                let (dx, dy) = (to.0 - from.0, to.1 - from.1);
                let scale = (dx.abs() / (zoom * NODE_W / 2.)).max(dy.abs() / (zoom * NODE_H / 2.));
                if scale <= 2. {
                    continue;
                }
                let (x, y) = (to.0 - dx / scale, to.1 - dy / scale);
                let length = dx.hypot(dy);
                let (u, v) = (dx / length * zoom, dy / length * zoom);
                let mut path = PathBuilder::stroke(px(zoom.max(0.65)));
                path.move_to(point_at(from.0 + dx / scale, from.1 + dy / scale));
                path.line_to(point_at(x, y));
                path.move_to(point_at(x - 6. * u + 3. * v, y - 6. * v - 3. * u));
                path.line_to(point_at(x, y));
                path.line_to(point_at(x - 6. * u - 3. * v, y - 6. * v + 3. * u));
                if let Ok(path) = path.build() {
                    window.paint_path(
                        path,
                        rgb(if focus == Some(i) {
                            colors().accent
                        } else {
                            colors().edge
                        }),
                    );
                }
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
}
