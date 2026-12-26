//! Show the selected component of the visible DAG. Keep all layout and
//! selection local to the window; never ask for hidden prerequisites.
use super::*;
use gpui_kit::canvas;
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
        .filter(|(_, r)| !r.item.inbox)
        .map(|(i, r)| (r.item.id, i))
        .collect();
    let here = index[&focus.item.id];
    // On a narrow screen show a vertical slice. On a very large graph,
    // bound the drawing, leaving every neighbour in the scrollable inspector.
    let nearby = || {
        let cap = if width < 530. {
            if width < 375. { 2 } else { 3 }
        } else {
            4
        };
        let side = |ids: &[Id]| {
            let mut found: Vec<_> = ids.iter().filter_map(|id| index.get(id).copied()).collect();
            sort(&mut found);
            found.dedup();
            found.truncate(cap);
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
    pub card_h: f32,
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
            if !row.item.inbox
                && (id == root || focus.requires.contains(&id) || focus.dependents.contains(&id))
            {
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
            card_h: HEIGHT,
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
        let lone = |r: &Row| !r.item.inbox && r.requires.is_empty() && r.dependents.is_empty();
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
        let cw = ((width - 10.) / columns as f32).clamp(if vertical { 136. } else { 182. }, 264.);
        // Narrow dependencies use two lines and a vertical gutter. Three
        // levels always fit the minimum-height viewport at actual size.
        let card_h = if vertical { 44. } else { HEIGHT };
        let ch = card_h + if vertical { 26. } else { 84. };
        let card = (cw - if vertical && cw < 182. { 16. } else { 52. }).min(graph_paper::NODE_W);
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
                    y: ch * y + (ch - card_h) / 2.,
                });
            }
        }
        Self {
            nodes,
            card,
            card_h,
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

struct Wire {
    from: usize,
    to: usize,
    points: Vec<graph_paper::Vertex>,
}

impl Layout {
    /// Put each cross-level edge on its own rail, alternating above and
    /// below the cards. Every turn sits in a gutter, including joins into
    /// the same target. Never route by focus: selection changes ink only.
    fn routes(&self, rows: &[Row], root: Id) -> Vec<Wire> {
        let positions = self
            .nodes
            .iter()
            .map(|&n| (rows[n.index].item.id, n))
            .collect::<HashMap<_, _>>();
        let mut edges = Vec::new();
        for &to in &self.nodes {
            let row = &rows[to.index];
            for &source in &row.requires {
                if (!self.local || source == root || row.item.id == root)
                    && let Some(&from) = positions.get(&source)
                {
                    edges.push((from, to));
                }
            }
        }
        let axis = |p: graph_paper::Vertex| if self.vertical { (p.1, p.0) } else { p };
        let (w, h) = axis((self.card, self.card_h));
        let step = axis((self.cell[0], self.cell[1])).0;
        let pos = |n: Node| axis((n.x, n.y));
        let skip = |a: Node, b: Node| pos(b).0 - pos(a).0 > step * 1.5;
        let skips = edges.iter().filter(|&&(a, b)| skip(a, b)).count();
        let mut offset = 0_usize;
        let rails = edges
            .iter()
            .map(|&(from, to)| {
                if !skip(from, to) {
                    return 0;
                }
                offset += 1;
                if offset.is_multiple_of(2) { 1 } else { -1 }
            })
            .collect::<Vec<i8>>();
        let mut cross = 0_usize;
        let mut wires = vec![];
        for (index, &(a, b)) in edges.iter().enumerate() {
            let (sx, sy) = pos(a);
            let (tx, ty) = pos(b);
            let mut points = if (tx - sx).abs() < 0.1 {
                vec![(sx + w / 2., sy + h), (tx + w / 2., ty)]
            } else {
                // A port per incident edge. The ordering is independent
                // of the paint order and of the selected card.
                let spread = |out: bool, room: f32| {
                    let same =
                        |&(p, q): &(Node, Node)| if out { pos(p).0 == sx } else { pos(q).0 == tx };
                    let count = edges.iter().filter(|e| same(e)).count();
                    let n = edges[..index].iter().filter(|e| same(e)).count();
                    let spacing = (room / count as f32).min(14.);
                    (n as f32 - (count - 1) as f32 / 2.) * spacing
                };
                // At the same height, unrelated outbound and inbound
                // stubs can overlap across the gutter. Reserve separate
                // bands on each side of the centre, keeping the middle
                // solely for same-row neighbours. Skips leave further out.
                let port = |out: bool| {
                    let bypass = rails[index] != 0;
                    let side = |i: usize| {
                        let (p, q) = edges[i];
                        if rails[i] != 0 {
                            return rails[i];
                        }
                        let dy = pos(q).1 - pos(p).1;
                        if dy.abs() < 0.1 {
                            0
                        } else if (dy > 0.) == out {
                            1
                        } else {
                            -1
                        }
                    };
                    let sign = side(index);
                    if sign == 0 {
                        return 0.;
                    }
                    let mut before = 0;
                    let mut count = 0;
                    for (i, (p, q)) in edges.iter().enumerate() {
                        let same = if out {
                            p.index == a.index
                        } else {
                            q.index == b.index
                        };
                        if same && (rails[i] != 0) == bypass && side(i) == sign {
                            before += usize::from(i < index);
                            count += 1;
                        }
                    }
                    let rank = (before as f32 + 0.5) / count as f32;
                    let band = match (bypass, out) {
                        (false, false) => 0.05,
                        (false, true) => 0.14,
                        (true, false) => 0.24,
                        (true, true) => 0.33,
                    };
                    sign as f32 * h * (band + rank * 0.08)
                };
                let y = sy + h / 2. + port(true);
                let ey = ty + h / 2. + port(false);
                let gap = step - w;
                let out = sx + w;
                let start = (out, y);
                let end = (tx, ey);
                if skip(a, b) {
                    let separation = (32. / skips.div_ceil(2) as f32).min(12.);
                    let inset = 9. + (cross / 2) as f32 * separation;
                    let lane = if cross.is_multiple_of(2) {
                        inset
                    } else {
                        axis((self.width, self.height)).1 - inset
                    };
                    cross += 1;
                    let x = out + gap * 0.21 + spread(true, gap * 0.18);
                    let ex = tx - gap * 0.21 + spread(false, gap * 0.18);
                    vec![start, (x, y), (x, lane), (ex, lane), (ex, ey), end]
                } else if (y - ey).abs() < 0.5 {
                    vec![start, end]
                } else {
                    let x = out + gap / 2. + spread(true, (gap / 3.).max(1.));
                    vec![start, (x, y), (x, ey), end]
                }
            };
            if self.vertical {
                for p in &mut points {
                    *p = axis(*p);
                }
            }
            wires.push(Wire {
                from: a.index,
                to: b.index,
                points,
            });
        }
        wires
    }
}

pub(super) fn links(
    layout: &Layout,
    rows: &[Row],
    root: Id,
    selected: Id,
    z: f32,
    cx: &mut Context<Workbench>,
) -> Div {
    let mut lines = Vec::new();
    let mut hits = div().absolute().size_full();
    for (i, wire) in layout.routes(rows, root).into_iter().enumerate() {
        let (from, to) = (&rows[wire.from].item, &rows[wire.to].item);
        let active = from.id == selected || to.id == selected;
        let text = format!("{} 完成后 → {}", from.title, to.title);
        if let Some(segment) = wire.points.windows(2).max_by(|a, b| {
            let len = |s: &[graph_paper::Vertex]| (s[0].0 - s[1].0).hypot(s[0].1 - s[1].1);
            len(a).total_cmp(&len(b))
        }) {
            let (a, b) = (segment[0], segment[1]);
            hits = hits.child(
                div()
                    .id(("dependency-wire", i))
                    .absolute()
                    .left(px(a.0.min(b.0) * z - 4.))
                    .top(px(a.1.min(b.1) * z - 4.))
                    .w(px((a.0 - b.0).abs() * z + 8.))
                    .h(px((a.1 - b.1).abs() * z + 8.))
                    .cursor_pointer()
                    .aria_label(text.clone())
                    .tooltip({
                        let text = text.clone();
                        move |w, cx| calendar::hover_note(&text).build(w, cx)
                    })
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.notice = Some(text.clone());
                        cx.notify();
                    })),
            );
        }
        lines.push((active, wire.points));
    }
    lines.sort_by_key(|l| l.0);
    div()
        .absolute()
        .size_full()
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    for (active, line) in lines {
                        graph_paper::paint_arrow(bounds.origin, &line, false, active, z, window);
                    }
                },
            )
            .absolute()
            .size_full(),
        )
        .child(hits)
}

