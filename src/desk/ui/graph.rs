//! Show the selected component of the visible DAG. Keep all layout and
//! selection local to the window; never ask for hidden prerequisites.
use super::*;
use gpui_kit::{PathBuilder, canvas, point};
use std::collections::{HashSet, VecDeque};

const LIMIT: usize = 32;
pub(super) const ISOLATED_PAGE: usize = 24;
pub(super) const HEIGHT: f32 = graph_paper::NODE_H;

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
    pub ring_incoming: Option<usize>,
}
impl Layout {
    /// Direct work links use the same centered diagram as Markdown. Cross
    /// edges or larger neighborhoods need the layered renderer to stay legible.
    pub(super) fn direct(rows: &[Row], focus: &Row, width: f32, height: f32) -> Option<Self> {
        use graph_paper::{BOX_H, BOX_W, NODE_W, RING_LIMIT, RING_MIN_W, position};
        let count = focus.requires.len() + focus.dependents.len();
        if width < RING_MIN_W || height < BOX_H || count == 0 || count > RING_LIMIT {
            return None;
        }
        let root = focus.item.id;
        let mut indices = HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            let id = row.item.id;
            if id == root || focus.requires.contains(&id) || focus.dependents.contains(&id) {
                indices.insert(id, i);
            }
        }
        let neighbors = |ids: &[Id]| -> Option<Vec<usize>> {
            let mut found = ids
                .iter()
                .map(|id| indices.get(id).copied())
                .collect::<Option<Vec<_>>>()?;
            if found.iter().any(|&i| {
                rows[i]
                    .requires
                    .iter()
                    .any(|id| *id != root && indices.contains_key(id))
            }) {
                return None;
            }
            found.sort_by_key(|&i| order(&rows[i]));
            Some(found)
        };
        let width = width.min(BOX_W);
        let nodes = std::iter::once(*indices.get(&root)?)
            .chain(neighbors(&focus.requires)?)
            .chain(neighbors(&focus.dependents)?)
            .enumerate()
            .map(|(ordinal, index)| {
                let (x, y) = position(ordinal, count);
                Node {
                    index,
                    x: x * width - NODE_W / 2.,
                    y: y * BOX_H - HEIGHT / 2.,
                }
            })
            .collect();
        Some(Self {
            nodes,
            width,
            height,
            card: NODE_W,
            // Masks are only computed on the layered layout.
            columns: 0,
            cell: [0.; 2],
            vertical: false,
            local: true,
            lone: false,
            ring_incoming: Some(focus.requires.len()),
        })
    }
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
        // Collection outlines reach 22px into a cell. Allow another 4px beside
        // the card and reserve extra space above and below for their labels.
        let ch = HEIGHT + 2. * 42.;
        let card = (cw - 2. * 26.).min(graph_paper::NODE_W);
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
                    x: cw * x + (cw - card) / 2.,
                    y: ch * y + (ch - HEIGHT) / 2.,
                });
            }
        }
        Self {
            nodes,
            card,
            width: cw * columns as f32,
            height: ch * count as f32,
            vertical,
            columns,
            cell: [cw, ch],
            local,
            lone: isolated,
            ring_incoming: None,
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
                    colors().accent
                } else {
                    colors().edge
                };
                let mid = (x + ex) / 2.;
                let mut line = PathBuilder::stroke(px(z));
                let skip = ex - x > card && !vertical;
                let (y, ey) = if skip { (y - 19., ey - 19.) } else { (y, ey) };
                let folded = !vertical && from.x == to.x;
                if folded {
                    let cx = from.x + card / 2.;
                    let end = to.y - 1.;
                    line.move_to(at(cx, from.y + HEIGHT));
                    line.line_to(at(cx, end));
                    line.move_to(at(cx - 3., end - 6.));
                    line.line_to(at(cx, end));
                    line.line_to(at(cx + 3., end - 6.));
                } else {
                    line.move_to(at(x, y));
                    if skip {
                        // Route an edge that skips a level above the intermediate cards.
                        let lane = 6.;
                        line.cubic_bezier_to(at(x + 15., lane), at(x + 12., y), at(x + 3., lane));
                        line.line_to(at(ex - 15., lane));
                        line.cubic_bezier_to(at(ex - 5., ey), at(ex - 4., lane), at(ex - 16., ey));
                    } else if (ey - y).abs() > HEIGHT && !vertical {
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
                    line.line_to(at(ex, ey));
                    line.move_to(at(ex - 6., ey - 3.));
                    line.line_to(at(ex, ey));
                    line.line_to(at(ex - 6., ey + 3.));
                }
                if let Ok(p) = line.build() {
                    window.paint_path(p, rgb(color));
                }
            }
        },
    )
    .absolute()
    .size_full()
}
// Keep the list independent of the bounded drawing. It must be possible
// to reach the ninth prerequisite or twenty-fifth isolated item with a key.
fn listing(rows: &[Row], origin: Id) -> Vec<(usize, &'static str)> {
    let base = rows.iter().find(|row| row.item.id == origin);
    let before = base
        .map(|r| r.requires.iter().copied().collect::<HashSet<_>>())
        .unwrap_or_default();
    let after = base
        .map(|r| r.dependents.iter().copied().collect::<HashSet<_>>())
        .unwrap_or_default();
    let rank = |row: &Row| {
        if row.item.id == origin {
            0
        } else if before.contains(&row.item.id) {
            1
        } else if after.contains(&row.item.id) {
            2
        } else {
            3
        }
    };
    let mut items: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.item.inbox)
        .map(|(i, r)| (i, rank(r)))
        .collect();
    items.sort_by_key(|(i, kind)| (*kind, order(&rows[*i])));
    items
        .into_iter()
        .map(|(i, kind)| (i, ["起点", "前置", "后续", "其他"][kind]))
        .collect()
}

