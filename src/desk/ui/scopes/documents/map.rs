//! Document references are not work prerequisites. Reuse the paper and
//! arrow geometry, but project all unambiguous links between visible nodes.
use super::*;
use crate::components::graph_paper::{self as paper, BOX_H, BOX_W, NODE_H, NODE_W};
use gpui_kit::prelude::FluentBuilder as _;
use std::rc::Rc;

// Seven outer nodes fit on the full-size ring, not the work graph's
// narrower minimum frame. Page the rest without removing the focus.
const OUTER: usize = 7;
const MIN_ZOOM: f32 = 0.83;
pub(super) const MIN_CANVAS: f32 = BOX_W * MIN_ZOOM;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::desk::ui::scopes) struct MapPlace {
    list: bool,
    page: usize,
    center: Option<Id>,
    work: Option<Id>,
    canvas_offset: gpui_kit::Point<gpui_kit::Pixels>,
    list_offset: gpui_kit::Point<gpui_kit::Pixels>,
}

#[derive(Default)]
pub(in crate::desk::ui::scopes) struct ReferenceMap {
    list: bool,
    page: usize,
    center: Option<Id>,
    work: Option<Id>,
    scroll: ScrollHandle,
    rows: UniformListScrollHandle,
    // Retain identities, never titles or bodies. Keep the projection
    // stationary even if an index read finishes between clicks.
    ring: Option<Rc<[Id]>>,
    pressed: Option<Id>,
}

impl Library {
    pub(in crate::desk::ui::scopes) fn map_place(&self) -> Option<MapPlace> {
        self.map.as_ref().map(|map| MapPlace {
            list: map.list,
            page: map.page,
            center: map.center,
            work: map.work,
            canvas_offset: map.scroll.offset(),
            list_offset: map.rows.0.borrow().base_handle.offset(),
        })
    }

    pub(in crate::desk::ui::scopes) fn restore_map(&mut self, pos: Option<MapPlace>) {
        self.map = pos.map(|pos| {
            let map = ReferenceMap {
                list: pos.list,
                page: pos.page,
                center: pos.center,
                work: pos.work,
                ..Default::default()
            };
            map.scroll.set_offset(pos.canvas_offset);
            map.rows.0.borrow().base_handle.set_offset(pos.list_offset);
            map
        });
    }
}

impl ReferenceMap {
    fn sources(&self, env: &Environment) -> BTreeSet<Id> {
        env.relations
            .iter()
            .filter(|r| r.kind == RelationKind::Describes && Some(r.source) == self.work)
            .map(|r| r.target)
            .collect()
    }
    fn list_order(&self, env: &Environment, scope: Id) -> Vec<Id> {
        let mut ids = visible_documents(env, scope);
        if self.work.is_some() {
            let sources = self.sources(env);
            ids.sort_by_key(|id| !sources.contains(id));
        }
        ids
    }

    fn accepts_double_click(&self, doc: Id) -> bool {
        self.pressed == Some(doc)
    }
    fn center_on(&mut self, id: Id) {
        self.center = Some(id);
        self.page = 0;
        self.pressed = None;
        self.ring = None;
        self.scroll.set_offset(Default::default());
    }
    fn shown(&self, index: &index::References, id: Id) -> Rc<[Id]> {
        let docs = &index.docs;
        let center = self.center.filter(|base| docs.contains(base)).unwrap_or(id);
        let pages = docs.len().saturating_sub(1).div_ceil(OUTER).max(1);
        self.ring
            .as_ref()
            .filter(|r| r.first() == Some(&center) && r.iter().all(|i| docs.contains(i)))
            .cloned()
            .unwrap_or_else(|| {
                projection(docs, center, self.page.min(pages - 1), &index.edges).into()
            })
    }
}

fn projection(ids: &[Id], center: Id, page: usize, edges: &BTreeSet<(Id, Id)>) -> Vec<Id> {
    let mut rest = ids
        .iter()
        .copied()
        .filter(|&id| id != center)
        .collect::<Vec<_>>();
    let linked = |a, b| edges.contains(&(a, b)) || edges.contains(&(b, a));
    rest.sort_by_key(|&id| !linked(center, id));
    let mut shown = vec![center];
    shown.extend(rest.into_iter().skip(page * OUTER).take(OUTER));
    // Keep connected neighbours together to reduce chords through the centre.
    for i in 2..shown.len() {
        if let Some(j) = (i..shown.len()).find(|&j| linked(shown[i - 1], shown[j])) {
            shown[i..=j].rotate_right(1);
        }
    }
    shown
}

fn ring_links(shown: &[Id], edges: &BTreeSet<(Id, Id)>) -> Vec<(usize, usize)> {
    let indices = shown
        .iter()
        .enumerate()
        .map(|(i, id)| (*id, i))
        .collect::<BTreeMap<_, _>>();
    edges
        .iter()
        .filter_map(|(a, b)| Some((*indices.get(a)?, *indices.get(b)?)))
        .collect()
}

