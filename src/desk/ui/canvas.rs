//! The tree overview is read-only. Local editing, collection outlines and
//! trial dates stay bound to the active SDK board.
use super::*;
pub(super) mod camera;
mod overview;
use camera::Frame;
use chrono::NaiveDate;
use graph::{Layout, Node};
use mcbtodo_client::model::workspace::Member;
use scopes::{
    boundary::outlines,
    sets::{Membership, reachable},
};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Analysis {
    Work,
    Documents,
    Sets,
}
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
    list: Option<bool>,
    map: overview::State,
    anchor: Option<(Id, Id)>,
    all: bool,
    overlay: bool,
    pair: Vec<Group>,
    operation: Membership,
    references: bool,
    // Record the work revision so an edit invalidates an old trial.
    trial: Option<(Id, u64, NaiveDate)>,
}

impl Lens {
    pub(super) fn root(&self, id: Id) -> Id {
        self.anchor
            .filter(|(_, target)| *target == id)
            .map_or(id, |(root, _)| root)
    }
    pub(super) fn pin(&mut self, root: Id, id: Id) {
        self.anchor = Some((root, id));
    }
    pub(super) fn list(&self, width: f32) -> bool {
        self.list.unwrap_or(width < 530. && !self.overview())
    }
    pub(super) fn set_list(&mut self, yes: bool) {
        self.list = Some(yes);
        if !yes && self.all {
            self.recenter();
        }
    }
    pub(in crate::desk) fn recenter(&mut self) {
        self.anchor = None;
        self.camera = Default::default();
        self.all = false;
    }
    pub(super) fn collection_filter(&self) -> Option<Id> {
        if !self.overlay {
            return None;
        }
        self.pair.iter().find_map(|g| match g {
            Group::Collection(id) => Some(*id),
            _ => None,
        })
    }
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
        if self.list == Some(true) {
            self.set_list(false);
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
        self.operation = Membership::Both;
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
        self.operation = Membership::Both;
        self.overlay = true;
    }
    fn accepts(&self, id: Id, groups: &Groups) -> bool {
        if !self.overlay {
            return true;
        }
        let has = |key| groups.get(key).is_some_and(|s| s.contains(&id));
        match &self.pair[..] {
            [a, b] => self.operation.matches(has(a), has(b)),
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
            let y = ((n.y - (ch - self.card_h) / 2.) * 2. / ch).round() as usize;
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

pub(super) struct Drawing {
    pub(super) layout: Layout,
    keys: Vec<Group>,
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

    pub(super) fn graph_drawing(
        &self,
        anchor: &Row,
        selection: Id,
        width: f32,
        body: f32,
    ) -> Drawing {
        let rows = &self.shown.view.rows;
        let mut lens = self.nav.canvas.clone();
        let layout = Layout::direct(rows, anchor, width, body)
            .unwrap_or_else(|| Layout::new(rows, anchor, width));
        let frame = Frame::new(self, &layout, selection);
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
        Drawing {
            frame,
            layout,
            groups,
            lens,
            keys,
            painted,
        }
    }

    pub(super) fn graph_entries(&self, view: &Drawing, origin: Id) -> Vec<(usize, &'static str)> {
        let rows = &self.shown.view.rows;
        let node_ids = view
            .layout
            .nodes
            .iter()
            .map(|node| node.index)
            .collect::<HashSet<_>>();
        graph::listing(rows, origin)
            .into_iter()
            .filter(|&(i, label)| {
                if view.lens.overlay && !view.lens.pair.is_empty() {
                    node_ids.contains(&i) && view.lens.accepts(rows[i].item.id, &view.groups)
                } else {
                    view.lens.all
                        || node_ids.contains(&i)
                        || label != "其他"
                        || view.layout.lone
                            && rows[i].requires.is_empty()
                            && rows[i].dependents.is_empty()
                }
            })
            .collect()
    }

    pub(super) fn graph(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        if self.nav.canvas.overview() {
            return self.scope_overview(width, height, cx);
        }
        let rows = &self.shown.view.rows;
        let Some(focus) = self.graph_focus() else {
            let controls = self.analysis_modes(Analysis::Work, width, cx).child(
                control("return-overview")
                    .child("全图")
                    .on_click(cx.listener(|a, _, _, cx| a.canvas_change(Lens::open_overview, cx))),
            );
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
                .child(self.toolbar(width, Some(controls), cx))
                .child(blank);
        };
        let anchor = self.graph_base().unwrap_or(focus);
        // Keep the destination switch and the primary work actions reachable
        // when the inspector or the local list takes a column.
        let split = width < 860.;
        let bars = if split { 2. } else { 1. };
        let view = self.graph_drawing(anchor, focus.item.id, width, height - bars * PAGE_BAR - 2.);
        let layout = &view.layout;
        let frame = view.frame;
        let modes = self.analysis_modes(Analysis::Work, width, cx);
        let controls = self.graph_controls(&view, anchor, width, cx);
        let panel = column().flex_1().overflow_hidden();
        let panel = if split {
            panel
                .child(self.toolbar(width, Some(modes), cx))
                .child(pane::bar().px_2().child(controls))
        } else {
            panel.child(self.toolbar(
                width,
                Some(row().flex_1().min_w_0().child(modes).child(controls)),
                cx,
            ))
        };
        if view.lens.list(width) {
            let entries = self.graph_entries(&view, anchor.item.id);
            let panel = panel.child(self.graph_list(anchor.item.id, entries, width, cx));
            return self.with_legend(panel, &view, cx);
        }
        let mut plane = div()
            .relative()
            .w(px(layout.width * frame.scale()))
            .h(px(layout.height * frame.scale()));
        if view.lens.overlay && layout.ring_incoming.is_none() && !layout.vertical {
            plane = plane.child(self.collection_regions(&view));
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
                            layout
                                .nodes
                                .iter()
                                .position(|n| rows[n.index].item.id == focus.item.id)
                                .and_then(|i| i.checked_sub(1)),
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
        } else if layout.lone && !view.lens.overlay {
            let label = if focus.outside_blockers.unwrap_or_default() > 0 {
                "范围内无直接关联，另有范围外前置"
            } else {
                "无直接关联 · 此处列出独立工作"
            };
            plane = plane.child(
                caption(label)
                    .absolute()
                    .top(px(10. * frame.scale()))
                    .left(px(24. * frame.scale()))
                    .text_size(px(11. * frame.scale())),
            );
        } else {
            plane = plane.child(graph::links(
                layout,
                rows,
                anchor.item.id,
                focus.item.id,
                frame.scale(),
                cx,
            ));
        }
        for n in &layout.nodes {
            plane = plane.child(self.graph_card(&view, n, anchor.item.id, cx));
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
                        // The toolbar occludes the canvas, including its group
                        // hover. Keep the buttons visible over their own hitbox.
                        .occlude()
                        .group_hover("dependency-canvas", |v| v.visible())
                        .hover(|v| v.visible())
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(colors().rule))
                        .bg(rgb(colors().panel)),
                ),
        );
        self.with_legend(panel, &view, cx)
    }

    fn with_legend(&self, panel: Div, view: &Drawing, cx: &mut Context<Self>) -> Div {
        if view.lens.overlay {
            let (tags, actions) = self.collection_legend(view, &view.keys, cx);
            panel.child(
                pane::footer()
                    .flex_col()
                    .items_stretch()
                    .gap_0()
                    .px(px(48.))
                    .py_0()
                    .min_h(px(if actions.is_some() { 80. } else { 40. }))
                    .justify_center()
                    .child(tags)
                    .children(actions),
            )
        } else {
            panel
        }
    }

    pub(super) fn analysis_modes(&self, mode: Analysis, width: f32, cx: &mut Context<Self>) -> Div {
        let compact = width < 650.;
        let mut tabs = chrome::segments();
        for (target, name, short) in [
            (Analysis::Work, "工作依赖", "依赖"),
            (Analysis::Documents, "资料引用", "引用"),
            (Analysis::Sets, "集合收录", "收录"),
        ] {
            if self.page == Page::Review && target != Analysis::Work {
                continue;
            }
            tabs = tabs.child(
                chrome::segment(
                    if compact { short } else { name },
                    target == mode,
                    if compact { 40. } else { 68. },
                )
                .aria_label(name)
                .on_click(cx.listener(move |a, _, w, cx| {
                    if mode == target {
                        return;
                    }
                    if mode == Analysis::Sets
                        && a.follow_member_projection(target == Analysis::Work, w, cx)
                    {
                        return;
                    }
                    match target {
                        Analysis::Work => a.set_mode(Mode::Graph, w, cx),
                        Analysis::Documents => a.open_resource_map(w, cx),
                        Analysis::Sets => a.analyse_membership(w, cx),
                    }
                })),
            );
        }
        tabs
    }

    fn graph_controls(
        &self,
        view: &Drawing,
        focus: &Row,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let lens = &view.lens;
        let showing_list = lens.list(width);
        let (direct, total) = graph::relation_counts(&self.shown.view.rows, focus.item.id);
        let compact = width < 650.;
        let layout = &view.layout;
        let displayed = layout.nodes.len();
        let counts = if layout.lone {
            format!("独立工作 · 图中 {displayed}")
        } else if displayed < direct {
            format!("入图 {displayed} · 直接相关 {direct}，列表查看全部")
        } else {
            format!("入图 {displayed} · 全部 {total}")
        };
        let slot = row().flex_1().min_w_0();
        let mut bar = row()
            .id("graph-controls")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap(px(if compact { 3. } else { 7. }))
            .child(
                chrome::segments()
                    .child(chrome::segment("全图", false, 44.).on_click(
                        cx.listener(|a, _, _, cx| a.canvas_change(Lens::open_overview, cx)),
                    ))
                    .child(
                        chrome::segment("局部", !showing_list, 44.)
                            .on_click(cx.listener(|a, _, _, cx| a.show_local_graph(cx))),
                    )
                    .child(
                        chrome::segment("列表", showing_list, 43.)
                            .on_click(cx.listener(|a, _, _, cx| a.show_work_list(true, cx))),
                    ),
            )
            .child(
                chrome::segment(
                    if compact { "筛选" } else { "集合筛选" },
                    lens.overlay,
                    if compact { 40. } else { 68. },
                )
                .on_click(cx.listener(|a, _, _, cx| {
                    a.canvas_change(
                        |lens| {
                            lens.overlay = !lens.overlay;
                            lens.all = false;
                            if !lens.overlay {
                                lens.forget_trial();
                            }
                        },
                        cx,
                    )
                })),
            );
        if showing_list && (!lens.overlay || lens.pair.is_empty()) {
            bar = bar.child(
                chrome::segment(
                    if compact { "全部" } else { "全部工作" },
                    lens.all,
                    if compact { 40. } else { 68. },
                )
                .on_click(cx.listener(|a, _, _, cx| {
                    a.canvas_change(|lens| lens.all = !lens.all, cx);
                    a.nav.graph_list.scroll_to_item(0, ScrollStrategy::Top);
                })),
            );
        }
        if self.shown.focus.is_some_and(|id| id != focus.item.id) {
            bar = bar.child(
                control("center-selected")
                    .child("设为中心")
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.canvas_change(Lens::recenter, cx);
                    })),
            );
        }
        let visible = || layout.nodes.iter().map(|n| &self.shown.view.rows[n.index]);
        let trial = visible().find(|r| lens.trial_for(r, self.shown.view.date));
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
                crate::reading::plain(&r.item.title),
                self.shown.view.date,
                self.shown.zone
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
        if !compact || displayed < direct {
            bar = bar.child(caption(counts).text_size(px(11.)).flex_none());
        }
        slot.child(bar)
    }

    fn collection_regions(&self, view: &Drawing) -> Div {
        let Drawing {
            layout,
            painted,
            groups,
            frame,
            ..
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
        // The legend carries the labels. In-canvas badges occupied the
        // same pixels as the long edges above a dependency lane.
        plane
    }

    fn graph_card(
        &self,
        view: &Drawing,
        n: &Node,
        origin: Id,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Drawing {
            layout,
            lens,
            painted,
            groups,
            frame,
            ..
        } = view;
        let z = frame.scale();
        let rows = &self.shown.view.rows;
        let r = &rows[n.index];
        let id = r.item.id;
        let selected = Some(id) == self.shown.focus;
        let marked = self.nav.marked.iter().position(|&v| v == id);
        let hit = lens.accepts(id, groups);
        let c = colors();
        let (status, ink) = inspect::status(r);
        let active = r.item.status.is_active();
        let mut head = row()
            .min_w_0()
            .gap(px(2. * z))
            .child(icons::icon_at(Icon::Calendar, ink, 14. * z))
            .child(caption(status).text_size(px(11. * z)).text_color(rgb(ink)))
            .child(div().flex_1());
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
        let block = r.item.block;
        let tip = format!(
            "{}  ·  {status}  ·  {time}\n#{id}",
            crate::reading::plain(&r.item.title)
        );
        let time = if !trial_here && let Some(block) = block {
            block
                .start
                .with_timezone(&self.shown.zone)
                .format("%-m 月 %-d 日")
                .to_string()
        } else {
            time
        };
        column()
            .id(format!("graph-node-{id}"))
            .absolute()
            .left(px(n.x * z))
            .top(px(n.y * z))
            .w(px(layout.card * z))
            .h(px(layout.card_h * z))
            .px(px(11. * z))
            .line_height(px(18. * z))
            .overflow_hidden()
            .justify_center()
            .gap(px(if layout.vertical { 0. } else { 6. * z }))
            .rounded(px(8. * z))
            .border(px(if selected { 1.5 * z } else { z }))
            .border_color(rgb(border))
            .bg(rgb(if selected { c.soft } else { c.card }))
            .shadow(graph_paper::node_shadow(z))
            .opacity(if hit { 1. } else { 0.52 })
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
                    .whitespace_normal()
                    .line_clamp(if layout.vertical { 1 } else { 2 })
                    .text_ellipsis()
                    .max_h(px(if layout.vertical { 19. * z } else { 38. * z }))
                    .overflow_hidden()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(12. * z))
                    .line_height(px(19. * z))
                    .text_color(rgb(c.text))
                    .child(crate::reading::inline(&r.item.title)),
            )
            .children((!layout.vertical).then(|| {
                caption(time)
                    .truncate()
                    .text_size(px(11. * z))
                    .text_color(rgb(
                        if trial_here || lens.overlay && r.item.block.is_none() && active {
                            c.amber
                        } else {
                            c.muted
                        },
                    ))
            }))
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
                } else if e.click_count() == 2
                    && app.shown.focus == Some(id)
                    && app.nav.canvas.anchor == Some((origin, id))
                {
                    app.locate_work(id, block, w, cx);
                } else {
                    app.choose_graph_work(origin, id, w, cx);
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
            .h(px(39.))
            .px_3()
            .flex_none()
            .overflow_x_scroll();
        for (i, &key) in keys.iter().enumerate() {
            let rank = painted.iter().position(|&k| k == key);
            let tone = rank.map_or(colors().muted, |j| view.ink(j));
            let mut tag = control(("canvas-group", i))
                .aria_selected(lens.pair.contains(&key))
                .max_w(px(304.))
                .text_size(px(13.))
                .text_color(rgb(tone));
            if let Some(k) = lens.pair.iter().position(|&g| g == key) {
                tag = tag
                    .bg(rgb(tone))
                    .text_color(rgb(colors().bg))
                    .child(if k == 0 { "①" } else { "②" });
            } else if let Some(j) = rank {
                tag = tag.child(MARKS[j]);
            }
            let hint = key.hint(&self.shown);
            let shown = groups[&key].len();
            let count = if let Group::Collection(scope) = key
                && !lens.references
                && let Some(env) = self.room.visible_env(&self.shown)
            {
                let total = env.members.iter().filter(|m| m.scope == scope).count();
                format!("入图 {shown} · 可见 {total}")
            } else {
                format!("入图 {shown}")
            };
            let current = lens.pair.clone();
            tags = tags.child(
                tag.child(div().truncate().child(key.name(&self.shown)))
                    .child(mono(count))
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
            .min_w_0()
            .h(px(39.))
            .flex_none()
            .bg(rgb(colors().panel))
            .border_t_1()
            .border_color(rgb(colors().rule))
            .px_3()
            .overflow_x_scroll();
        if lens.pair.len() == 2 {
            for (i, (op, name)) in Membership::CHOICES.into_iter().enumerate() {
                let mut b = control(("canvas-op", i)).child(name);
                if op == lens.operation {
                    b = b.bg(rgb(colors().select)).text_color(rgb(colors().info))
                }
                bottom =
                    bottom.child(b.on_click(cx.listener(move |app, _, _, cx| {
                        app.canvas_change(|s| s.operation = op, cx)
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
                .child(
                    caption(format!("命中 {matched} · 已选 {}", self.nav.marked.len()))
                        .text_color(rgb(colors().jade)),
                )
                .child(
                    control("canvas-clear")
                        .child(icon(Icon::Close, colors().muted))
                        .child("清除")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.canvas_change(
                                |s| {
                                    s.pair.clear();
                                    s.references = false;
                                    s.operation = Membership::Both;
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
        lens.operation = Membership::Left;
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
        assert!(n[4].y + flow.card_h < n[5].y);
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
