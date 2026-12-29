//! Adapted from e-agent b5b6c93, crates/e-native-ui/src/content/ (MIT).
//! Copyright (c) 2026 Koiro(gloridifice). See THIRD-PARTY-NOTICES.md.
mod bars;
#[cfg(not(target_os = "android"))]
mod mermaid;
mod model;

use super::*;
use gpui_kit::component::{
    chart::{AreaChart, PieChart},
    plot::{
        Curve, axis_gutter,
        label::TEXT_SIZE,
        scale::{Scale, ScaleLinear},
        shape::Line,
    },
};
use gpui_kit::{
    App, Bounds, Hsla, Pixels, Point, SharedString, canvas, linear_color_stop, linear_gradient,
};
use model::Chart;
use model::Kind;

impl Chart {
    fn line_plot(&self, chart: AreaChart<model::Point, SharedString, f64>, accent: Hsla) -> Div {
        let values: Vec<_> = self.points.iter().map(|p| p.value).collect();
        let low = values.iter().copied().fold(0., f64::min);
        let mut high = values.iter().copied().fold(0., f64::max);
        if low == high {
            high = 1.;
        }
        let gutter = px(axis_gutter(px(TEXT_SIZE)));
        let labels = column()
            .flex_none()
            .min_w(px(32.))
            .pr(px(4.))
            .h_full()
            .pb(gutter)
            .justify_between()
            .items_end()
            .text_size(px(TEXT_SIZE))
            .line_height(px(TEXT_SIZE))
            .children((0..=4).map(|i| {
                let tick = high - (high - low) * i as f64 / 4.;
                let label = if tick.abs() < (high - low) * 0.001 {
                    "0".to_owned()
                } else if !(0.1..1_000_000.).contains(&tick.abs()) {
                    format!("{tick:.2e}")
                } else {
                    format!("{tick:.2}")
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned()
                };
                div().child(label)
            }));

        // AreaChart fixes the outline at 1 px. Keep the labels outside both layers
        // so the wider stroke and the native fill/hover share the same plot bounds.
        let stroke = canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let step = bounds.size.width.as_f32() / (values.len() - 1) as f32;
                let width = (step / 10.).min(2.5);
                if width <= 1. {
                    return;
                }
                let y = ScaleLinear::new([low, high], [bounds.size.height.as_f32(), 0.]);
                Line::new()
                    .data(values.into_iter().enumerate())
                    .x(move |(i, _)| Some(step * *i as f32))
                    .y(move |(_, value)| y.tick(value))
                    .curve(Curve::Linear)
                    .stroke(accent)
                    .stroke_width(width)
                    .paint(&bounds, window);
            },
        )
        .absolute()
        .inset_0()
        .bottom(gutter);
        let chart = chart
            .y_domain(low, high)
            .y_padding(0., 0.)
            .fill(linear_gradient(
                180.,
                linear_color_stop(accent.opacity(0.18), 0.),
                linear_color_stop(accent.opacity(0.), 1.),
            ));
        row().size_full().child(labels).child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .h_full()
                .child(stroke)
                .child(chart),
        )
    }

    fn view(&self) -> Div {
        let c = colors();
        let accent: Hsla = rgb(c.accent).into();
        let data = self.points.iter().cloned();
        let plot = match self.kind {
            Kind::Bar => bars::Bars::new(data, accent, rgb(c.text).into()).into_any_element(),
            Kind::Line | Kind::Area => {
                let chart = AreaChart::new(data)
                    .x(|p| p.label.clone())
                    .y(|p| p.value)
                    .linear()
                    .stroke(accent)
                    .x_tick_count(6)
                    .grid(true)
                    .interactive(true)
                    .appear(false);
                if matches!(self.kind, Kind::Line) {
                    self.line_plot(chart, accent).into_any_element()
                } else {
                    chart
                        .y_axis(true)
                        .fill(accent.opacity(0.24))
                        .into_any_element()
                }
            }
            Kind::Pie => {
                let palette = [c.accent, c.positive, c.amber, c.red, c.muted];
                PieChart::new(data)
                    .value(|p| p.value as f32)
                    .label(|p| p.label.clone())
                    .color(move |p| {
                        let mut color: Hsla = rgb(palette[p.index % palette.len()]).into();
                        color.h = (color.h + (p.index / palette.len()) as f32 * 0.137).fract();
                        color
                    })
                    .label_color(rgb(c.text).into())
                    .label_line_color(move |_| rgb(c.muted).into())
                    .interactive(true)
                    .appear(false)
                    .into_any_element()
            }
        };
        let [x, y] = self.axes.clone();
        column()
            .w_full()
            .min_w_0()
            .p(px(12.))
            .rounded_md()
            .bg(rgb(c.card))
            .text_color(rgb(c.muted))
            .text_size(px(12.))
            .child(
                div()
                    .w_full()
                    .pr(px(32.))
                    .truncate()
                    .text_color(rgb(c.text))
                    .child(self.title.clone().unwrap_or_default()),
            )
            .when_some(y, |d, t| d.child(div().truncate().child(t)))
            .child(div().w_full().h(px(248.)).child(plot))
            .when_some(x, |d, t| d.child(div().text_center().truncate().child(t)))
    }
}

