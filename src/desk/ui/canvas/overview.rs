//! A time axis across all visible work. The original card graph is kept for local inspection.
use super::*;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{AppContext as _, DragMoveEvent, MouseMoveEvent, Pixels, Point, ScrollEvent, point};
use std::{cell::Cell, rc::Rc};
mod layout;
mod paint;
mod projection;
mod selection;
use layout::Chart;

fn tint(family: usize) -> u32 {
    let c = colors();
    let palette = [c.info, c.jade, c.violet, c.amber, c.accent, c.positive];
    palette[family % palette.len()]
}
type Vec2 = Point<Pixels>;
#[derive(Clone, PartialEq)]
pub(super) struct State {
    enabled: bool,
    selected: Option<Id>,
    hover: Option<Id>,
    zoom: f32,
    offset: Vec2,
}
impl Default for State {
    fn default() -> Self {
        Self {
            enabled: true,
            selected: None,
            hover: None,
            zoom: 1.,
            offset: Vec2::default(),
        }
    }
}

impl State {
    fn pan(&mut self, delta: Vec2, size: Vec2) {
        let min = size * (1. - self.zoom);
        self.offset += delta;
        self.offset.x = self.offset.x.clamp(min.x, px(0.));
        self.offset.y = self.offset.y.clamp(min.y, px(0.));
        self.hover = None;
    }
    fn scale(&mut self, ratio: f32, pivot: Vec2, size: Vec2) {
        let next = (self.zoom * ratio).clamp(1., 20.);
        self.offset = pivot + (self.offset - pivot) * (next / self.zoom);
        self.zoom = next;
        self.pan(Vec2::default(), size);
    }
}
impl Lens {
    pub(in crate::desk) fn open_overview(&mut self) {
        self.overlay = false;
        self.forget_trial();
        self.recenter();
        self.list = Some(false);
        self.map = State::default();
    }
    pub(in crate::desk) fn overview(&self) -> bool {
        self.map.enabled && !self.overlay
    }
}
struct Slide(Cell<Vec2>);
struct Grab;
impl Render for Grab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.)).cursor_grabbing()
    }
}

