//! One relationship panel, one layout and one camera. Collection outlines and
//! trial dates only change the paint on authorized work, never the graph.
use super::*;
pub(super) mod camera;
use camera::Frame;
use chrono::NaiveDate;
use graph::{HEIGHT, Layout, Node};
use mcbtodo_client::model::workspace::Member;
use scopes::{boundary::outlines, sets::reachable};
use std::collections::{BTreeMap, HashSet};

const MARKS: [&str; 3] = ["▲", "■", "◆"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Home(Id),
    Today,
    Collection(Id),
}

#[derive(Clone, Default, PartialEq)]
pub(in crate::desk) struct Lens {
    pub(in crate::desk) camera: camera::Camera,
    pub(in crate::desk) list_origin: Option<Id>,
    overlay: bool,
    pair: Vec<Group>,
    operation: usize,
    references: bool,
    // Record the work revision so an edit invalidates an old trial.
    trial: Option<(Id, u64, NaiveDate)>,
}

impl Lens {
    pub(in crate::desk) fn forget_trial(&mut self) {
        self.trial = None;
    }

    fn references_changed(&mut self) {
        self.references = !self.references;
        self.forget_trial();
    }

    fn trial_for(&self, row: &Row, day: NaiveDate) -> bool {
        self.overlay
            && row.item.status.is_active()
            && self.trial == Some((row.item.id, row.item.rev, day))
    }
    pub(in crate::desk) fn clear(&mut self) -> bool {
        if self.list_origin.take().is_some() {
            return true;
        }
        if !self.overlay {
            return false;
        }
        if self.pair.is_empty() {
            if self.trial.take().is_none() {
                self.overlay = false;
            }
            return true;
        }
        self.pair.clear();
        self.references = false;
        self.operation = 0;
        true
    }
    fn toggle(&mut self, key: Group) {
        if self.pair.contains(&key) {
            self.pair.retain(|&g| g != key);
        } else {
            if self.pair.len() == 2 {
                self.pair.remove(0);
            }
            self.pair.push(key);
        }
        self.references = false;
        self.operation = 0;
        self.overlay = true;
    }
    fn accepts(&self, id: Id, groups: &Groups) -> bool {
        if !self.overlay {
            return true;
        }
        let has = |key| groups.get(key).is_some_and(|s| s.contains(&id));
        match &self.pair[..] {
            [a, b] => match self.operation {
                1 => has(a) || has(b),
                2 => has(a) && !has(b),
                3 => has(b) && !has(a),
                _ => has(a) && has(b),
            },
            [a] => has(a),
            _ => true,
        }
    }
}

impl Layout {
    fn masks(&self, rows: &[Row], groups: &Groups, painted: &[Group]) -> Vec<u8> {
        // Joins are centred between inputs on both horizontal and vertical
        // graphs. Use half cells along both axes to avoid cutting through a card.
        let [cw, ch] = self.cell;
        let stride = self.columns * 2;
        let mut bits = vec![0; stride * 2 * (self.height / ch).round() as usize];
        for n in &self.nodes {
            let x = ((n.x - (cw - self.card) / 2.) * 2. / cw).round() as usize;
            let y = ((n.y - (ch - HEIGHT) / 2.) * 2. / ch).round() as usize;
            let i = y * stride + x;
            for (j, key) in painted.iter().enumerate() {
                if groups[key].contains(&rows[n.index].item.id) {
                    for cell in [i, i + 1, i + stride, i + stride + 1] {
                        bits[cell] |= 1 << j;
                    }
                }
            }
        }
        bits
    }
}

type Groups = BTreeMap<Group, HashSet<Id>>;

fn groups<'a>(
    visible: impl Iterator<Item = &'a Row>,
    members: &[Member],
    lens: &Lens,
    day: NaiveDate,
) -> Groups {
    let mut groups = Groups::from([(Group::Today, HashSet::new())]);
    let mut ids = HashSet::new();
    for row in visible {
        let item = &row.item;
        ids.insert(item.id);
        groups
            .entry(Group::Home(item.home))
            .or_default()
            .insert(item.id);
        if row.today || lens.trial_for(row, day) {
            groups.entry(Group::Today).or_default().insert(item.id);
        }
    }
    for m in members {
        if ids.contains(&m.item) {
            groups
                .entry(Group::Collection(m.scope))
                .or_default()
                .insert(m.item);
        }
    }
    // A collection with no direct work can still reference a visible
    // collection. Only offer it if a path actually leads to these cards.
    let mut parents = HashMap::<_, Vec<_>>::new();
    for m in members {
        parents.entry(m.item).or_default().push(m.scope);
    }
    let mut next: Vec<_> = groups
        .keys()
        .filter_map(|g| match g {
            Group::Collection(id) => Some(*id),
            _ => None,
        })
        .collect();
    while let Some(id) = next.pop() {
        for p in parents.remove(&id).into_iter().flatten() {
            if let std::collections::btree_map::Entry::Vacant(e) =
                groups.entry(Group::Collection(p))
            {
                e.insert(HashSet::new());
                next.push(p);
            }
        }
    }
    if lens.references {
        for &key in &lens.pair {
            if let Group::Collection(scope) = key
                && let Some(group) = groups.get_mut(&key)
            {
                group.extend(
                    reachable(scope, members)
                        .into_iter()
                        .filter(|i| ids.contains(i)),
                );
            }
        }
    }
    groups
}