// Keep the list independent of the bounded drawing. It must be possible
// to reach the ninth prerequisite or twenty-fifth isolated item with a key.
#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
enum Relation {
    Origin,
    Before,
    After,
    Other,
}

fn relations(rows: &[Row], origin: Id) -> impl Iterator<Item = (usize, Relation)> {
    let base = rows.iter().find(|r| !r.item.inbox && r.item.id == origin);
    let before: HashSet<_> = base
        .into_iter()
        .flat_map(|row| &row.requires)
        .copied()
        .collect();
    let after: HashSet<_> = base
        .into_iter()
        .flat_map(|row| &row.dependents)
        .copied()
        .collect();
    rows.iter()
        .enumerate()
        .filter(|(_, r)| !r.item.inbox)
        .map(move |(i, r)| {
            let id = r.item.id;
            let relation = if id == origin {
                Relation::Origin
            } else if before.contains(&id) {
                Relation::Before
            } else if after.contains(&id) {
                Relation::After
            } else {
                Relation::Other
            };
            (i, relation)
        })
}

// Counts and list order share the same authorized rows. Include the origin
// exactly once, even if a prerequisite is outside this scope or repeated.
pub(super) fn relation_counts(rows: &[Row], origin: Id) -> (usize, usize) {
    relations(rows, origin).fold((0, 0), |(direct, total), (_, kind)| {
        (direct + usize::from(kind != Relation::Other), total + 1)
    })
}