impl Workbench {
    pub(in crate::desk::ui) fn show_local_graph(&mut self, cx: &mut Context<Self>) {
        self.canvas_change(
            |lens| {
                lens.recenter();
                lens.list = Some(false);
                lens.map = State {
                    enabled: false,
                    ..Default::default()
                };
            },
            cx,
        );
    }
    fn change_map(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut State, Vec2)) {
        let size = self.nav.graph_viewport.bounds().size;
        f(&mut self.nav.canvas.map, point(size.width, size.height));
        cx.notify();
    }

    pub(super) fn scope_overview(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let data = self.overview_rows();
        let Some(rows) = data.filter(|rows| !rows.is_empty()) else {
            return self.overview_empty(width, data.is_none(), cx);
        };
        let focus = self.map_focus(rows);
        let as_list = self.nav.canvas.list(width);
        let c = colors();
        let narrow = width < 850.;
        let gutter = if width > 1120. {
            252.
        } else if width > 720. {
            184.
        } else {
            112.
        };
        let axis_h = 36.;
        let footer_h = if narrow { 76. } else { 67. };
        let map_w = (width - gutter - 3.).max(100.);
        let map_h =
            (height - PAGE_BAR * if narrow { 2. } else { 1. } - axis_h - footer_h - 4.).max(80.);
        let chart = Rc::new(Chart::from_rows(&self.shown, rows, map_w, map_h));
        let lens = &self.nav.canvas.map;
        let z = lens.zoom;
        let mut state = lens.clone();
        state.pan(Vec2::default(), point(px(map_w), px(map_h)));
        let offset = state.offset;
        let counts = format!(
            "{} 项工作  ·  {} 条依赖",
            chart.nodes.len(),
            chart.links.len()
        );
        let modes = self.analysis_modes(Analysis::Work, width, cx);
        let bar = row()
            .id("overview-tools")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap_2()
            .child(
                chrome::segments()
                    .child(
                        chrome::segment("全图", !as_list, 44.)
                            .on_click(cx.listener(|a, _, _, cx| a.show_map_list(false, cx))),
                    )
                    .child(
                        chrome::segment("局部", false, 44.)
                            .on_click(cx.listener(|a, _, w, cx| a.inspect_map_selection(w, cx))),
                    )
                    .child(
                        chrome::segment("列表", as_list, 44.)
                            .on_click(cx.listener(|a, _, _, cx| a.show_map_list(true, cx))),
                    ),
            )
            .child(caption(counts).flex_none().text_color(rgb(c.text)))
            .child(div().flex_1())
            .when(!as_list, |bar| {
                bar.child(control("scope-zoom-out").child("−").on_click(
                    cx.listener(|a, _, _, cx| a.change_map(cx, |s, v| s.scale(0.625, v * 0.5, v))),
                ))
                .child(caption(format!("{:.0}%", z * 100.)).flex_none())
                .child(control("scope-zoom-in").child("＋").on_click(
                    cx.listener(|a, _, _, cx| a.change_map(cx, |s, v| s.scale(1.6, v * 0.5, v))),
                ))
                .child(
                    control("scope-fit")
                        .child("适配")
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.change_map(cx, |s, _| {
                                s.offset = Vec2::default();
                                s.zoom = 1.;
                                s.hover = None;
                            })
                        })),
                )
            });
        let mut panel = column().flex_1().min_h_0().overflow_hidden();
        if narrow {
            panel = panel
                .child(self.toolbar(width, Some(modes), cx))
                .child(pane::bar().px_2().child(bar));
        } else {
            panel = panel.child(self.toolbar(
                width,
                Some(row().flex_1().min_w_0().child(modes).child(bar)),
                cx,
            ));
        }
        if as_list {
            return panel.child(self.overview_list(rows, focus.item.id, cx));
        }
        let mut top = div()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden();
        for (x, label) in &chart.ticks {
            let dx = x * z + f32::from(offset.x);
            if dx >= 0. && dx <= map_w {
                top = top.child(
                    caption(label.clone())
                        .absolute()
                        .left(px((dx + 4.).min(map_w - 40.)))
                        .top(px(9.))
                        .text_size(px(12.)),
                );
            }
        }
        let strip = row()
            .h(px(axis_h))
            .flex_none()
            .border_b_1()
            .border_color(rgb(c.rule))
            .child(
                caption(format!("归属范围   {}", chart.bands.len()))
                    .w(px(gutter))
                    .pl_3()
                    .flex_none(),
            )
            .child(top);
        let mut labels = div()
            .relative()
            .w(px(gutter))
            .h_full()
            .flex_none()
            .border_r_1()
            .border_color(rgb(c.rule))
            .overflow_hidden();
        let mut last_center = px(-30.);
        for (i, b) in chart.bands.iter().enumerate() {
            let center = px((b.y + b.height * 0.5) * z) + offset.y;
            if center < px(-8.) || center > px(map_h + 8.) || center - last_center < px(20.) {
                continue;
            }
            last_center = center;
            let name = b.name.clone();
            labels = labels.child(
                row()
                    .absolute()
                    .id(("scope-band", i))
                    .top(center - px(13.))
                    .h(px(26.))
                    .left(px(0.))
                    .w_full()
                    .px_3()
                    .gap_2()
                    .child(
                        div()
                            .w(px(4.))
                            .h(px(15.))
                            .rounded(px(2.))
                            .flex_none()
                            .bg(rgb(tint(b.family))),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(13.))
                            .child(name.clone()),
                    )
                    .child(caption(b.count.to_string()).text_size(px(12.)).flex_none())
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(name.clone()).build(w, cx)
                    }),
            );
        }
        let locate = |id: Id| {
            chart
                .nodes
                .iter()
                .position(|dot| rows[dot.row].item.id == id)
        };
        let chosen = lens
            .hover
            .and_then(locate)
            .or_else(|| locate(focus.item.id));
        let detail = chosen.map(|i| &rows[chart.nodes[i].row]).unwrap_or(focus);
        let when = layout::start(detail)
            .map(|start| {
                start
                    .with_timezone(&self.shown.zone)
                    .format("%Y/%m/%d  %H:%M")
                    .to_string()
            })
            .unwrap_or_else(|| "未排期".to_owned());
        let desc = column()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                row()
                    .gap_2()
                    .children(
                        self.shown
                            .view
                            .rows
                            .iter()
                            .find(|r| r.item.id == detail.item.id)
                            .map(agenda::state),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(crate::reading::decorated(
                                &format!(
                                    "{}  ·  ",
                                    agenda::scope_name(&self.shown, detail.item.home)
                                ),
                                &detail.item.title,
                                "",
                            )),
                    ),
            )
            .child(
                row()
                    .gap_3()
                    .child(caption(when))
                    .child(
                        caption(format!("前置 {}", detail.requires.len()))
                            .text_color(rgb(c.accent)),
                    )
                    .child(
                        caption(format!("后续 {}", detail.dependents.len()))
                            .text_color(rgb(c.positive)),
                    ),
            );
        let mut footer = row()
            .flex_none()
            .h(px(footer_h))
            .px_4()
            .gap_3()
            .border_t_1()
            .border_color(rgb(c.rule))
            .child(desc);
        if width > 920. {
            footer = footer.child(
                caption("悬停预览   ·   单击选中   ·   双击看局部   ·   Ctrl + 滚轮缩放")
                    .text_size(px(12.)),
            );
        }
        footer = footer.child(
            control("overview-local")
                .child(
                    if self
                        .shown
                        .view
                        .rows
                        .iter()
                        .any(|r| r.item.id == focus.item.id)
                    {
                        "查看局部"
                    } else {
                        "到原归属查看"
                    },
                )
                .on_click(cx.listener(|a, _, w, cx| a.inspect_map_selection(w, cx))),
        );
        let mut paint = div()
            .absolute()
            .left(offset.x)
            .top(offset.y)
            .w(px(map_w * z))
            .h(px(map_h * z))
            .child(paint::paper(chart.clone(), chosen, z));
        let names = chart.labels(rows, map_w * z, map_h * z, z);
        for &(index, rect) in &names {
            let r = &rows[chart.nodes[index].row];
            paint = paint.child(
                div()
                    .absolute()
                    .left(rect.origin.x)
                    .top(rect.origin.y)
                    .w(rect.size.width)
                    .h(rect.size.height)
                    .px_1()
                    .rounded_sm()
                    .bg(rgb(c.panel))
                    .text_size(px(13.))
                    .text_color(rgb(if Some(index) == chosen {
                        c.accent
                    } else {
                        c.text
                    }))
                    .truncate()
                    .child(crate::reading::inline(&r.item.title)),
            );
        }
        // Hit-test against the same snapshot that was used to draw the dots.
        let snapshot = rows.clone();
        let pick = move |app: &Workbench, pos: Vec2| {
            if !app
                .overview_rows()
                .is_some_and(|current| Arc::ptr_eq(current, &snapshot))
            {
                return None;
            }
            let v = pos - app.nav.graph_viewport.bounds().origin - offset;
            if let Some((i, _)) = names.iter().find(|(_, rect)| rect.contains(&v)) {
                return Some(snapshot[chart.nodes[*i].row].item.id);
            }
            let mut best = if z > 2. { 15. } else { 8. };
            let mut hit = None;
            for node in &chart.nodes {
                let dx = (node.x * z - f32::from(v.x)).abs();
                if dx > best {
                    continue;
                }
                let r = dx.hypot(node.y * z - f32::from(v.y));
                if r < best {
                    best = r;
                    hit = Some(snapshot[node.row].item.id);
                }
            }
            hit
        };
        let preview = pick.clone();
        let viewport = div()
            .id("graph-overview")
            .flex_1()
            .h_full()
            .min_w_0()
            .relative()
            .overflow_hidden()
            .track_scroll(&self.nav.graph_viewport)
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, cx| {
                let id = preview(app, e.position);
                if app.nav.canvas.map.hover != id {
                    app.nav.canvas.map.hover = id;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|app, inside, _, cx| {
                if !*inside && app.nav.canvas.map.hover.take().is_some() {
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                if let Some(id) = pick(app, e.position()) {
                    app.select_map_node_id(id, e.click_count() >= 2, w, cx);
                }
            }))
            .on_drag(Slide(Cell::default()), |p, _, w, cx| {
                p.0.set(w.mouse_position());
                cx.new(|_| Grab)
            })
            .on_drag_move(cx.listener(|app, e: &DragMoveEvent<Slide>, _, cx| {
                let delta = e.event.position - e.drag(cx).0.replace(e.event.position);
                app.change_map(cx, |s, v| s.pan(delta, v));
            }))
            .on_scroll(cx.listener(|app, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(32.));
                let pivot = e.position - app.nav.graph_viewport.bounds().origin;
                app.change_map(cx, |s, v| {
                    if e.modifiers.control {
                        s.scale((f32::from(delta.y) / 400.).clamp(-0.3, 0.3).exp(), pivot, v);
                    } else {
                        s.pan(delta, v);
                    }
                });
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|app, e: &gpui_kit::PinchEvent, _, cx| {
                let pivot = e.position - app.nav.graph_viewport.bounds().origin;
                app.change_map(cx, |s, v| s.scale(1. + e.delta, pivot, v));
                cx.stop_propagation();
            }))
            .child(paint);
        panel
            .child(strip)
            .child(row().flex_1().min_h_0().child(labels).child(viewport))
            .child(footer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entering_graph_resets_the_previous_local_lens_on_any_screen() {
        let mut nav = crate::desk::Navigation::default();
        let mut desk = crate::desk::tests::desk();
        nav.canvas.map.enabled = false;
        nav.canvas.overlay = true;
        nav.canvas.list = Some(true);
        nav.canvas.map.selected = Some(Id::from_u128(57));
        nav.switch_view(Mode::Graph, &mut desk);
        assert!(nav.canvas.overview());
        assert!(!nav.canvas.list(320.));
        assert!(nav.canvas.map.selected.is_none());
        nav.canvas.set_list(true);
        assert!(nav.canvas.clear());
        assert!(nav.canvas.overview() && !nav.canvas.list(320.));
    }

    #[test]
    fn zoom_keeps_pivot_fixed_and_fit_resets_pan() {
        let mut map = State::default();
        let viewport = point(px(800.), px(600.));
        let pivot = point(px(220.), px(450.));
        map.scale(2., pivot, viewport);
        assert_eq!(pivot * map.zoom + map.offset, pivot);
        map.pan(point(px(-2000.), px(1500.)), viewport);
        assert_eq!(map.offset, point(px(-800.), px(0.)));
        map.scale(0.125, pivot, viewport);
        assert_eq!(map.zoom, 1.);
        assert_eq!(map.offset, Vec2::default());
    }
}