impl Group {
    fn name(self, desk: &Desk) -> String {
        match self {
            Group::Home(id) => format!("归属 · {}", agenda::scope_name(desk, id)),
            Group::Today => "当日待办".into(),
            Group::Collection(id) => format!("收录 · {}", agenda::scope_name(desk, id)),
        }
    }
    fn hint(self, desk: &Desk) -> String {
        match self {
            Group::Home(id) => format!("归属在 {}", scope_caption(desk, id)),
            Group::Today => format!("{} 有时段或截止的未完成工作", desk.view.date),
            Group::Collection(id) => {
                format!("{} 收录的工作，可沿引用展开", scope_caption(desk, id))
            }
        }
    }
}

fn group_order(groups: &Groups, lens: &Lens, visible: usize) -> (Vec<Group>, Vec<Group>) {
    // Give overlapping regions priority over identical whole-flow outlines.
    // The legend still lists all collections. Clicking one pins it.
    let mut keys = groups.keys().copied().collect::<Vec<_>>();
    keys.sort_by_key(|key| {
        let count = groups[key].len();
        (
            count == 0 || count == visible,
            match key {
                Group::Collection(_) => 0,
                Group::Today => 1,
                Group::Home(_) => 2,
            },
            std::cmp::Reverse(count),
        )
    });
    let mut painted = Vec::new();
    for &key in lens.pair.iter().chain(&keys) {
        if painted.len() == 3 {
            break;
        }
        let set = &groups[&key];
        if set.is_empty() || painted.iter().any(|g| groups[g] == *set) {
            continue;
        }
        if set.len() == visible && !painted.is_empty() && !lens.pair.contains(&key) {
            continue;
        }
        painted.push(key);
    }
    painted.sort_by_key(|g| keys.iter().position(|k| k == g));
    (keys, painted)
}

struct Drawing {
    layout: Layout,
    groups: Groups,
    lens: Lens,
    painted: Vec<Group>,
    frame: Frame,
}

impl Drawing {
    fn ink(&self, rank: usize) -> u32 {
        if self.painted.get(rank) == Some(&Group::Today) {
            return colors().amber;
        }
        let non_date = self
            .painted
            .iter()
            .take(rank)
            .filter(|g| **g != Group::Today)
            .count();
        [colors().violet, colors().info, colors().jade][non_date]
    }
}

impl Workbench {
    fn canvas_change(&mut self, edit: impl FnOnce(&mut Lens), cx: &mut Context<Self>) {
        if self.sending || self.form.is_some() {
            return;
        }
        self.remember();
        edit(&mut self.nav.canvas);
        cx.notify();
    }