pub(super) fn listing(rows: &[Row], origin: Id) -> Vec<(usize, &'static str)> {
    let mut items: Vec<_> = relations(rows, origin).collect();
    items.sort_by_key(|(i, kind)| (*kind, order(&rows[*i])));
    items
        .into_iter()
        .map(|(i, kind)| {
            (
                i,
                match kind {
                    Relation::Origin => "起点",
                    Relation::Before => "前置",
                    Relation::After => "后续",
                    Relation::Other => "其他",
                },
            )
        })
        .collect()
}

fn nearest<'a>(nodes: &'a [Node], at: &Node, key: &str) -> Option<&'a Node> {
    nodes
        .iter()
        .filter_map(|node| {
            let (dx, dy) = (node.x - at.x, node.y - at.y);
            let (ahead, side) = match key {
                "left" => (-dx, dy),
                "right" => (dx, dy),
                "up" => (-dy, dx),
                _ => (dy, dx),
            };
            (ahead > 0.5).then_some((node, ahead + side.abs() * 2.))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|v| v.0)
}

impl Workbench {
    pub(super) fn graph_focus(&self) -> Option<&Row> {
        let mut visible = self.shown.view.rows.iter().filter(|r| !r.item.inbox);
        self.selected()
            .filter(|r| !r.item.inbox)
            .or_else(|| {
                visible
                    .clone()
                    .find(|r| !r.requires.is_empty() || !r.dependents.is_empty())
            })
            .or_else(|| visible.next())
    }

    pub(super) fn graph_base(&self) -> Option<&Row> {
        let focus = self.graph_focus()?;
        let root = self.nav.canvas.root(focus.item.id);
        Some(
            self.shown
                .view
                .rows
                .iter()
                .find(|r| !r.item.inbox && r.item.id == root)
                .unwrap_or(focus),
        )
    }

    pub(super) fn choose_graph_work(
        &mut self,
        root: Id,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some() || self.sending {
            return;
        }
        self.follow(id, w, cx);
        if self.shown.focus == Some(id) {
            self.nav.canvas.pin(root, id);
        }
    }

    pub(super) fn show_work_list(&mut self, list: bool, cx: &mut Context<Self>) {
        if self.sending || self.form.is_some() {
            return;
        }
        if self.shown.focus.is_none()
            && let Some(row) = self.graph_focus()
        {
            self.select(row.item.id, cx);
        }
        self.nav.canvas.set_list(list);
        self.completing = None;
        cx.notify();
    }