impl Workbench {
    pub(super) fn map_for_work(
        &mut self,
        work: Id,
        id: Id,
        multiple: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_map_node(id, w, cx);
        if self.room.document == Some(id)
            && let Some(map) = self.room.library.map.as_mut()
        {
            map.work = Some(work);
            map.list = multiple;
            map.center_on(id);
            map.rows.scroll_to_item(0, ScrollStrategy::Top);
        }
    }

    pub(super) fn toggle_map_list(&mut self, cx: &mut Context<Self>) {
        if let Some(map) = self.room.library.map.as_ref() {
            self.map_mode(!map.list, cx);
        }
    }

    pub(in crate::desk::ui::scopes) fn select_map_node(
        &mut self,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || self.room.editing()
            || self.form.is_some()
            || self.room.decision.is_some()
            || !self
                .room
                .visible_env(&self.shown)
                .is_some_and(|e| visible_entries(e, self.shown.scope).any(|v| v.id == id))
        {
            return;
        }
        self.remember();
        self.panels.journal_work = None;
        // Changing the document clears the reader. Keep the graph and list
        // scroll handles alive and retain the current view and group.
        let mut map = self.room.library.map.take().unwrap_or_default();
        map.pressed = None;
        if map.center.is_none() || map.ring.as_ref().is_none_or(|ring| !ring.contains(&id)) {
            map.center_on(id);
        }
        self.room.select_document(id, false);
        self.room.library.map = Some(map);
        if self.page != Page::Scopes {
            self.navigate(Page::Scopes, w, cx);
        }
        cx.notify();
    }

    fn click_document_node(
        &mut self,
        ring: Option<Rc<[Id]>>,
        doc: Id,
        clicks: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(map) = self.room.library.map.as_ref() else {
            return;
        };
        if map.list != ring.is_none()
            || !self
                .room
                .visible_env(&self.shown)
                .is_some_and(|env| visible_entries(env, self.shown.scope).any(|v| v.id == doc))
        {
            return;
        }
        if clicks == 2 && self.room.document == Some(doc) && map.accepts_double_click(doc) {
            self.open_resource(doc, w, cx);
            return;
        }
        if let Some(map) = self.room.library.map.as_mut()
            && ring.is_some()
        {
            map.ring = ring;
        }
        if self.room.document != Some(doc) {
            self.select_map_node(doc, w, cx);
        }
        if self.room.document == Some(doc)
            && let Some(map) = self.room.library.map.as_mut()
        {
            map.pressed = Some(doc);
            cx.notify();
        }
    }

