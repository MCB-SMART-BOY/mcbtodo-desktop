//! Direct dependencies, with a scrollable layout for large neighborhoods.
use super::*;
use gpui_kit::{PathBuilder, canvas, component::tooltip::Tooltip, point, relative};

use graph_paper::{NODE_H, NODE_W};
const STEP: f32 = NODE_H + 14.;
use graph_paper::{BOX_H, BOX_W, RING_LIMIT, RING_MIN_W, connectors, position};

impl WorkspaceApp {
    fn block_label(&self, id: Id) -> String {
        let selected = self
            .history
            .iter()
            .rev()
            .find_map(|(_, location)| match location {
                Location::Day(Some(key)) | Location::Board(2, Some(key))
                    if location.id() == Some(id) =>
                {
                    self.rows()
                        .iter()
                        .map(|&i| &self.cache.calendar()[i])
                        .find(|row| row.kind == CalendarKind::TimeBlock && Slot::from(*row) == *key)
                }
                _ => None,
            });
        if let Some(row) = selected.or_else(|| {
            self.schedule
                .blocks
                .get(&id)
                .map(|&i| &self.cache.calendar()[i])
        }) && let Occurrence::Span(Span::DateTimeSpan(span)) = row.occurrence
        {
            if span.start().with_timezone(&self.timezone).date_naive()
                != span.end().with_timezone(&self.timezone).date_naive()
            {
                return time_text(row, self.timezone);
            }
            return format!(
                "{}   {}",
                span.start().with_timezone(&self.timezone).format("%m-%d"),
                time_text(row, self.timezone)
            );
        }
        "本期未排时间块".into()
    }

    fn graph_node(&self, item: &WorkSummary, root: bool, cx: &mut Context<Self>) -> AnyElement {
        let c = colors();
        let id = item.id;
        let focused = !root
            && matches!(self.location, Location::Graph { edge: Some(edge), .. } if edge == id);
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
            .bg(rgb(if root { c.soft } else { c.card }))
            .shadow(graph_paper::node_shadow(1.))
            .border_1()
            .border_color(rgb(if root {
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
                    .child(item.title.clone()),
            )
            .child(caption(block).text_size(px(11.)).truncate());
        if root {
            return card
                .cursor_pointer()
                .on_click(|event, w, cx| {
                    if event.click_count() == 2 {
                        w.dispatch_action(Work.boxed_clone(), cx);
                    }
                })
                .into_any_element();
        }
        card.cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)).border_color(rgb(colors().accent)))
            .on_click(
                cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                    if let Location::Graph { edge, .. } = &mut app.location {
                        *edge = Some(id);
                        if event.click_count() == 2 {
                            app.show_graph(id, cx);
                        } else {
                            cx.notify();
                        }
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
                    let Some(d) = app.details.as_ref() else {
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
        .into_any_element()
    }

    fn lines(&self, side: usize, len: usize, gap: f32) -> impl IntoElement + use<> {
        let scroll = self.edges_scroll[side].clone();
        let p = self.palette;
        let focus = self.index().and_then(|i| {
            let split = self.details.as_ref()?.prerequisites.len();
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
                    if y < top || y > bottom {
                        continue;
                    }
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

    pub(super) fn graph(&self, docked: bool, cx: &mut Context<Self>) -> AnyElement {
        let mut pane = column()
            .relative()
            .flex_1()
            .items_center()
            .overflow_hidden()
            .child(graph_paper::dots());
        let Some(d) = self.details.as_ref() else {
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
                .into_any_element();
        };
        let n = d.prerequisites.len();
        let m = d.dependents.len();
        let width = f32::from(self.content_width()) - if docked { shell::INSPECTOR } else { 0. };
        // Reserve the hint row, footer and feedback area before placing a ring.
        if n + m <= RING_LIMIT && width >= RING_MIN_W && self.viewport.height >= px(595.) {
            pane = pane.child(self.graph_ring(d, cx));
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
        let mut hint = row().w_full().flex_none().h(px(40.)).px_2().gap_1().child(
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
                    format!("单击选择 · 双击打开 · {} 个对象", n + m + 1)
                })
                .tooltip(move |w, cx| Tooltip::new(range.clone()).build(w, cx)),
        );
        if n > 0 {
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
        if m > 0 {
            hint = hint.child(
                button("first-child", "后续", Dependent)
                    .px_1()
                    .text_size(px(12.))
                    .child(caption(m.to_string()))
                    .tooltip(|w, cx| Tooltip::new("查看后续  gr").build(w, cx)),
            );
        }
        if !self.inspector_visible() {
            hint = hint.child(self.pane_button());
        }
        pane.child(hint).into_any_element()
    }
}
