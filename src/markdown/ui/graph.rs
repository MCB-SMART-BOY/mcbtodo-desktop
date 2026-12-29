//! Direct dependencies, with a scrollable layout for large neighborhoods.
use super::*;
use gpui_kit::{PathBuilder, canvas, component::tooltip::Tooltip, point, relative};

use graph_paper::{NODE_H, NODE_W};
const STEP: f32 = NODE_H + 14.;
use graph_paper::{BOX_H, BOX_W, RING_LIMIT, RING_MIN_W, connectors, position};

// Anchor an edge at the midpoint of the visible part of its node. A
// partially clipped node remains connected as its center leaves the viewport.
fn visible_anchor(y: f32, top: f32, bottom: f32) -> Option<f32> {
    let a = (y - NODE_H * 0.5).max(top);
    let b = (y + NODE_H * 0.5).min(bottom);
    (a < b).then_some((a + b) * 0.5)
}

impl WorkspaceApp {
    fn block_label(&self, id: Id) -> String {
        if let Some((_, slot)) = self.scheduled_slot(id)
            && let Some(span) = slot.when()
        {
            let start = span.start().with_timezone(&self.timezone);
            let end = span.end().with_timezone(&self.timezone);
            let fmt = if end.date_naive() == start.date_naive() {
                "%H:%M"
            } else {
                "%m-%d %H:%M"
            };
            return format!("{}–{}", start.format("%m-%d  %H:%M"), end.format(fmt));
        }
        "本期未排时间块".into()
    }

