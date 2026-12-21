//! Show the selected component of the visible DAG. Keep all layout and
//! selection local to the window; never ask for hidden prerequisites.
use super::*;
use gpui_kit::{PathBuilder, canvas, point};
use std::collections::{HashSet, VecDeque};

const LIMIT: usize = 32;
pub(super) const ISOLATED_PAGE: usize = 24;
pub(super) const INSET: f32 = 30.;
pub(super) const HEIGHT: f32 = 106.;

struct Layers {
    levels: Vec<Vec<usize>>,
    local: bool,
}
fn order(r: &Row) -> (bool, Option<chrono::DateTime<chrono::Utc>>, Id) {
    let start = r.item.block.map(|b| b.start);
    (start.is_none(), start, r.item.id)
}

fn layers(rows: &[Row], focus: &Row, width: f32) -> Layers {
    let sort = |items: &mut [usize]| {
        items.sort_by_key(|&i| order(&rows[i]));
    };
    let index: HashMap<_, _> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.item.id, i))
        .collect();
    let here = index[&focus.item.id];
    // On a narrow screen show a vertical slice. On a very large graph,
    // bound the drawing, leaving every neighbour in the scrollable inspector.
    let nearby = || {
        let cap = if width < 530. {
            if width < 375. { 1 } else { 2 }
        } else {
            4
        };
        let side = |ids: &[Id]| {
            let mut found: Vec<_> = ids
                .iter()
                .filter_map(|id| index.get(id).copied())
                .take(cap)
                .collect();
            sort(&mut found);
            found
        };
        let mut levels = vec![side(&focus.requires), vec![here], side(&focus.dependents)];
        levels.retain(|v| !v.is_empty());
        Layers {
            levels,
            local: true,
        }
    };
    if width < 530. {
        return nearby();
    }
    let mut component = HashSet::from([here]);
    let mut queue = VecDeque::from([here]);
    while let Some(i) = queue.pop_front() {
        for id in rows[i].requires.iter().chain(&rows[i].dependents) {
            if let Some(&n) = index.get(id)
                && component.insert(n)
            {
                if component.len() > LIMIT {
                    return nearby();
                }
                queue.push_back(n);
            }
        }
    }
    let mut levels = Vec::new();
    let mut pending = component;
    while !pending.is_empty() {
        let mut next: Vec<_> = pending
            .iter()
            .copied()
            .filter(|&i| {
                rows[i]
                    .requires
                    .iter()
                    .all(|id| index.get(id).is_none_or(|j| !pending.contains(j)))
            })
            .collect();
        if next.is_empty() || next.len() > 6 || (levels.len() + 1) as f32 * 168. > width {
            return nearby();
        }
        sort(&mut next);
        for i in &next {
            pending.remove(i);
        }
        levels.push(next);
    }
    Layers {
        levels,
        local: false,
    }
}

#[derive(Clone, Copy)]
pub(super) struct Node {
    pub index: usize,
    pub x: f32,
    pub y: f32,
}
pub(super) struct Layout {
    pub nodes: Vec<Node>,
    pub card: f32,
    pub width: f32,
    pub height: f32,
    pub vertical: bool,
    pub columns: usize,
    pub cell: [f32; 2],
    pub local: bool,
    pub lone: bool,
}
impl Layout {
    pub(super) fn new(rows: &[Row], focus: &Row, width: f32) -> Self {
        // Leave enough space around every card for three inset boundaries.
        let lone = |r: &Row| r.requires.is_empty() && r.dependents.is_empty();
        let isolated = lone(focus);
        let vertical = !isolated && width < 600.;
        let (mut levels, mut local) = if isolated {
            let mut items: Vec<_> = rows
                .iter()
                .enumerate()
                .filter_map(|(i, r)| lone(r).then_some(i))
                .collect();
            items.sort_by_key(|&i| (rows[i].item.home, rows[i].item.id));
            let page = items
                .iter()
                .position(|&i| rows[i].item.id == focus.item.id)
                .unwrap_or(0)
                / ISOLATED_PAGE;
            let count = ((width / 218.) as usize).clamp(1, 5);
            let levels = items[page * ISOLATED_PAGE..]
                .iter()
                .take(ISOLATED_PAGE)
                .copied()
                .collect::<Vec<_>>()
                .chunks(count)
                .map(<[_]>::to_vec)
                .collect();
            (levels, items.len() > ISOLATED_PAGE)
        } else {
            let scaled = if vertical {
                (width - 48.).clamp(0., 529.)
            } else {
                // Allow one extra level when the terminal pair can stack.
                (width * 0.86 + 168.).max(530.)
            };
            let graph = layers(rows, focus, scaled);
            (graph.levels, graph.local)
        };
        // Turn a linear tail down beside a fork/join. Only a terminal
        // one-to-one edge can do this without changing the reading order.
        if !isolated && !vertical && !local {
            if levels.len() as f32 * 182. + 10. > width
                && let [_, _, .., previous, last] = levels.as_slice()
                && let ([a], [b]) = (previous.as_slice(), last.as_slice())
                && levels.iter().any(|items| items.len() > 1)
                && rows[*b].requires.as_slice() == [rows[*a].item.id]
                && rows[*a].dependents.as_slice() == [rows[*b].item.id]
            {
                let tail = *b;
                levels.pop();
                levels.last_mut().unwrap().push(tail);
            }
            if levels.len() as f32 * 182. + 10. > width {
                let graph = layers(rows, focus, (width * 0.86).max(530.));
                levels = graph.levels;
                local = graph.local;
            }
        }
        let down = vertical || isolated;
        let breadth = levels.iter().map(Vec::len).max().unwrap_or(1);
        let (columns, count) = if down {
            (breadth, levels.len())
        } else {
            (levels.len(), breadth)
        };
        let cw = ((width - 10.) / columns as f32).clamp(182., 264.);
        let ch = HEIGHT + INSET * 2. + 24.;
        let mut nodes = vec![];
        for (lane, items) in levels.iter().enumerate() {
            let indent = if isolated {
                0.
            } else {
                (breadth - items.len()) as f32 / 2.
            };
            for (slot, &index) in items.iter().enumerate() {
                let (x, y) = if down {
                    (slot as f32 + indent, lane as f32)
                } else {
                    (lane as f32, slot as f32 + indent)
                };
                nodes.push(Node {
                    index,
                    x: cw * x + INSET,
                    y: ch * y + (ch - HEIGHT) / 2.,
                });
            }
        }
        Self {
            nodes,
            card: cw - INSET * 2.,
            width: cw * columns as f32,
            height: ch * count as f32,
            vertical,
            columns,
            cell: [cw, ch],
            local,
            lone: isolated,
        }
    }
}