    fn center_map_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.room.document
            && self.room.is_resource_map()
        {
            self.remember();
            if let Some(map) = &mut self.room.library.map {
                map.center_on(id);
                map.list = false;
            }
            cx.notify();
        }
    }

    fn map_mode(&mut self, list: bool, cx: &mut Context<Self>) {
        if self
            .room
            .library
            .map
            .as_ref()
            .is_none_or(|m| m.list == list)
        {
            return;
        }
        self.remember();
        if let Some(map) = &mut self.room.library.map {
            map.pressed = None;
            map.list = list;
        }
        if list
            && let Some(map) = &self.room.library.map
            && let Some(env) = self.room.visible_env(&self.shown)
            && let Some(row) = map
                .list_order(env, self.shown.scope)
                .iter()
                .position(|v| Some(*v) == self.room.document)
        {
            map.rows.scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    pub(in crate::desk::ui::scopes) fn step_map(
        &mut self,
        by: isize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let Some(map) = self.room.library.map.as_ref() else {
            return;
        };
        let docs = if map.list {
            map.list_order(env, self.shown.scope)
        } else if let Some(id) = self.room.document {
            let ring = map.shown(&self.room.library.references(env, self.shown.scope), id);
            if let Some(map) = self.room.library.map.as_mut() {
                map.ring = Some(ring.clone());
            }
            ring.to_vec()
        } else {
            return;
        };
        if let Some(index) = docs.iter().position(|id| Some(*id) == self.room.document) {
            let next = (index as isize + by).rem_euclid(docs.len() as isize) as usize;
            self.select_map_node(docs[next], w, cx);
            if let Some(map) = &self.room.library.map
                && map.list
            {
                map.rows.scroll_to_item(next, ScrollStrategy::Nearest);
            }
        }
    }
    pub(in crate::desk::ui::scopes) fn map_bar(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let list = self.room.library.map.as_ref().is_some_and(|m| m.list);
        let mut tools = row()
            .id("map-tools")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .child(div().flex_1())
            .child(self.analysis_modes(super::super::super::canvas::Analysis::Documents, width, cx))
            .child(
                chrome::segments()
                    .child(
                        chrome::segment("图", !list, 32.)
                            .on_click(cx.listener(|a, _, _, cx| a.map_mode(false, cx))),
                    )
                    .child(
                        chrome::segment("列表", list, 43.)
                            .on_click(cx.listener(|a, _, _, cx| a.map_mode(true, cx))),
                    ),
            );
        if self
            .room
            .library
            .map
            .as_ref()
            .is_some_and(|m| m.center != self.room.document)
        {
            tools = tools.child(
                control("map-center")
                    .child("设为中心")
                    .on_click(cx.listener(|a, _, _, cx| a.center_map_selection(cx))),
            );
        }
        pane::bar()
            .child(title("关系图").text_size(px(15.)))
            .child(tools)
    }
    pub(super) fn resource_map(
        &self,
        env: &Environment,
        index: &index::References,
        map: &ReferenceMap,
        id: Id,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let docs = &index.docs;
        let edges = &index.edges;
        if !docs.contains(&id) {
            return column()
                .p_5()
                .child(caption("该资料不在当前范围，请在目录核对。"));
        }
        if map.list {
            let mut counts = BTreeMap::<Id, (usize, usize)>::new();
            for &(from, to) in edges {
                counts.entry(from).or_default().0 += 1;
                counts.entry(to).or_default().1 += 1;
            }
            let prefix = if index.incomplete() {
                "已发现 · "
            } else {
                ""
            };
            let sources = map.sources(env);
            let rows = map.list_order(env, self.shown.scope);
            let list = uniform_list(
                "map-list",
                rows.len(),
                cx.processor(move |a, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let doc = rows[i];
                            let (out, inc) = counts.get(&doc).copied().unwrap_or_default();
                            let name = a
                                .room
                                .visible_env(&a.shown)
                                .map(|e| label(e, doc))
                                .unwrap_or_default();
                            control(("map-row", i))
                                .flex_none()
                                .w_full()
                                .rounded_none()
                                .h(px(41.))
                                .px_4()
                                .gap_2()
                                .border_b_1()
                                .border_color(rgb(colors().rule))
                                .when(doc == id, |v| v.bg(rgb(colors().select)))
                                .child(icon(Icon::File, colors().muted))
                                .when(sources.contains(&doc), |row| {
                                    let home = a
                                        .room
                                        .visible_env(&a.shown)
                                        .and_then(|env| env.resources.iter().find(|r| r.id == doc))
                                        .map(|r| agenda::scope_name(&a.shown, r.home))
                                        .unwrap_or_default();
                                    row.child(
                                        caption(format!("工作原文 · {home}"))
                                            .max_w(px(190.))
                                            .truncate()
                                            .text_color(rgb(colors().accent)),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .child(crate::reading::inline(&name)),
                                )
                                .child(caption(format!("{prefix}引用 {out}   反链 {inc}")))
                                .on_click(cx.listener(move |a, e: &gpui_kit::ClickEvent, w, cx| {
                                    a.click_document_node(None, doc, e.click_count(), w, cx);
                                }))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&map.rows)
            .flex_1()
            .w_full();
            return column().flex_1().child(list);
        }
        let pages = docs.len().saturating_sub(1).div_ceil(OUTER).max(1);
        let page = map.page.min(pages - 1);
        let shown = map.shown(index, id);
        let lines = ring_links(&shown, edges);
        let count = shown.len() - 1;
        let on_page = lines.len();
        let z = (width / BOX_W).clamp(MIN_ZOOM, 1.);
        let mut plane = div()
            .relative()
            .flex_none()
            .w(px(BOX_W * z))
            .h(px(BOX_H * z))
            .child(paper::ring_edges(
                count,
                lines,
                shown.iter().position(|&v| v == id),
                z,
            ));
        let c = colors();
        for (i, &doc) in shown.iter().enumerate() {
            let (x, y) = paper::position(i, count);
            let ring = shown.clone();
            let active = doc == id;
            let heading = label(env, doc);
            let tooltip = heading.clone();
            let kind = self.document_group(doc);
            plane = plane.child(
                column()
                    .id(format!("document-node-{doc}"))
                    .absolute()
                    .left(px((x * BOX_W - NODE_W / 2.) * z))
                    .top(px((y * BOX_H - NODE_H / 2.) * z))
                    .w(px(NODE_W * z))
                    .h(px(NODE_H * z))
                    .px(px(11. * z))
                    .gap(px(6. * z))
                    .justify_center()
                    .rounded(px(8. * z))
                    .border(px(if active { 1.5 * z } else { z }))
                    .border_color(rgb(if active { c.ink } else { c.border }))
                    .bg(rgb(if active { c.soft } else { c.card }))
                    .shadow(paper::node_shadow(z))
                    .cursor_pointer()
                    .hover(move |v| v.border_color(rgb(c.muted)))
                    .child(crate::icons::icon_at(Icon::File, c.subtle, 16. * z))
                    .child(
                        div()
                            .text_size(px(12. * z))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(crate::reading::inline(&heading)),
                    )
                    .child(caption(kind).text_size(px(11. * z)))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |a, e: &gpui_kit::ClickEvent, w, cx| {
                        a.click_document_node(Some(ring.clone()), doc, e.click_count(), w, cx);
                    })),
            );
        }
        let mut footer = row().flex_none().w_full().px_3().gap_2().child(
            caption(format!(
                "当前 {} / {} 篇 · 本页 {on_page} 条引用 · 已解析 {} 条",
                shown.len(),
                docs.len(),
                edges.len()
            ))
            .text_size(px(11.)),
        );
        if pages > 1 {
            footer = footer
                .child(div().flex_1())
                .child(caption(format!("{}/{}", page + 1, pages)));
            for (name, icon_id, next) in [
                ("上一组", Icon::Left, (page + pages - 1) % pages),
                ("下一组", Icon::Right, (page + 1) % pages),
            ] {
                footer = footer.child(
                    control(name)
                        .aria_label(name)
                        .child(icon(icon_id, c.subtle))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            a.remember();
                            if let Some(map) = &mut a.room.library.map {
                                let center = map.center;
                                map.pressed = None;
                                map.ring = None;
                                map.page = next;
                                if let Some(base) = center
                                    && a.room.document != center
                                {
                                    let map = a.room.library.map.take();
                                    a.room.select_document(base, false);
                                    a.room.library.map = map;
                                }
                            }
                            cx.notify();
                        })),
                );
            }
        }
        column()
            .relative()
            .flex_1()
            .overflow_hidden()
            .child(paper::dots())
            .child(
                column()
                    .id("map-scroll")
                    .flex_1()
                    .overflow_scroll()
                    .track_scroll(&map.scroll)
                    .child(plane.ml(px(((width - BOX_W * z) / 2.).max(0.)))),
            )
            .child(footer.py_2())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_keeps_navigation_and_excludes_body_and_confirmation() {
        let [id, rev] = [1, 2].map(Id::from_u128);
        let mut room = Room::default();
        room.select_document(id, true);
        let map = ReferenceMap {
            list: true,
            page: 2,
            ..Default::default()
        };
        map.scroll.set_offset(gpui_kit::point(px(-12.), px(-14.)));
        map.rows
            .0
            .borrow()
            .base_handle
            .set_offset(gpui_kit::point(px(0.), px(-190.)));
        room.library.map = Some(map);
        room.opened = Some((id, rev, "old".into()));
        let pos = room.position();
        room.home();
        room.restore(pos);
        assert_eq!(room.document, Some(id));
        assert_eq!(room.library.map_place(), pos.map);
        let restored = room.library.map.as_ref().unwrap();
        assert!(restored.list);
        assert_eq!(restored.page, 2);
        assert_eq!(restored.rows.0.borrow().base_handle.offset().y, px(-190.));
        assert!(room.opened.is_none());
        assert!(room.decision.is_none());
        assert!(room.loading.is_none());
    }

    #[test]
    fn double_click_only_accepts_the_actual_first_target() {
        let [id, neighbor] = [1, 2].map(Id::from_u128);
        let mut map = ReferenceMap::default();
        assert!(!map.accepts_double_click(id));
        map.pressed = Some(neighbor);
        assert!(!map.accepts_double_click(id));
        assert!(map.accepts_double_click(neighbor));
        map.pressed = None;
        assert!(!map.accepts_double_click(neighbor));
    }

    #[test]
    fn eight_cards_keep_their_footprint_and_extra_pages_keep_all_targets() {
        let ids = (1..20).map(Id::from_u128).collect::<Vec<_>>();
        let links = BTreeSet::from([(ids[0], ids[18]), (ids[18], ids[1]), (ids[1], ids[18])]);
        let shown = projection(&ids, ids[0], 0, &links);
        let edges = ring_links(&shown, &links);
        assert_eq!(shown[1], ids[18]);
        assert_eq!(edges.len(), 3);
        let mut all = BTreeSet::new();
        for page in 0..3 {
            let shown = projection(&ids, ids[0], page, &links);
            let count = shown.len() - 1;
            all.extend(shown);
            for i in 1..=count {
                let (x, y) = paper::position(i, count);
                for j in 0..i {
                    let (u, v) = paper::position(j, count);
                    assert!(
                        (x - u).abs() * BOX_W >= NODE_W + 8.
                            || (y - v).abs() * BOX_H >= NODE_H + 8.
                    );
                }
            }
        }
        assert_eq!(all.len(), ids.len());
    }
}