    fn graph_node(&self, item: &WorkSummary, root: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = colors();
        let id = item.id;
        let focused = self.selected_work() == Some(id);
        let (status, ink) = if item.blocked {
            ("受阻", self.palette.warning.gpui())
        } else {
            self.status(item)
        };
        let block = self.block_label(id);
        let tip = format!(
            "{} · {} · {}{}",
            item.title,
            abbreviated(id),
            block,
            if item.blocked { " · 受阻" } else { "" }
        );
        let card = column()
            .id(format!("graph-node-{id}"))
            .w_full()
            .h(px(NODE_H))
            .flex_none()
            .px(px(11.))
            .justify_center()
            .gap(px(6.))
            .rounded(px(8.))
            .bg(rgb(if focused { c.soft } else { c.card }))
            .shadow(graph_paper::node_shadow(1.))
            .border(px(if focused { 1.5 } else { 1. }))
            .border_color(rgb(if focused && root {
                c.text
            } else if focused {
                c.focus
            } else {
                c.border
            }))
            .aria_label(tip.clone())
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .child(
                row()
                    .child(icon(Icon::Calendar, c.text))
                    .child(div().flex_1())
                    .child(caption(status).text_size(px(11.)).text_color(ink)),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(19.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(crate::reading::inline(&item.title)),
            )
            .child(caption(block).text_size(px(11.)).truncate());
        card.cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)).border_color(rgb(colors().accent)))
            .on_click(
                cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                    let Location::Graph { root, .. } = app.location else {
                        return;
                    };
                    // Respect F4. Reopening the inspector on the first click
                    // would shift the graph out from under the second click.
                    match event.click_count() {
                        1 if app.selected_work() != Some(id) => app.locate(
                            Location::Graph {
                                root,
                                edge: (root != id).then_some(id),
                            },
                            cx,
                        ),
                        2 if app.selected_work() == Some(id) => app.locate_work(id, cx),
                        _ => {}
                    }
                }),
            )
            .into_any_element()
    }

    fn graph_ring(&self, d: &DependencyDetails, cx: &mut Context<Self>) -> Div {
        let count = d.prerequisites.len() + d.dependents.len();
        let mut frame = div()
            .relative()
            .flex_1()
            .w_full()
            .max_w(px(BOX_W))
            .max_h(px(BOX_H))
            .child(connectors(count, d.prerequisites.len(), self.index(), 1.));
        for (i, item) in std::iter::once(&d.item).chain(neighbors(d)).enumerate() {
            let (x, y) = position(i, count);
            frame = frame.child(
                div()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .ml(px(-NODE_W / 2.))
                    .mt(px(-NODE_H / 2.))
                    .w(px(NODE_W))
                    .h(px(NODE_H))
                    .child(self.graph_node(item, i == 0, cx)),
            );
        }
        frame
    }

    fn edges(&self, side: usize, len: usize, cx: &mut Context<Self>) -> AnyElement {
        let list = column()
            .relative()
            .flex_1()
            .h_full()
            .justify_center()
            .overflow_hidden();
        if len == 0 {
            return list.into_any_element();
        }
        list.child(
            uniform_list(
                if side == 0 { "incoming" } else { "outgoing" },
                len,
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    let Some(d) = app.graph_details() else {
                        return Vec::new();
                    };
                    let items = if side == 0 {
                        &d.prerequisites
                    } else {
                        &d.dependents
                    };
                    range
                        .filter_map(|i| items.get(i))
                        .map(|item| {
                            div()
                                .h(px(STEP))
                                .py(px(7.))
                                .child(app.graph_node(item, false, cx))
                        })
                        .collect()
                }),
            )
            .h(px(STEP * len as f32))
            .max_h_full()
            .track_scroll(&self.edges_scroll[side]),
        )
        .child(
            Scrollbar::vertical(&self.edges_scroll[side])
                .id(("edges-scroll", side))
                .mode(ScrollbarMode::Always),
        )
        .into_any_element()
    }

    fn lines(&self, side: usize, len: usize, gap: f32) -> impl IntoElement + use<> {
        let scroll = self.edges_scroll[side].clone();
        let p = self.palette;
        let focus = self.index().and_then(|i| {
            let split = self.graph_details()?.prerequisites.len();
            if side == 0 {
                (i < split).then_some(i)
            } else {
                i.checked_sub(split)
            }
        });
        canvas(
            |_, _, _| {},
            move |bounds, _, window, _| {
                let x = bounds.origin.x;
                let right = x + bounds.size.width;
                let center = x + bounds.size.width * 0.5;
                let top = bounds.origin.y;
                let bottom = top + bounds.size.height;
                let mid = top + bounds.size.height * 0.5;
                let offset = scroll.0.borrow().base_handle.offset().y;
                let y0 = mid - bounds.size.height.min(px(STEP * len as f32)) * 0.5 + offset;
                let first = (f32::from(-offset) / STEP).floor() as usize;
                let visible = (f32::from(bounds.size.height) / STEP).ceil() as usize + 1;
                for i in first..len.min(first + visible) {
                    let y = y0 + px((i as f32 + 0.5) * STEP);
                    let Some(y) = visible_anchor(y.into(), top.into(), bottom.into()).map(px)
                    else {
                        continue;
                    };
                    let (from, to) = if side == 0 { (y, mid) } else { (mid, y) };
                    let selected = focus == Some(i);
                    let mut line = PathBuilder::stroke(px(if selected { 1.4 } else { 1. }));
                    line.move_to(point(x, from));
                    line.cubic_bezier_to(
                        point(right - px(3.), to),
                        point(center, from),
                        point(center, to),
                    );
                    line.move_to(point(right - px(8.), to - px(4.)));
                    line.line_to(point(right - px(2.), to));
                    line.line_to(point(right - px(8.), to + px(4.)));
                    if let Ok(path) = line.build() {
                        window.paint_path(
                            path,
                            if selected {
                                p.accent.gpui()
                            } else {
                                p.muted.gpui_alpha(0.62)
                            },
                        );
                    }
                }
            },
        )
        .w(px(gap))
        .flex_none()
        .h_full()
    }

    pub(super) fn graph(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let mut pane = column()
            .relative()
            .flex_1()
            .items_center()
            .overflow_hidden()
            .child(graph_paper::dots());
        let Some(d) = self.graph_details() else {
            return pane
                .justify_center()
                .gap_3()
                .child(
                    self.muted(
                        self.detail_error
                            .clone()
                            .unwrap_or_else(|| "正在读取工作项依赖…".into()),
                    ),
                )
                .child(button("graph-back", "返回  Esc", Back))
                .child(div().flex_1())
                .child(self.page_footer(div()).w_full())
                .into_any_element();
        };
        let n = d.prerequisites.len();
        let m = d.dependents.len();
        // Reserve the hint row, footer and feedback area before placing a ring.
        if n + m <= RING_LIMIT && width >= RING_MIN_W && self.viewport.height >= px(595.) {
            pane = pane.child(
                column()
                    .flex_1()
                    .w_full()
                    .items_center()
                    .justify_center()
                    .child(self.graph_ring(d, cx)),
            );
        } else {
            let gap = (width * 0.075).clamp(18., 60.);
            let node = ((width - 2. * gap - 16.) / 3.).clamp(82., NODE_W);
            let body = row()
                .w_full()
                .max_w(px(NODE_W * 3. + 2. * gap + 16.))
                .px(px(8.))
                .flex_1()
                .min_h_0()
                .gap_0()
                .overflow_hidden()
                .child(self.edges(0, n, cx))
                .child(self.lines(0, n, gap))
                .child(
                    div()
                        .w(px(node))
                        .flex_none()
                        .child(self.graph_node(&d.item, true, cx)),
                )
                .child(self.lines(1, m, gap))
                .child(self.edges(1, m, cx));
            pane = pane.child(body);
        }
        let start = self.grid_start();
        let end = start + chrono::Duration::days(41);
        let range = format!(
            "排期范围  {} – {} · {} / {}",
            start, end, d.item.project, d.item.task
        );
        let mut hint = row().gap_1().child(
            div()
                .id("graph-scope")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(11.))
                .text_color(rgb(colors().muted))
                .child(if n + m == 0 {
                    "暂无直接依赖 · 双击打开工作项".into()
                } else {
                    let action = if self.index().is_some() {
                        "Enter 设为中心"
                    } else {
                        "单击选择"
                    };
                    format!("全图 {} 项 · {action} · 双击打开", n + m + 1)
                })
                .tooltip(move |w, cx| Tooltip::new(range.clone()).build(w, cx)),
        );
        // The objects count describes the entire canvas. The actions, like
        // their gd/gr shortcuts, refer only to the current selection.
        if let Some(d) = self
            .details
            .as_ref()
            .filter(|d| !d.prerequisites.is_empty())
        {
            let n = d.prerequisites.len();
            hint = hint.child(
                button("first", "前置", Prerequisite)
                    .px_1()
                    .text_size(px(12.))
                    .child(caption(format!("{}/{}", n.saturating_sub(d.blockers()), n)))
                    .tooltip(|w, cx| {
                        Tooltip::new("已完成前置 / 全部前置 · 查看首项  gd").build(w, cx)
                    }),
            );
        }
        if let Some(d) = self.details.as_ref().filter(|d| !d.dependents.is_empty()) {
            let m = d.dependents.len();
            hint = hint.child(
                button("first-child", "后续", Dependent)
                    .px_1()
                    .text_size(px(12.))
                    .child(caption(m.to_string()))
                    .tooltip(|w, cx| Tooltip::new("查看后续  gr").build(w, cx)),
            );
        }
        pane.child(self.page_footer(hint).w_full())
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_nodes_stay_connected_until_their_last_pixel_disappears() {
        let r = NODE_H * 0.5;
        assert_eq!(visible_anchor(100., 0., 200.), Some(100.));
        assert_eq!(visible_anchor(200. + r - 6., 0., 200.), Some(197.));
        assert_eq!(visible_anchor(6. - r, 0., 200.), Some(3.));
        assert_eq!(visible_anchor(200. + r, 0., 200.), None);
    }
}