pub(super) fn links(
    layout: &Layout,
    rows: &[Row],
    selected: Id,
    z: f32,
) -> impl IntoElement + use<> {
    let mut edges = vec![];
    let positions: HashMap<_, _> = layout
        .nodes
        .iter()
        .map(|&node| (rows[node.index].item.id, node))
        .collect();
    for &to in &layout.nodes {
        let r = &rows[to.index];
        // The local view is a star. A link between two neighbours can span
        // omitted levels and would suggest a false direction in this layout.
        for id in &r.requires {
            let active = *id == selected || r.item.id == selected;
            if (!layout.local || active)
                && let Some(&from) = positions.get(id)
            {
                edges.push((from, to, active));
            }
        }
    }
    edges.sort_by_key(|edge| edge.2);
    let Layout {
        vertical,
        card,
        width,
        height,
        ..
    } = *layout;
    canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let left = bounds.origin.x + (bounds.size.width - px(width * z)) * 0.5;
            let top = bounds.origin.y + (bounds.size.height - px(height * z)) * 0.5;
            let at = |x: f32, y: f32| {
                if vertical {
                    point(left + px(y * z), top + px(x * z))
                } else {
                    point(left + px(x * z), top + px(y * z))
                }
            };
            let center = |n: Node| {
                if vertical {
                    (n.y + HEIGHT / 2., n.x + card / 2.)
                } else {
                    (n.x + card / 2., n.y + HEIGHT / 2.)
                }
            };
            let half = if vertical { HEIGHT / 2. } else { card / 2. };
            for (from, to, active) in edges {
                let (x, y) = center(from);
                let (ex, ey) = center(to);
                let (x, ex) = (x + half, ex - half - 1.);
                let color = if active {
                    colors().blue
                } else {
                    colors().muted
                };
                let mid = (x + ex) / 2.;
                let mut line = PathBuilder::stroke(px(if active { 2.2 * z } else { 1.55 * z }));
                let skip = ex - x > card && !vertical;
                let (y, ey) = if skip { (y - 19., ey - 19.) } else { (y, ey) };
                let folded = !vertical && from.x == to.x;
                let mut arrow = PathBuilder::fill();
                if folded {
                    let cx = from.x + card / 2.;
                    let end = to.y - 1.;
                    line.move_to(at(cx, from.y + HEIGHT));
                    line.line_to(at(cx, end));
                    arrow.move_to(at(cx, end));
                    arrow.line_to(at(cx - 5., end - 7.));
                    arrow.line_to(at(cx + 5., end - 7.));
                } else {
                    line.move_to(at(x, y));
                    arrow.move_to(at(ex, ey));
                    arrow.line_to(at(ex - 7., ey - 5.));
                    arrow.line_to(at(ex - 7., ey + 5.));
                    if skip {
                        // Route an edge that skips a level above the intermediate cards.
                        let lane = 6.;
                        line.cubic_bezier_to(at(x + 15., lane), at(x + 12., y), at(x + 3., lane));
                        line.line_to(at(ex - 15., lane));
                        line.cubic_bezier_to(at(ex - 5., ey), at(ex - 4., lane), at(ex - 16., ey));
                    } else if (ey - y).abs() > 86. && !vertical {
                        // Run through the empty gutter beside one card instead of
                        // tracing a membership border through the row gap.
                        let lane = x + 16.;
                        line.cubic_bezier_to(
                            at(lane, y + (ey - y).signum() * 15.),
                            at(lane, y),
                            at(lane, y),
                        );
                        line.line_to(at(lane, ey - (ey - y).signum() * 15.));
                        line.cubic_bezier_to(at(ex - 5., ey), at(lane, ey), at(lane, ey));
                    } else {
                        line.cubic_bezier_to(at(ex - 5., ey), at(mid, y), at(mid, ey));
                    }
                }
                if let Ok(p) = line.build() {
                    window.paint_path(p, rgb(color));
                }
                arrow.close();
                if let Ok(p) = arrow.build() {
                    window.paint_path(p, rgb(color));
                }
            }
        },
    )
    .absolute()
    .size_full()
}
impl Workbench {
    // The collection legend replaces this footer while the layer is shown.
    pub(super) fn graph_order(
        &self,
        layout: &Layout,
        selected: Id,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut timeline: Vec<_> = layout
            .nodes
            .iter()
            .map(|n| &self.shown.view.rows[n.index])
            .collect();
        timeline.sort_by_key(|r| order(r));
        let mut strip = row()
            .id("graph-order")
            .overflow_x_scroll()
            .gap_2()
            .mx(px(48.))
            .py_2()
            .min_w_0()
            .flex_none()
            .h(px(72.))
            .child(caption("排期").flex_none().px_2());
        for r in timeline {
            let id = r.item.id;
            let here = id == selected;
            let tint = if here {
                colors().blue
            } else if r.item.block.is_none() {
                colors().amber
            } else {
                colors().border
            };
            let label = r.item.block.map_or_else(
                || "未排期".to_owned(),
                |b| {
                    b.start
                        .with_timezone(&self.shown.zone)
                        .format("%m-%d  %R")
                        .to_string()
                },
            );
            strip = strip.child(
                column()
                    .id(format!("graph-order-{id}"))
                    .cursor_pointer()
                    .w(px(157.))
                    .h(px(56.))
                    .px_2()
                    .justify_center()
                    .gap_1()
                    .flex_none()
                    .rounded_lg()
                    .border_l_2()
                    .border_color(rgb(tint))
                    .bg(rgb(if here {
                        colors().select
                    } else {
                        colors().panel
                    }))
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .child(mono(label).text_size(px(12.)).text_color(rgb(
                        if tint == colors().border {
                            colors().muted
                        } else {
                            tint
                        },
                    )))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .child(r.item.title.clone()),
                    )
                    .on_click(cx.listener(move |app, _, w, cx| app.follow(id, w, cx))),
            );
        }
        strip
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::WorkItem;

