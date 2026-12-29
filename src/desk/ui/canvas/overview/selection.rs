//! A map selection is only a preview. Open a child's home before editing it.
use super::*;

fn selected(rows: &[Row], id: Option<Id>) -> Option<&Row> {
    rows.iter().find(|r| Some(r.item.id) == id)
}

impl Workbench {
    pub(in crate::desk) fn overview_rows(&self) -> Option<&Arc<Vec<Row>>> {
        if self.read_denied {
            return None;
        }
        let env = self.room.visible_env(&self.shown)?;
        Some(self.room.graph_rows.get_or_init(|| {
            let mut rows = projection::rows(&self.shown, env);
            rows.sort_by_key(|r| {
                let date = layout::start(r);
                (date.is_none(), date, r.item.id)
            });
            Arc::new(rows)
        }))
    }

    // Called only with a nonempty current snapshot.
    pub(super) fn map_focus<'a>(&self, rows: &'a [Row]) -> &'a Row {
        selected(rows, self.nav.canvas.map.selected)
            .or_else(|| selected(rows, self.shown.focus))
            .or_else(|| {
                rows.iter()
                    .find(|r| !r.requires.is_empty() || !r.dependents.is_empty())
            })
            .unwrap_or(&rows[0])
    }

    pub(super) fn inspect_map_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(rows) = self.overview_rows().filter(|r| !r.is_empty()) else {
            return;
        };
        self.select_map_node_id(self.map_focus(rows).item.id, true, w, cx);
    }

    pub(super) fn select_map_node_id(
        &mut self,
        id: Id,
        open: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || self.form.is_some()
            || !self.nav.canvas.overview()
            || !self
                .overview_rows()
                .is_some_and(|rows| selected(rows, Some(id)).is_some())
        {
            return;
        }
        self.nav.canvas.map.selected = Some(id);
        self.nav.canvas.map.hover = None;
        self.completing = None;
        if self
            .shown
            .view
            .rows
            .iter()
            .any(|r| !r.item.inbox && r.item.id == id)
        {
            self.select(id, cx);
            if open {
                self.show_local_graph(cx);
            }
        } else {
            // Do not leave a different actionable board row under a preview.
            Arc::make_mut(&mut self.shown).focus = None;
            self.panels.segment_focus = None;
            if open && self.page == Page::Board && !self.shown.confirm {
                self.open_item(id, true, w, cx);
            }
            cx.notify();
        }
    }

    /// A projected child may have no editable board card here. Show its
    /// in-scope links, and always recheck the destination before drilling in.
    pub(in crate::desk::ui) fn overview_inspector(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = inspect::inspector_panel("范围内依赖", width, cx);
        let mut body = pane::scroll("scope-map-inspector").p_4().gap_2();
        if let Some(rows) = self.overview_rows().filter(|rows| !rows.is_empty()) {
            let row = self.map_focus(rows);
            let id = row.item.id;
            body = body
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(crate::reading::inline(&row.item.title)),
                )
                .child(pane::fact(
                    "归属",
                    agenda::scope_name(&self.shown, row.item.home),
                ))
                .child(pane::fact("状态", inspect::work_status(row.item.status)))
                .child(
                    control("map-inspect-local")
                        .child("查看局部与详情")
                        .on_click(
                            cx.listener(move |a, _, w, cx| a.select_map_node_id(id, true, w, cx)),
                        ),
                );
            let lookup: HashMap<_, _> = rows.iter().map(|r| (r.item.id, r)).collect();
            for (name, links, hue) in [
                ("前置", &row.requires, colors().accent),
                ("后续", &row.dependents, colors().positive),
            ] {
                body = body.child(
                    caption(format!("{name}   {}", links.len()))
                        .mt_2()
                        .text_color(rgb(hue)),
                );
                for &other in links {
                    if let Some(r) = lookup.get(&other) {
                        body = body.child(
                            pane::entry_inline(
                                format!("map-{name}-{other}"),
                                Icon::Graph,
                                &r.item.title,
                                Some(agenda::scope_name(&self.shown, r.item.home)),
                                false,
                            )
                            .on_click(cx.listener(
                                move |a, _, w, cx| {
                                    a.nav.canvas.map.zoom = 1.;
                                    a.nav.canvas.map.offset = Vec2::default();
                                    a.select_map_node_id(other, false, w, cx);
                                },
                            )),
                        );
                    }
                }
            }
            if let Some(outside) = row.outside_blockers.filter(|n| *n > 0) {
                body = body.child(
                    caption(format!("另有 {outside} 项范围外前置未完成。"))
                        .whitespace_normal()
                        .text_color(rgb(colors().amber)),
                );
            } else if row.requires.is_empty() && row.dependents.is_empty() {
                body = body.child(caption("这项工作在全图中没有直接连线。").whitespace_normal());
            }
        } else {
            body = body.child(caption("暂无所选工作"));
        }
        panel.child(body).child(self.inspector_footer(cx))
    }

    pub(super) fn show_map_list(&mut self, list: bool, cx: &mut Context<Self>) {
        if self.sending || self.form.is_some() {
            return;
        }
        self.nav.canvas.set_list(list);
        self.nav.canvas.map.hover = None;
        if list && let Some(rows) = self.overview_rows().filter(|rows| !rows.is_empty()) {
            let id = self.map_focus(rows).item.id;
            if let Some(index) = rows.iter().position(|r| r.item.id == id) {
                self.nav
                    .graph_list
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn overview_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if key == "i" {
            self.show_map_list(self.nav.canvas.list != Some(true), cx);
            return true;
        }
        if key == "enter" {
            self.inspect_map_selection(w, cx);
            return true;
        }
        if !matches!(key, "left" | "right" | "up" | "down" | "k" | "j") {
            return false;
        }
        let Some(rows) = self.overview_rows().filter(|r| !r.is_empty()) else {
            return true;
        };
        let current = self.map_focus(rows);
        let index = rows
            .iter()
            .position(|r| r.item.id == current.item.id)
            .unwrap_or_default();
        let next = match key {
            "left" => current.requires.first().copied(),
            "right" => current.dependents.first().copied(),
            "up" | "k" => Some(rows[index.saturating_sub(1)].item.id),
            _ => Some(rows[(index + 1).min(rows.len() - 1)].item.id),
        };
        if let Some(id) = next {
            if let Some(index) = rows.iter().position(|r| r.item.id == id) {
                self.nav
                    .graph_list
                    .scroll_to_item(index, ScrollStrategy::Nearest);
            }
            self.nav.canvas.map.zoom = 1.;
            self.nav.canvas.map.offset = Vec2::default();
            self.select_map_node_id(id, false, w, cx);
        }
        true
    }

    pub(super) fn overview_list(
        &self,
        rows: &Arc<Vec<Row>>,
        focus: Id,
        cx: &mut Context<Self>,
    ) -> Div {
        let snapshot = rows.clone();
        let list = uniform_list(
            "scope-map-list",
            rows.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                let valid = app
                    .overview_rows()
                    .is_some_and(|r| Arc::ptr_eq(r, &snapshot));
                range
                    .filter_map(|i| {
                        if !valid {
                            return None;
                        }
                        let r = snapshot.get(i)?;
                        let id = r.item.id;
                        let meta = format!(
                            "{}   ·   前置 {}   后续 {}",
                            agenda::scope_name(&app.shown, r.item.home),
                            r.requires.len(),
                            r.dependents.len()
                        );
                        Some(
                            pane::entry_inline(
                                format!("map-row-{id}"),
                                Icon::Graph,
                                &r.item.title,
                                Some(meta),
                                id == focus,
                            )
                            .px_4()
                            .on_click(cx.listener(move |a, e: &gpui_kit::ClickEvent, w, cx| {
                                a.select_map_node_id(id, e.click_count() >= 2, w, cx)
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
        column().flex_1().child(list).child(
            caption("↑ ↓ 选择    Enter 查看局部    I 返回全图")
                .px_4()
                .py_2(),
        )
    }

    pub(super) fn overview_empty(&self, width: f32, loading: bool, cx: &mut Context<Self>) -> Div {
        let modes = self.analysis_modes(Analysis::Work, width, cx);
        let mut body = column()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .child(icon(Icon::Graph, colors().muted));
        if loading {
            body = body.child(caption("正在核对当前范围和子范围…")).child(
                control("reload-overview")
                    .child("重新读取")
                    .on_click(cx.listener(|a, _, w, cx| a.refresh_room(w, cx))),
            );
        } else {
            body = body.child(title("当前范围及子范围内暂无可见工作"));
            if self.graph_focus().is_some() {
                body = body.child(
                    control("see-collected")
                        .child("查看本级收录的工作")
                        .on_click(cx.listener(|a, _, _, cx| a.show_local_graph(cx))),
                );
            }
        }
        column()
            .flex_1()
            .child(self.toolbar(width, Some(modes), cx))
            .child(body)
    }
}