enum Plot {
    Series(Chart),
    #[cfg(not(target_os = "android"))]
    Diagram(usize),
}

pub(super) struct Figure {
    pub pos: usize,
    pub body: SharedString,
    plot: Plot,
}

impl Figure {
    pub(super) fn parse(pos: usize, language: &str, raw: &str, body: &str) -> Option<Self> {
        let plot = if language.eq_ignore_ascii_case("echart") {
            Plot::Series(model::parse(raw, body)?)
        } else {
            #[cfg(target_os = "android")]
            return None;
            #[cfg(not(target_os = "android"))]
            {
                if !language.eq_ignore_ascii_case("mermaid")
                    || !model::closed(raw)
                    || !mermaid::eligible(body.trim())
                {
                    return None;
                }
                use std::sync::atomic::{AtomicUsize, Ordering};
                static IDS: AtomicUsize = AtomicUsize::new(1);
                Plot::Diagram(IDS.fetch_add(1, Ordering::Relaxed))
            }
        };
        Some(Figure {
            pos,
            body: body.to_owned().into(),
            plot,
        })
    }

    pub(super) fn draw(&self, _window: &mut Window, _cx: &mut App) -> Div {
        match &self.plot {
            Plot::Series(chart) => chart.view(),
            #[cfg(not(target_os = "android"))]
            Plot::Diagram(id) => mermaid::view(*id, &self.body, _window, _cx),
        }
    }
    pub(super) fn label(&self) -> &'static str {
        match &self.plot {
            Plot::Series(chart) => match chart.kind {
                Kind::Bar => "柱状图",
                Kind::Line => "折线图",
                Kind::Area => "面积图",
                Kind::Pie => "扇形图",
            },
            #[cfg(not(target_os = "android"))]
            Plot::Diagram(_) => "Mermaid",
        }
    }
}

// Notes keep the original Markdown. Editing always opens the original fence,
// even if a diagram engine cannot render it on the current device.
pub(in crate::desk::ui) struct NoteFigure;
impl gpui_kit::base::text::MarkdownPlugin for NoteFigure {
    fn is_block(&self) -> bool {
        true
    }
    fn name(&self) -> &str {
        "note-figure"
    }
    fn parse(
        &self,
        node: &gpui_kit::base::text::markdown_ast::Node,
        ctx: &gpui_kit::base::text::MarkdownParseContext<'_>,
    ) -> Option<gpui_kit::base::text::MarkdownNode> {
        let gpui_kit::base::text::markdown_ast::Node::Code(code) = node else {
            return None;
        };
        let raw = ctx.node_source(node)?;
        let chart = Figure::parse(
            ctx.offset() + code.position.as_ref()?.start.offset,
            code.lang.as_deref()?,
            raw,
            &code.value,
        )?;
        Some(
            gpui_kit::base::text::MarkdownNode::new(self.name(), chart)
                .text(code.value.clone())
                .markdown(raw.to_owned()),
        )
    }
    fn render(
        &self,
        node: &gpui_kit::base::text::MarkdownNode,
        w: &mut Window,
        cx: &mut App,
    ) -> impl IntoElement {
        node.data::<Figure>()
            .expect("only registered for diagram nodes")
            .draw(w, cx)
    }
}