    pub(super) fn graph(
        &self,
        width: f32,
        height: f32,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = &self.shown.view.rows;
        let Some(focus) = self.selected().or_else(|| {
            rows.iter()
                .find(|r| !r.requires.is_empty() || !r.dependents.is_empty())
                .or_else(|| rows.first())
        }) else {
            let mut blank = column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(icon(Icon::Graph, colors().muted))
                .child(title("还没有可展示的工作"))
                .child(caption("在此范围创建工作，或收录已有工作。"));
            if self.page == Page::Board && self.shown.can_write_work() {
                blank = blank.child(
                    primary_button("canvas-add", "新建工作")
                        .on_click(cx.listener(|app, _, w, cx| app.new_work(w, cx))),
                );
            }
            return column()
                .flex_1()
                .child(self.toolbar(width, None, cx))
                .child(blank);
        };
        let mut lens = self.nav.canvas.clone();
        let direct = if lens.overlay || lens.list_origin.is_some() {
            None
        } else {
            Layout::direct(rows, focus, width, height - PAGE_BAR - 2.)
        };
        let layout = direct.unwrap_or_else(|| Layout::new(rows, focus, width));
        let frame = Frame::new(self, &layout, focus.item.id);
        let (groups, keys, painted) = if lens.overlay {
            let members = self
                .room
                .visible_env(&self.shown)
                .map_or(&[][..], |env| env.members.as_slice());
            let visible = layout.nodes.iter().map(|n| &rows[n.index]);
            let groups = groups(visible, members, &lens, self.shown.view.date);
            lens.pair.retain(|g| groups.contains_key(g));
            let (keys, painted) = group_order(&groups, &lens, layout.nodes.len());
            (groups, keys, painted)
        } else {
            (Groups::new(), vec![], vec![])
        };
        let view = Drawing {
            frame,
            layout,
            groups,
            lens,
            painted,
        };
        let layout = &view.layout;
        let controls = self.graph_controls(&view, focus, width, cx);
        let panel =
            column()
                .flex_1()
                .overflow_hidden()
                .child(self.toolbar(width, Some(controls), cx));
        if let Some(origin) = view.lens.list_origin {
            return panel.child(self.graph_list(origin, width, cx));
        }
        let mut plane = div()
            .relative()
            .w(px(layout.width * frame.scale()))
            .h(px(layout.height * frame.scale()));
        if view.lens.overlay {
            plane = plane.child(self.collection_regions(&view, cx));
        }
        if let Some(incoming) = layout.ring_incoming {
            let count = layout.nodes.len() - 1;
            plane = plane
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(graph_paper::BOX_H * frame.scale()))
                        .child(graph_paper::connectors(
                            count,
                            incoming,
                            None,
                            frame.scale(),
                        )),
                )
                .child(
                    caption(format!("单击选择 · 双击打开 · {} 个对象", count + 1))
                        .absolute()
                        .top(px((graph_paper::BOX_H + 8.) * frame.scale()))
                        .left(px(4.))
                        .text_size(px(11.)),
                );
        } else {
            plane = plane.child(graph::links(layout, rows, focus.item.id, frame.scale()));
        }
        for n in &layout.nodes {
            plane = plane.child(self.graph_card(&view, n, cx));
        }
        // The paper belongs to the viewport. Only the contents pan and zoom.
        let panel = panel.child(
            column()
                .relative()
                .flex_1()
                .overflow_hidden()
                .group("dependency-canvas")
                .child(graph_paper::dots())
                .child(frame.viewport(self, plane, cx))
                .child(
                    frame
                        .controls(cx)
                        .absolute()
                        .bottom(px(12.))
                        .right(px(50.))
                        .invisible()
                        .occlude()
                        .group_hover("dependency-canvas", |v| v.visible())
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(colors().rule))
                        .bg(rgb(colors().panel)),
                ),
        );
        if view.lens.overlay {
            let (tags, actions) = self.collection_legend(&view, &keys, cx);
            panel.child(
                column()
                    .flex_none()
                    .h(px(80.))
                    .justify_center()
                    .border_t_1()
                    .border_color(rgb(colors().rule))
                    .child(tags)
                    .children(actions),
            )
        } else if !inspector_visible
            && height >= 485.
            && self.page == Page::Board
            && !self.nav.multi
        {
            panel.child(self.graph_details(focus, width, cx))
        } else {
            panel
        }
    }

    fn graph_controls(
        &self,
        view: &Drawing,
        focus: &Row,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let layout = &view.layout;
        let lens = &view.lens;
        let visible = || layout.nodes.iter().map(|n| &self.shown.view.rows[n.index]);
        let trial = visible().find(|r| lens.trial_for(r, self.shown.view.date));
        let showing_list = lens.list_origin.is_some();
        let displayed = layout.nodes.len();
        let total = self
            .shown
            .view
            .rows
            .iter()
            .filter(|r| !r.item.inbox)
            .count();
        let omitted = total.saturating_sub(displayed);
        let compact = width < 760.;
        let tab = if compact { 38. } else { 44. };
        let direction = if layout.ring_incoming.is_some() {
            "中心为所选工作，箭头由前置工作指向后续工作"
        } else if layout.vertical {
            "前置 ↓ 后续"
        } else {
            "前置 → 后续"
        };
        let mut modes = chrome::segments().child(
            chrome::segment("依赖", !lens.overlay && !showing_list, tab)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(direction).build(w, cx)
                })
                .on_click(cx.listener(|a, _, _, cx| {
                    a.nav.canvas.list_origin = None;
                    a.nav.canvas.overlay = false;
                    a.nav.canvas.forget_trial();
                    cx.notify();
                })),
        );
        if self.page == Page::Board {
            modes = modes.child(
                chrome::segment("资料引用", false, tab + 24.)
                    .on_click(cx.listener(|a, _, w, cx| a.open_resource_map(w, cx))),
            );
        }
        modes = modes.child(
            chrome::segment("集合", lens.overlay && !showing_list, tab).on_click(cx.listener(
                |a, _, _, cx| {
                    a.canvas_change(
                        |lens| {
                            lens.overlay = lens.list_origin.take().is_some() || !lens.overlay;
                            if !lens.overlay {
                                lens.forget_trial();
                            }
                        },
                        cx,
                    )
                },
            )),
        );
        let list_tip = if showing_list {
            "收起列表 · I".to_owned()
        } else if omitted > 0 {
            format!("范围内全部可见工作 · 另有 {omitted} 项未在图中显示 · I")
        } else {
            "范围内全部可见工作 · I".to_owned()
        };
        modes = modes.child(
            chrome::segment("列表", showing_list, tab)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(list_tip.clone()).build(w, cx)
                })
                .on_click(cx.listener(|a, _, _, cx| a.toggle_graph_list(cx))),
        );
        // Scroll only the controls on small windows. The title and create
        // action remain anchored at the sides of the shared page bar.
        let slot = row().flex_1().min_w_0();
        let mut bar = row()
            .id("graph-controls")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap(px(if compact { 4. } else { 8. }))
            .child(div().flex_1())
            .child(modes);
        if showing_list {
            return slot.child(bar);
        }
        if width >= 930. {
            let mut label = if focus.outside_blockers.unwrap_or(0) > 0 {
                format!("此图 {displayed} 项 · 另有范围外前置")
            } else if layout.lone {
                format!("此图 {displayed} 项 · 独立工作")
            } else {
                let ids = visible().map(|r| r.item.id).collect::<HashSet<_>>();
                let edges: usize = visible()
                    .map(|r| {
                        r.requires
                            .iter()
                            .filter(|id| {
                                ids.contains(id)
                                    && (!layout.local
                                        || **id == focus.item.id
                                        || r.item.id == focus.item.id)
                            })
                            .count()
                    })
                    .sum();
                format!("此图 {displayed} 项 · {edges} 条依赖")
            };
            if omitted > 0 {
                label.push_str(&format!(" · 另 {omitted} 项"));
            }
            bar = bar.child(caption(label).text_size(px(11.)).truncate().min_w_0());
        }
        // A trial is always tied to the indicated card, never a different
        // unscheduled work item chosen on the user's behalf.
        if let Some(r) = trial.or_else(|| {
            self.selected()
                .filter(|r| r.item.status.is_active() && !r.item.inbox && !r.today)
        }) {
            let id = (r.item.id, r.item.rev, self.shown.view.date);
            let next = trial.is_none().then_some(id);
            let tip = format!(
                "仅预览「{}」进入 {} 待办 · {}。不改动日程或依赖",
                r.item.title, self.shown.view.date, self.shown.zone
            );
            bar = bar.child(
                control("graph-trial")
                    .h(px(29.))
                    .text_size(px(13.))
                    .text_color(rgb(if trial.is_some() {
                        colors().amber
                    } else {
                        colors().subtle
                    }))
                    .child(if trial.is_some() {
                        "撤销试排"
                    } else {
                        "试排当日"
                    })
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.canvas_change(
                            |lens| {
                                lens.trial = next;
                                lens.overlay = true;
                            },
                            cx,
                        )
                    })),
            );
        }
        if let Some(row) = trial
            && self.page == Page::Board
            && !self.nav.multi
            && self.shown.can_write_work()
        {
            let item = row.item.id;
            let seen = Observation::capture(&self.shown);
            bar = bar.child(
                control("graph-schedule")
                    .child("安排时段")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.sending
                            || app.form.is_some()
                            || app.offline.is_some()
                            || app.nav.multi
                            || app.shown.confirm
                            || seen != Observation::capture(&app.shown)
                            || !app.shown.view.rows.iter().any(|r| {
                                r.item.id == item
                                    && app.nav.canvas.trial_for(r, app.shown.view.date)
                            })
                        {
                            app.notice = Some("试排已失效，请重新选择工作。".into());
                            cx.notify();
                            return;
                        }
                        app.select(item, cx);
                        app.schedule_trial(w, cx);
                    })),
            );
        }
        slot.child(bar)
    }

    fn collection_regions(&self, view: &Drawing, cx: &mut Context<Self>) -> Div {
        let Drawing {
            layout,
            lens,
            painted,
            groups,
            frame,
        } = view;
        let z = frame.scale();
        let rows = &self.shown.view.rows;
        let masks = layout.masks(rows, groups, painted);
        let mut order = [0, 1, 2];
        order.sort_by_key(|&i| std::cmp::Reverse(painted.get(i).map_or(0, |k| groups[k].len())));
        let mut plane = div()
            .flex_none()
            .absolute()
            .w(px(layout.width * z))
            .h(px(layout.height * z));
        plane = plane.child(outlines(
            masks,
            layout.columns * 2,
            layout.cell[1] * z / 2.,
            z,
            order,
            std::array::from_fn(|i| view.ink(i)),
        ));
        // Place each label on a member cell, never over another label.
        let mut occupied = HashSet::new();
        for (rank, &j) in order.iter().enumerate() {
            let Some(&key) = painted.get(j) else { continue };
            let mut choices = layout
                .nodes
                .iter()
                .filter(|n| groups[&key].contains(&rows[n.index].item.id))
                .collect::<Vec<_>>();
            choices.sort_by_key(|n| (n.y as usize, n.x as usize));
            let Some(node) = choices.into_iter().find(|n| occupied.insert(n.index)) else {
                continue;
            };
            let short = key.name(&self.shown);
            let color = view.ink(j);
            let hint = key.hint(&self.shown);
            let current = lens.pair.clone();
            plane = plane.child(
                control(("canvas-label", j))
                    .absolute()
                    .left(px((node.x + 4.) * z))
                    .top(px((node.y - (layout.cell[1] - HEIGHT) / 2.
                        + 9. * rank as f32
                        - 9.)
                        * z))
                    .h(px(26. * z))
                    .px(px(8. * z))
                    .gap(px(6. * z))
                    .line_height(px(17. * z))
                    .max_w(px((layout.card - 8.) * z))
                    .border_1()
                    .border_color(rgb(color))
                    .bg(rgb(colors().panel))
                    .text_color(rgb(color))
                    .text_size(px(12. * z))
                    .child(MARKS[j])
                    .child(
                        div()
                            .truncate()
                            .child(format!("{short}  {}", groups[&key].len())),
                    )
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.canvas_change(
                            |s| {
                                s.pair = current.clone();
                                s.toggle(key)
                            },
                            cx,
                        )
                    })),
            );
        }
        plane
    }

    fn graph_card(&self, view: &Drawing, n: &Node, cx: &mut Context<Self>) -> Stateful<Div> {
        let Drawing {
            layout,
            lens,
            painted,
            groups,
            frame,
        } = view;
        let z = frame.scale();
        let rows = &self.shown.view.rows;
        let r = &rows[n.index];
        let id = r.item.id;
        let selected = Some(id) == self.shown.focus;
        let marked = self.nav.marked.iter().position(|&v| v == id);
        let hit = lens.accepts(id, groups);
        let c = colors();
        let (status, _) = inspect::status(r);
        let active = r.item.status.is_active();
        let mut head = row()
            .min_w_0()
            .gap(px(2. * z))
            .child(icons::icon_at(Icon::Calendar, c.text, 16. * z))
            .child(
                caption(status)
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_right()
                    .text_size(px(11. * z))
                    .text_color(rgb(if active { c.muted } else { c.positive })),
            );
        if let Some(i) = marked {
            head = head.child(
                mono(format!("{}", i + 1))
                    .text_size(px(11. * z))
                    .text_color(rgb(c.violet)),
            );
        } else if lens.overlay {
            for (i, g) in painted.iter().enumerate() {
                if groups[g].contains(&id) {
                    head = head.child(
                        caption(MARKS[i])
                            .text_color(rgb(view.ink(i)))
                            .text_size(px(10. * z)),
                    );
                }
            }
        }
        let trial_here = lens.trial_for(r, self.shown.view.date);
        let time = if trial_here {
            "当日 · 试排".into()
        } else if let Some(block) = r.item.block {
            let day = block.start.with_timezone(&self.shown.zone);
            if layout.card >= 162. {
                format!(
                    "{}  {}",
                    day.format("%m-%d"),
                    agenda::time_label(&self.shown, block)
                )
            } else {
                day.format("%m-%d %R").to_string()
            }
        } else if let Some(day) = r.item.due {
            format!("{} 截止", day.format("%m-%d"))
        } else {
            "未排期".into()
        };
        let border = if trial_here {
            c.amber
        } else if selected {
            c.text
        } else if marked.is_some() {
            c.violet
        } else if lens.overlay && hit && !lens.pair.is_empty() {
            c.info
        } else {
            c.border
        };
        let tip = format!("{}  ·  {status}  ·  {time}", r.item.title);
        column()
            .id(format!("graph-node-{id}"))
            .absolute()
            .left(px(n.x * z))
            .top(px(n.y * z))
            .w(px(layout.card * z))
            .h(px(HEIGHT * z))
            .px(px(11. * z))
            .line_height(px(18. * z))
            .overflow_hidden()
            .justify_center()
            .gap(px(6. * z))
            .rounded(px(8. * z))
            .border(px(if selected { 1.5 * z } else { z }))
            .border_color(rgb(border))
            .bg(rgb(if selected { c.soft } else { c.card }))
            .shadow(graph_paper::node_shadow(z))
            .opacity(if hit || selected || marked.is_some() {
                1.
            } else {
                0.52
            })
            .cursor_pointer()
            .hover(move |s| {
                s.bg(rgb(c.hover)).border_color(rgb(if border == c.border {
                    c.muted
                } else {
                    border
                }))
            })
            .aria_label(tip.clone())
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
            })
            .child(head)
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12. * z))
                    .line_height(px(19. * z))
                    .text_color(rgb(c.text))
                    .child(r.item.title.clone()),
            )
            .child(
                caption(time)
                    .truncate()
                    .text_size(px(11. * z))
                    .text_color(rgb(
                        if trial_here || lens.overlay && r.item.block.is_none() && active {
                            c.amber
                        } else {
                            c.muted
                        },
                    )),
            )
            .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                if app.form.is_some() || app.sending {
                    return;
                }
                if active
                    && app.page == Page::Board
                    && app.shown.can_write_work()
                    && (app.nav.multi || e.modifiers().control)
                {
                    if !app.nav.multi {
                        app.toggle_selection(cx);
                        if app.nav.marked.contains(&id) {
                            return;
                        }
                    }
                    app.mark(id, cx);
                } else if e.click_count() == 2 {
                    app.inspect_visible_work(id, w, cx);
                } else {
                    app.follow(id, w, cx);
                }
            }))
    }

    fn collection_legend(
        &self,
        view: &Drawing,
        keys: &[Group],
        cx: &mut Context<Self>,
    ) -> (Stateful<Div>, Option<Stateful<Div>>) {
        let Drawing {
            layout,
            lens,
            painted,
            groups,
            ..
        } = view;
        let visible = || layout.nodes.iter().map(|n| &self.shown.view.rows[n.index]);
        let mut tags = row()
            .id("canvas-legend")
            .mx(px(48.))
            .h(px(39.))
            .px_3()
            .flex_none()
            .overflow_x_scroll();
        for (i, &key) in keys.iter().enumerate() {
            let rank = painted.iter().position(|&k| k == key);
            let tone = rank.map_or(colors().muted, |j| view.ink(j));
            let mut tag = control(("canvas-group", i))
                .max_w(px(202.))
                .text_size(px(13.))
                .text_color(rgb(tone));
            if let Some(k) = lens.pair.iter().position(|&g| g == key) {
                tag = tag
                    .bg(rgb(tone))
                    .text_color(rgb(colors().bg))
                    .child(if k == 0 { "A" } else { "B" });
            } else if let Some(j) = rank {
                tag = tag.child(MARKS[j]);
            }
            let hint = key.hint(&self.shown);
            let current = lens.pair.clone();
            tags = tags.child(
                tag.child(div().truncate().child(key.name(&self.shown)))
                    .child(mono(groups[&key].len().to_string()))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.canvas_change(
                            |s| {
                                s.pair = current.clone();
                                s.toggle(key);
                            },
                            cx,
                        )
                    })),
            );
        }
        let mut bottom = row()
            .id("canvas-results")
            .mx(px(48.))
            .min_w_0()
            .h(px(39.))
            .flex_none()
            .bg(rgb(colors().panel))
            .border_t_1()
            .border_color(rgb(colors().rule))
            .px_3()
            .overflow_x_scroll();
        if lens.pair.len() == 2 {
            for (i, name) in ["交集", "并集", "A − B", "B − A"].into_iter().enumerate() {
                let mut b = control(("canvas-op", i)).child(name);
                if i == lens.operation {
                    b = b.bg(rgb(colors().select)).text_color(rgb(colors().info))
                }
                bottom =
                    bottom.child(b.on_click(cx.listener(move |app, _, _, cx| {
                        app.canvas_change(|s| s.operation = i, cx)
                    })));
            }
        }
        if lens.pair.iter().any(|g| matches!(g, Group::Collection(_))) {
            bottom =
                bottom.child(
                    outline("canvas-reference")
                        .child(if lens.references {
                            "仅直接收录"
                        } else {
                            "沿引用展开"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.canvas_change(Lens::references_changed, cx)
                        })),
                );
        }
        if lens.pair.is_empty() {
            if !visible().any(|r| lens.trial_for(r, self.shown.view.date)) {
                return (tags, None);
            }
            let after = groups.get(&Group::Today).map_or(0, HashSet::len);
            let hint = format!(
                "{} · {}  此图当日 {} → {after} 项 · 仅试排",
                self.shown.view.date,
                self.shown.zone,
                after.saturating_sub(1)
            );
            bottom = bottom.child(caption(hint));
        } else {
            let matched = visible()
                .filter(|r| lens.accepts(r.item.id, groups))
                .count();
            bottom = bottom
                .child(caption(format!("图中 {matched} 项")).text_color(rgb(colors().jade)))
                .child(
                    control("canvas-clear")
                        .child(icon(Icon::Close, colors().muted))
                        .child("清除")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.canvas_change(
                                |s| {
                                    s.clear();
                                },
                                cx,
                            )
                        })),
                );
        }

        (tags, Some(bottom))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use graph::tests::fixture;

    #[test]
    fn hiding_collections_restores_the_unfiltered_graph_and_keeps_the_camera() {
        let day = NaiveDate::default();
        let rows = fixture(2, &[(0, 1)]);
        let [a, b] = std::array::from_fn(|n| rows[n].item.id);
        let key = Group::Collection(Id::from_u128(42));
        let groups = Groups::from([(key, HashSet::from([a]))]);
        let mut lens = Lens::default();
        assert!(!lens.overlay && !lens.clear());
        lens.camera.scale = 1.5;
        lens.camera.pan = gpui_kit::point(px(20.), px(-50.));
        let camera = lens.camera;
        lens.toggle(key);
        lens.trial = Some((a, rows[0].item.rev, day));
        assert!(lens.trial_for(&rows[0], day));
        assert!(!lens.accepts(b, &groups));
        lens.overlay = false;
        assert!(lens.accepts(b, &Groups::new()));
        assert!(!lens.trial_for(&rows[0], day));
        lens.overlay = true;
        assert!(!lens.accepts(b, &groups));
        assert!(lens.clear() && lens.pair.is_empty());
        assert!(lens.clear() && lens.trial.is_none());
        assert!(lens.clear() && !lens.overlay);
        assert_eq!(lens.camera, camera);
    }

    #[test]
    fn a_centred_join_has_its_own_whole_region_in_both_orientations() {
        let rows = fixture(3, &[(0, 2), (1, 2)]);
        let groups = Groups::from([(Group::Today, HashSet::from([rows[2].item.id]))]);
        for (width, expected) in [(440., [9, 10, 13, 14]), (940., [6, 7, 10, 11])] {
            let layout = Layout::new(&rows, &rows[2], width);
            let cells = layout.masks(&rows, &groups, &[Group::Today]);
            let occupied = cells
                .iter()
                .enumerate()
                .filter_map(|(i, &mask)| (mask == 1).then_some(i))
                .collect::<Vec<_>>();
            assert_eq!(occupied, expected);
        }
    }

    #[test]
    fn one_card_per_work_and_trial_moves_only_the_day_boundary() {
        let day = NaiveDate::default();
        let mut rows = fixture(5, &[(0, 1), (0, 2), (1, 3), (2, 3)]);
        rows[1].today = true;
        let mut lens = Lens::default();
        let flow = Layout::new(&rows, &rows[3], 940.);
        let before = groups(rows[..4].iter(), &[], &lens, day);
        assert_eq!(flow.nodes.len(), 4);
        assert_eq!(
            flow.nodes
                .iter()
                .map(|n| n.index)
                .collect::<HashSet<_>>()
                .len(),
            4
        );
        let (_, keys) = group_order(&before, &lens, 4);
        let bits = flow.masks(&rows, &before, &keys);
        let item = rows[2].item.id;
        lens.overlay = true;
        lens.trial = Some((item, rows[2].item.rev, day));
        assert_eq!(
            groups(rows[..4].iter(), &[], &lens, day.succ_opt().unwrap()),
            before
        );
        let after = groups(rows[..4].iter(), &[], &lens, day);
        assert_eq!(after[&Group::Today].len(), 2);
        assert_eq!(
            flow.masks(&rows, &after, &keys)
                .iter()
                .zip(&bits)
                .filter(|(a, b)| a != b)
                .count(),
            4
        );
        assert!(!rows[2].today);
        assert!(!rows[3].ready);
        rows[2].item.rev += 1;
        assert_eq!(groups(rows[..4].iter(), &[], &lens, day), before);
        let shifted = Layout::new(&rows, &rows[1], 940.);
        let positions = |f: &Layout| {
            f.nodes
                .iter()
                .map(|n| (n.index, n.x, n.y))
                .collect::<Vec<_>>()
        };
        assert_eq!(positions(&flow), positions(&shifted));
    }

    #[test]
    fn a_reference_is_not_direct_membership_and_never_expands_the_visible_slice() {
        let mut rows = fixture(3, &[]);
        rows[0].today = true;
        let [a, b, hidden] = std::array::from_fn(|i| rows[i].item.id);
        let (package, checks) = (Id::from_u128(24), Id::from_u128(25));
        let edges = [
            (package, checks),
            (checks, package),
            (checks, a),
            (checks, hidden),
            (package, b),
        ]
        .map(|(scope, item)| Member { scope, item });
        let mut lens = Lens::default();
        lens.toggle(Group::Collection(package));
        lens.toggle(Group::Today);
        let direct = groups(rows[..2].iter(), &edges, &lens, NaiveDate::default());
        assert!(!lens.accepts(a, &direct));
        assert!(!lens.accepts(b, &direct));
        lens.references = true;
        let refs = groups(rows[..2].iter(), &edges, &lens, NaiveDate::default());
        assert!(lens.accepts(a, &refs));
        assert!(!lens.accepts(b, &refs));
        assert!(refs.values().all(|s| !s.contains(&hidden)));
        lens.operation = 2;
        assert!(!lens.accepts(a, &refs));
        assert!(lens.accepts(b, &refs));
        assert!(lens.clear());
        assert!(lens.clear());
        assert!(!lens.clear());
    }

    #[test]
    fn root_collection_stays_in_legend_while_partial_collections_get_the_outlines() {
        let home = Group::Home(Id::from_u128(20));
        let root = Group::Collection(Id::from_u128(21));
        let checks = Group::Collection(Id::from_u128(22));
        let bundle = Group::Collection(Id::from_u128(23));
        let members = |ids: &[u128]| ids.iter().copied().map(Id::from_u128).collect();
        let groups = Groups::from([
            (home, members(&[1, 2, 4, 5, 6])),
            (root, members(&[1, 2, 3, 4, 5, 6])),
            (checks, members(&[2, 3, 4])),
            (bundle, members(&[5, 6])),
            (Group::Today, members(&[1, 2, 3])),
        ]);
        let mut lens = Lens::default();
        let (legend, painted) = group_order(&groups, &lens, 6);
        assert!(legend.contains(&root));
        assert_eq!(painted, [checks, bundle, Group::Today]);
        lens.toggle(root);
        lens.toggle(home);
        let (_, painted) = group_order(&groups, &lens, 6);
        assert!(painted.contains(&root) && painted.contains(&home));
    }

    #[test]
    fn terminal_pair_stacks_without_reversing_any_arrows() {
        let rows = fixture(6, &[(0, 1), (0, 2), (1, 3), (2, 3), (3, 4), (4, 5)]);
        let flow = Layout::new(&rows, &rows[3], 850.);
        assert_eq!(flow.columns, 4);
        let n = &flow.nodes;
        assert_eq!(n.len(), 6);
        assert_eq!(n[4].x, n[5].x);
        assert!(n[4].y + HEIGHT < n[5].y);
        assert!(n[1].y < n[3].y && n[3].y < n[2].y);
        let joined = fixture(6, &[(0, 1), (0, 2), (1, 3), (2, 3), (3, 4), (4, 5), (2, 5)]);
        assert_eq!(Layout::new(&joined, &joined[3], 1120.).columns, 5);
    }

    #[test]
    fn focused_card_survives_bounded_high_degree_and_unconnected_views() {
        for edges in [vec![], (0..99).map(|i| (i, 99)).collect()] {
            let rows = fixture(100, &edges);
            for w in [320., 485., 800., 1210.] {
                let f = Layout::new(&rows, &rows[99], w);
                assert!(f.local && f.nodes.len() <= graph::ISOLATED_PAGE);
                assert!(f.nodes.iter().any(|n| n.index == 99));
                assert!(f.width <= w);
            }
        }
    }
}