    pub(in crate::desk::ui) fn fixture(size: usize, pairs: &[(usize, usize)]) -> Vec<Row> {
        let id = |i: usize| Id::from_u128(i as u128 + 1);
        let mut rows: Vec<_> = (0..size)
            .map(|i| Row {
                item: WorkItem {
                    execution: Default::default(),
                    id: id(i),
                    home: Id::nil(),
                    rev: 1,
                    title: i.to_string(),
                    status: Default::default(),
                    inbox: false,
                    due: None,
                    block: None,
                },
                requires: vec![],
                dependents: vec![],
                blocked_by: vec![],
                outside_blockers: None,
                ready: true,
                today: false,
                overdue: false,
                yesterday: false,
                unscheduled: true,
            })
            .collect();
        for &(source, sink) in pairs {
            rows[source].dependents.push(id(sink));
            rows[sink].requires.push(id(source));
            rows[sink].ready = false;
        }
        rows
    }

    #[test]
    fn fork_join_stays_in_place_when_selected_from_either_end() {
        let rows = fixture(7, &[(0, 2), (0, 1), (1, 3), (2, 3), (3, 4), (4, 5)]);
        for index in 0..6 {
            let view = layers(&rows, &rows[index], 1148.);
            assert!(!view.local);
            assert_eq!(
                view.levels,
                vec![vec![0], vec![1, 2], vec![3], vec![4], vec![5]]
            );
            let layout = Layout::new(&rows, &rows[index], 1148.);
            assert!(layout.width <= 1148.);
            assert!(
                layout
                    .nodes
                    .iter()
                    .all(|n| n.x + layout.card <= layout.width && n.y + HEIGHT <= layout.height)
            );
        }
        let compact = layers(&rows, &rows[3], 440.);
        assert_eq!(compact.levels, vec![vec![1, 2], vec![3], vec![4]]);
        let layout = Layout::new(&rows, &rows[3], 440.);
        assert!(layout.vertical && layout.width <= 440.);
        assert!(layout.nodes[2].y > layout.nodes[0].y + HEIGHT);
    }

    #[test]
    fn high_fan_in_is_bounded_without_dropping_focus() {
        let rows = fixture(101, &(0..100).map(|i| (i, 100)).collect::<Vec<_>>());
        let view = layers(&rows, &rows[100], 1148.);
        assert!(view.local);
        assert_eq!(view.levels[0].len(), 4);
        assert_eq!(view.levels[1], vec![100]);
    }
}