impl Workbench {
    pub(super) fn toggle_graph_list(&mut self, cx: &mut Context<Self>) {
        if self.sending || self.form.is_some() {
            return;
        }
        let rows = &self.shown.view.rows;
        let Some(origin) = self
            .selected()
            .or_else(|| {
                rows.iter()
                    .find(|r| !r.requires.is_empty() || !r.dependents.is_empty())
            })
            .or_else(|| rows.first())
            .map(|r| r.item.id)
        else {
            return;
        };
        if self.shown.focus != Some(origin) {
            self.select(origin, cx);
        }
        self.nav.canvas.list_origin = self.nav.canvas.list_origin.is_none().then_some(origin);
        self.nav.graph_list = UniformListScrollHandle::new();
        self.completing = None;
        cx.notify();
    }

    pub(super) fn graph_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.nav.mode != Mode::Graph || self.page != Page::Board {
            return false;
        }
        match key {
            "i" => self.toggle_graph_list(cx),
            "up" | "k" | "down" | "j" if !self.nav.multi => {
                if self.nav.canvas.list_origin.is_none() {
                    self.toggle_graph_list(cx);
                }
                let Some(origin) = self.nav.canvas.list_origin else {
                    return true;
                };
                let rows = &self.shown.view.rows;
                let order = listing(rows, origin);
                let step = if matches!(key, "up" | "k") { -1 } else { 1 };
                let index = order
                    .iter()
                    .position(|&(i, _)| Some(rows[i].item.id) == self.shown.focus)
                    .map_or(0, |i| i.saturating_add_signed(step).min(order.len() - 1));
                if let Some(&(i, _)) = order.get(index) {
                    self.select(rows[i].item.id, cx);
                    self.nav
                        .graph_list
                        .scroll_to_item(index, ScrollStrategy::Nearest);
                }
            }
            "enter" if self.nav.canvas.list_origin.is_some() => self.toggle_graph_list(cx),
            "left" | "right" if !self.nav.multi => {
                self.jump_related(key == "left", w, cx);
                if let Some(origin) = self.nav.canvas.list_origin {
                    let rows = &self.shown.view.rows;
                    if let Some(index) = listing(rows, origin)
                        .iter()
                        .position(|&(i, _)| Some(rows[i].item.id) == self.shown.focus)
                    {
                        self.nav
                            .graph_list
                            .scroll_to_item(index, ScrollStrategy::Nearest);
                    }
                }
            }
            _ => return false,
        }
        true
    }

    pub(super) fn graph_list(&self, origin: Id, width: f32, cx: &mut Context<Self>) -> Div {
        let entries = listing(&self.shown.view.rows, origin);
        let total = entries.len();
        let list = uniform_list(
            "graph-list",
            total,
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|pos| {
                        let (idx, kind) = *entries.get(pos)?;
                        let r = app.shown.view.rows.get(idx)?;
                        let id = r.item.id;
                        let selected = Some(id) == app.shown.focus;
                        let (label, ink) = inspect::status(r);
                        let mut line = row()
                            .id(format!("graph-row-{id}"))
                            .cursor_pointer()
                            .h(px(44.))
                            .px_4()
                            .gap_2()
                            .border_b_1()
                            .border_color(rgb(colors().rule))
                            .bg(rgb(if selected {
                                colors().select
                            } else {
                                colors().panel
                            }))
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .child(caption(kind).w(px(40.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(r.item.title.clone()),
                            )
                            .child(caption(label).text_color(rgb(ink)));
                        if width > 550. {
                            line = line
                                .child(
                                    caption(format!(
                                        "前置 {}   后续 {}",
                                        r.requires.len(),
                                        r.dependents.len()
                                    ))
                                    .w(px(110.)),
                                )
                                .child(
                                    mono(format!("#{:.8}", id.to_string()))
                                        .text_color(rgb(colors().muted)),
                                );
                        }
                        Some(
                            line.on_click(cx.listener(move |a, _, w, cx| {
                                if a.shown.view.rows.iter().any(|r| r.item.id == id)
                                    && !a.sending
                                    && a.form.is_none()
                                {
                                    a.follow(id, w, cx);
                                    a.nav.canvas.list_origin = None;
                                }
                            }))
                            .into_any_element(),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.nav.graph_list)
        .flex_1();
        column()
            .flex_1()
            .min_h_0()
            .child(
                row()
                    .h(px(34.))
                    .px_4()
                    .child(caption(format!("范围内 {total} 项 · 直接关联优先"))),
            )
            .child(list)
            .child(
                caption("↑ ↓ 选择    Enter 定位到图    Esc 收起")
                    .px_4()
                    .pt_2()
                    .pb(px(48.)),
            )
    }

    pub(super) fn graph_details(&self, focus: &Row, width: f32, cx: &mut Context<Self>) -> Div {
        let id = focus.item.id;
        let relation = |ids: &[Id]| {
            let name = ids
                .iter()
                .find_map(|id| self.shown.view.rows.iter().find(|r| r.item.id == *id))
                .map(|r| format!("{} · {}", r.item.title, inspect::status(r).0))
                .unwrap_or_else(|| "—".into());
            if ids.len() > 1 {
                format!("{name} 等 {} 项", ids.len())
            } else {
                name
            }
        };
        let mut pane = column()
            .flex_none()
            .px(px(if width < 560. { 18. } else { 32. }))
            .pt_3()
            .gap_2()
            .border_t_1()
            .border_color(rgb(colors().border));
        let mut heading = row()
            .gap_3()
            .child(title(focus.item.title.clone()).flex_1().truncate());
        if width >= 520. {
            heading = heading.child(caption(format!("#{:.8}", id.to_string())));
        }
        pane = pane.child(
            heading.child(
                button("open-graph-work", "查看工作详情")
                    .h(px(28.))
                    .on_click(cx.listener(move |a, _, w, cx| a.inspect_visible_work(id, w, cx))),
            ),
        );
        if width >= 560. {
            for (label, ids) in [("前置", &focus.requires), ("后续", &focus.dependents)] {
                pane = pane.child(
                    row()
                        .h(px(22.))
                        .child(caption(label).w(px(56.)))
                        .child(div().flex_1().truncate().child(relation(ids))),
                );
            }
        }
        let mut low = row().gap_2().pb(px(12.));
        if let Some(b) = focus.item.block {
            let start = b.start.with_timezone(&self.shown.zone);
            let time = format!(
                "{}  {}",
                start.format("%m/%d"),
                agenda::time_label(&self.shown, b)
            );
            low = low.child(
                control("graph-week")
                    .text_color(rgb(colors().accent))
                    .child(icon(Icon::Calendar, colors().accent))
                    .child(time)
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("在周历中定位").build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.sending
                            || app.form.is_some()
                            || app.nav.multi
                            || app.page != Page::Board
                            || !app
                                .shown
                                .view
                                .rows
                                .iter()
                                .any(|r| r.item.id == id && r.item.block == Some(b))
                        {
                            return;
                        }
                        app.set_mode(Mode::Week, w, cx);
                        app.nav.retain_selection = true;
                        app.select(id, cx);
                        app.nav.compact_details = false;
                        app.nav.hide_details = true;
                        app.reveal_week_time(start, f32::from(w.viewport_size().height));
                        app.set_date(start.date_naive(), w, cx);
                    })),
            );
        }
        if width >= 570. {
            low = low
                .child(div().flex_1())
                .child(caption("← → 沿依赖移动    ↑ ↓ 列表    Enter 详情").text_size(px(12.)));
        }
        pane.child(low)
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
                    extra_blocks: vec![],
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
    fn direct_dependencies_use_the_four_spokes_without_changing_direction() {
        let rows = fixture(6, &[(0, 1), (1, 2), (1, 3), (1, 4), (4, 5)]);
        let layout = Layout::direct(&rows, &rows[1], 839., 724.).unwrap();
        assert_eq!(layout.ring_incoming, Some(1));
        assert_eq!(layout.nodes.len(), 5);
        assert_eq!(layout.nodes[0].index, 1);
        assert_eq!(layout.nodes[1].index, 0);
        for (n, (x, y)) in layout.nodes.iter().zip([
            (296., 218.),
            (296., 38.),
            (556., 218.),
            (296., 398.),
            (36., 218.),
        ]) {
            assert!((n.x - x).abs() < 0.01 && (n.y - y).abs() < 0.01);
        }
        assert!(Layout::direct(&rows, &rows[1], 480., 724.).is_none());
        let crossed = fixture(3, &[(0, 1), (1, 2), (0, 2)]);
        assert!(Layout::direct(&crossed, &crossed[1], 839., 724.).is_none());
        let broad = fixture(9, &(0..8).map(|i| (i, 8)).collect::<Vec<_>>());
        assert!(Layout::direct(&broad, &broad[8], 839., 724.).is_none());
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