    pub(super) fn graph_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.nav.mode != Mode::Graph || self.page != Page::Board || self.nav.multi {
            return false;
        }
        let width = self.panes(f32::from(w.viewport_size().width)).paper_width();
        let list = self.nav.canvas.list(width);
        if key == "i" {
            self.show_work_list(!list, cx);
            return true;
        }
        if key == "enter" && self.graph_focus().is_some() {
            self.nav.canvas.recenter();
            self.show_work_list(false, cx);
            return true;
        }
        let key = match key {
            "k" => "up",
            "j" => "down",
            "left" | "right" | "up" | "down" => key,
            _ => return false,
        };
        let Some(root) = self.graph_base() else {
            return true;
        };
        let origin = root.item.id;
        let selected = self.graph_focus().map_or(origin, |r| r.item.id);
        let rows = &self.shown.view.rows;
        let size = self.nav.graph_viewport.bounds().size;
        let height = if f32::from(size.height) > 0. {
            f32::from(size.height)
        } else {
            f32::from(w.viewport_size().height) - 120.
        };
        let frame = self.graph_drawing(root, selected, width, height);
        if list {
            if matches!(key, "left" | "right") {
                self.jump_related(key == "left", w, cx);
                return true;
            }
            let order = self.graph_entries(&frame, origin);
            let step = if key == "up" { -1 } else { 1 };
            let index = order
                .iter()
                .position(|&(i, _)| rows[i].item.id == selected)
                .map_or(0, |i| {
                    i.saturating_add_signed(step)
                        .min(order.len().saturating_sub(1))
                });
            if let Some(&(i, _)) = order.get(index) {
                self.choose_graph_work(origin, rows[i].item.id, w, cx);
                self.nav
                    .graph_list
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
        } else {
            let nodes = &frame.layout.nodes;
            if let Some(at) = nodes.iter().find(|n| rows[n.index].item.id == selected)
                && let Some(node) = nearest(nodes, at, key)
            {
                self.choose_graph_work(origin, rows[node.index].item.id, w, cx);
            }
        }
        true
    }
    pub(super) fn graph_list(
        &self,
        origin: Id,
        entries: Vec<(usize, &'static str)>,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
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
                            .w_full()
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
                                    mono(agenda::short_code(id))
                                        .id(format!("graph-code-{id}"))
                                        .text_color(rgb(colors().muted))
                                        .tooltip(move |w, cx| {
                                            calendar::hover_note(&id.to_string()).build(w, cx)
                                        }),
                                );
                        }
                        Some(
                            line.on_click(cx.listener(move |a, _, w, cx| {
                                if a.shown.view.rows.iter().any(|r| r.item.id == id)
                                    && !a.sending
                                    && a.form.is_none()
                                {
                                    a.choose_graph_work(origin, id, w, cx);
                                }
                            }))
                            .into_any_element(),
                        )
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.nav.graph_list)
        .w_full()
        .flex_1();
        column().w_full().flex_1().min_h_0().child(list).child(
            caption("↑ ↓ 选择    Enter 设为中心    I 切换视图")
                .px_4()
                .pt_2()
                .pb_2(),
        )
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
    fn graph_counts_are_stable_for_hidden_inbox_and_remote_prerequisites() {
        let mut rows = fixture(7, &[(0, 1), (1, 2), (1, 3), (1, 4), (4, 5), (1, 6)]);
        rows[6].item.inbox = true;
        rows[1]
            .requires
            .extend([Id::from_u128(1), Id::from_u128(999)]);
        let origin = rows[1].item.id;
        assert_eq!(relation_counts(&rows, origin), (5, 6));
        let items = listing(&rows, origin);
        assert_eq!(
            items.iter().map(|(_, label)| *label).collect::<Vec<_>>(),
            ["起点", "前置", "后续", "后续", "后续", "其他"]
        );
        assert_eq!(relation_counts(&rows, Id::nil()), (0, 6));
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
        assert!(layout.nodes[2].y > layout.nodes[0].y + layout.card_h);
    }

    #[test]
    fn high_fan_in_is_bounded_without_dropping_focus() {
        let rows = fixture(101, &(0..100).map(|i| (i, 100)).collect::<Vec<_>>());
        let view = layers(&rows, &rows[100], 1148.);
        assert!(view.local);
        assert_eq!(view.levels[0].len(), 4);
        assert_eq!(view.levels[1], vec![100]);
    }
    fn assert_separate(layout: &Layout, wires: &[Wire]) {
        for (i, wire) in wires.iter().enumerate() {
            for segment in wire.points.windows(2) {
                let (a, b) = (segment[0], segment[1]);
                for n in &layout.nodes {
                    let center = (n.x + layout.card / 2., n.y + layout.card_h / 2.);
                    assert!(
                        !graph_paper::cuts(
                            a,
                            b,
                            center,
                            (layout.card / 2. - 0.05, layout.card_h / 2. - 0.05)
                        ),
                        "{} -> {} passes through card {} at {:?} ",
                        wire.from,
                        wire.to,
                        n.index,
                        segment
                    );
                }
                for other in &wires[..i] {
                    for segment in other.points.windows(2) {
                        let (c, d) = (segment[0], segment[1]);
                        let overlap = |p: f32, q: f32, r: f32, s: f32| {
                            p.max(q).min(r.max(s)) - p.min(q).max(r.min(s))
                        };
                        if a.0 == b.0 && c.0 == a.0 && c.0 == d.0 {
                            assert!(overlap(a.1, b.1, c.1, d.1) < 0.01, "vertical overlap");
                        }
                        if a.1 == b.1 && c.1 == a.1 && c.1 == d.1 {
                            assert!(overlap(a.0, b.0, c.0, d.0) < 0.01, "horizontal overlap");
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn four_works_five_links_no_shared_rails_or_false_endpoints() {
        let pairs = [(0, 1), (1, 2), (2, 3), (0, 2), (1, 3)];
        let rows = fixture(4, &pairs);
        for width in [839., 1148.] {
            let layout = Layout::new(&rows, &rows[0], width);
            let wires = layout.routes(&rows, rows[0].item.id);
            assert_eq!(wires.len(), 5);
            assert_eq!(
                wires.iter().filter(|line| line.points.len() == 2).count(),
                3
            );
            assert_eq!(
                wires.iter().map(|w| (w.from, w.to)).collect::<HashSet<_>>(),
                HashSet::from(pairs)
            );
            assert_separate(&layout, &wires);
        }
    }
    #[test]
    fn three_successors_are_not_dropped_at_minimum_window_width() {
        let rows = fixture(6, &[(0, 1), (1, 2), (1, 3), (1, 4), (4, 5)]);
        let layout = Layout::new(&rows, &rows[1], 431.);
        assert_eq!(layout.nodes.len(), 5);
        assert!(layout.width <= 431. && layout.height <= 220.);
        let wires = layout.routes(&rows, rows[1].item.id);
        assert_eq!(wires.len(), 4);
        assert_separate(&layout, &wires);
        let ring = Layout::direct(&rows, &rows[1], 839., 724.).unwrap();
        let origin = &ring.nodes[0];
        for (key, index) in [("up", 0), ("right", 2), ("down", 3), ("left", 4)] {
            assert_eq!(nearest(&ring.nodes, origin, key).unwrap().index, index);
        }
    }

    // Exhaust all forward edge subsets for a five-node topological order.
    // This includes the offset fork 0→2, 0→3, 1→2 whose incoming and
    // outgoing stubs used to meet in the middle of the same gutter.
    #[test]
    fn small_dags_do_not_share_tracks_or_intersect_cards() {
        let pairs = (0..5)
            .flat_map(|a| (a + 1..5).map(move |b| (a, b)))
            .collect::<Vec<_>>();
        for mask in 1_usize..(1 << pairs.len()) {
            let selected = pairs
                .iter()
                .enumerate()
                .filter_map(|(n, &p)| ((mask & (1 << n)) != 0).then_some(p))
                .collect::<Vec<_>>();
            let rows = fixture(5, &selected);
            for width in [431., 839., 1148.] {
                let root = &rows[0];
                let layout = Layout::new(&rows, root, width);
                let links = layout.routes(&rows, root.item.id);
                assert_separate(&layout, &links);
            }
        }
    }
}
