//! Shared desktop presentation for daily lists and plan differences.
pub(crate) mod graph_paper;
pub(crate) mod time_grid;
pub(crate) use crate::appearance::colors;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Background, BoxShadow, Div, ElementId, FontWeight, InteractiveElement as _, ParentElement as _,
    Rgba, Stateful, Styled as _, div, linear_color_stop, linear_gradient, px, rgb, rgba,
};
use mcbtodo_client::model::{Edit, planning::PlanRow};
pub(crate) const HEADER_HEIGHT: f32 = 43.;
pub(crate) const PAGE_BAR: f32 = 45.;
pub(crate) const RAIL_WIDTH: f32 = 224.;
pub(crate) const ICON_RAIL_WIDTH: f32 = 50.;
// On a small canvas the very same navigation opens over its icon column.
// Only an explicit fold is remembered when resizing a window.
pub(crate) const RAIL_DOCK: f32 = 1050.;

pub(crate) fn rail_width(window_width: f32, folded: bool) -> f32 {
    if folded || window_width < RAIL_DOCK {
        ICON_RAIL_WIDTH
    } else {
        RAIL_WIDTH
    }
}

pub(crate) const GUTTER: f32 = 7.;
pub(crate) const DETAIL_WIDTH: f32 = 278.;

/// Keep the active field and its resting button at the same coordinates.
pub(crate) fn search_bounds(width: f32) -> (f32, f32) {
    let w = (width * 0.36)
        .clamp(235., 620.)
        .min((width - 258.).max(100.));
    let x = (width * 0.51 - w * 0.5).clamp(126., (width - 118. - w).max(126.));
    (x, w)
}

pub(crate) fn search_button(id: &'static str, prompt: &'static str, width: f32) -> Stateful<Div> {
    let c = colors();
    control(id)
        .w(px(width))
        .h(px(29.))
        .px(px(10.))
        .gap_2()
        .rounded(px(7.))
        .bg(rgb(c.panel))
        .border_1()
        .border_color(rgb(c.border))
        .child(crate::icons::icon(crate::icons::Icon::Find, c.muted))
        .child(caption(prompt).flex_1().min_w_0().truncate())
        .child(
            caption(if cfg!(target_os = "macos") {
                "⌘ K"
            } else {
                "Ctrl K"
            })
            .text_size(px(11.))
            .flex_none()
            .px_1()
            .rounded(px(4.))
            .border_1()
            .border_color(rgb(c.rule)),
        )
}

/// Two restrained shadows: local edge contact and a broad ambient penumbra.
/// The GPUI renderer blurs the shadow, not the user's underlying content.
fn elevation(offset: f32, radius: f32, opacity: u32) -> Vec<BoxShadow> {
    let c = colors();
    let shade = |alpha: u32| rgba(c.shadow << 8 | (alpha * c.shadow_strength).min(255));
    vec![
        BoxShadow::new(px(0.), px(1.), shade(opacity / 2).into()).blur_radius(px(3.)),
        BoxShadow::new(px(0.), px(offset), shade(opacity).into())
            .blur_radius(px(radius))
            .spread_radius(px(-2.)),
    ]
}
pub(crate) fn paper_shadow() -> Vec<BoxShadow> {
    elevation(2., 8., 15)
}
pub(crate) fn flyout_shadow() -> Vec<BoxShadow> {
    elevation(9., 28., 36)
}

/// Keep type opaque and nearly cover the background even over a busy calendar.
/// This tint is restricted to overlays. Reading surfaces stay solid.
pub(crate) fn frosted_surface() -> Background {
    let c = colors();
    linear_gradient(
        158.,
        linear_color_stop(rgba(c.overlay << 8 | 0xfa), 0.),
        linear_color_stop(rgba(c.panel << 8 | 0xf4), 1.),
    )
}

pub(crate) fn primary_surface() -> Background {
    let c = colors();
    linear_gradient(
        170.,
        linear_color_stop(
            rgb(if c.focus == c.ink {
                c.ink_hover
            } else {
                c.focus
            }),
            0.,
        ),
        linear_color_stop(rgb(c.ink), 1.),
    )
}

pub(crate) const APP_ICON: &[u8] = include_bytes!("../distro/mcbtodo.png");

/// Keep the full-color launcher mark when the navigation collapses.
pub(crate) fn brand(word: bool) -> Div {
    use gpui_kit::{Image, ImageFormat, img};
    use std::sync::{Arc, LazyLock};

    static MARK: LazyLock<Arc<Image>> =
        LazyLock::new(|| Arc::new(Image::from_bytes(ImageFormat::Png, APP_ICON.to_vec())));
    let badge = row()
        .gap(px(6.))
        .flex_none()
        .child(img(Arc::clone(&MARK)).size(px(26.)).flex_none());
    if word {
        badge.child(
            div()
                .child("mcbtodo")
                .text_size(px(16.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(colors().text)),
        )
    } else {
        badge
    }
}
pub(crate) const WEEK: [&str; 7] = ["一", "二", "三", "四", "五", "六", "日"];

/// The setup and both workspaces inherit the same type scale and surfaces.
pub(crate) fn window_content() -> Div {
    column()
        .size_full()
        .bg(rgb(colors().bg))
        .text_color(rgb(colors().text))
        .font_family("Noto Sans CJK SC")
        .text_size(px(13.))
}
pub(crate) fn dialog(width: f32) -> Div {
    column()
        .rounded(px(12.))
        .shadow(flyout_shadow())
        .border_1()
        .border_color(rgb(colors().border))
        .bg(frosted_surface())
        .w(px((width - 24.).min(630.)))
}

/// Shared dialog geometry. Scroll contents inside the surface on short windows.
pub(crate) fn dialog_surface(id: &'static str) -> Stateful<Div> {
    column()
        .id(id)
        .w(px(430.))
        .max_w_full()
        .max_h(gpui_kit::relative(0.85))
        .overflow_y_scroll()
        .p(px(18.))
        .rounded(px(12.))
        .bg(rgb(colors().panel))
        .border_1()
        .border_color(rgb(colors().border))
        .shadow(flyout_shadow())
        .gap_3()
}

pub(crate) fn dialog_overlay(panel: Stateful<Div>) -> Div {
    div()
        .absolute()
        .inset_0()
        .occlude()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(rgba(colors().scrim))
        .child(panel)
}

pub(crate) fn clickable(id: impl Into<ElementId>) -> Stateful<Div> {
    row()
        .id(id)
        .h(px(32.))
        .flex_none()
        .justify_center()
        // Prototype `button`: 6px radius.
        .rounded(px(6.))
        .cursor_pointer()
        .active(|s| s.border_color(rgb(colors().edge)))
}

pub(crate) fn caption(label: impl Into<String>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(colors().muted))
        .child(label.into())
}

/// Apply exactly one hover style. GPUI rejects stacked hover handlers.
pub(crate) fn action_button(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    emphasized: bool,
) -> Stateful<Div> {
    let base = clickable(id).px_3().border_1().child(label.into());
    if emphasized {
        primary(base)
    } else {
        base.bg(rgb(colors().panel))
            .border_color(rgb(colors().border))
            .hover(|s| s.bg(rgb(colors().hover)).border_color(rgb(colors().edge)))
    }
}
pub(crate) fn button(id: impl Into<ElementId>, label: impl Into<String>) -> Stateful<Div> {
    action_button(id, label, false)
}
pub(crate) fn primary_button(id: impl Into<ElementId>, label: impl Into<String>) -> Stateful<Div> {
    action_button(id, label, true)
}
pub(crate) fn primary(button: Stateful<Div>) -> Stateful<Div> {
    button
        .h(px(34.))
        .px(px(12.))
        .shadow(elevation(1., 4., 19))
        .bg(primary_surface())
        .text_color(rgb(colors().inverse))
        .border_color(rgb(colors().ink))
        .font_weight(FontWeight::MEDIUM)
        .hover(|s| {
            s.bg(rgb(colors().ink_hover))
                .border_color(rgb(colors().ink_hover))
        })
}

pub(crate) fn control(id: impl Into<ElementId>) -> Stateful<Div> {
    // Prototype `button`: 6px 9px padding, sub colour, hover lifts to the
    // hover tone with text colour.
    clickable(id)
        .px(px(9.))
        .gap(px(7.))
        .text_color(rgb(colors().muted))
        .hover(|s| s.bg(rgb(colors().hover)).text_color(rgb(colors().text)))
}
pub(crate) fn outline(id: impl Into<ElementId>) -> Stateful<Div> {
    control(id).border_1().border_color(rgb(colors().border))
}

pub(crate) fn segments() -> Div {
    row()
        .flex_none()
        .rounded(px(7.))
        .p(px(2.))
        .bg(rgb(colors().soft))
        .gap_0p5()
        .border_1()
        .border_color(rgb(colors().border))
}
pub(crate) fn segment(label: &'static str, active: bool, width: f32) -> Stateful<Div> {
    control(label)
        .h(px(26.))
        .w(px(width))
        .px_0()
        .rounded(px(4.))
        .text_size(px(12.))
        .text_color(rgb(colors().subtle))
        .when(active, |b| {
            b.bg(rgb(colors().hover))
                .text_color(rgb(colors().text))
                .font_weight(FontWeight::MEDIUM)
        })
        .child(label)
}

pub(crate) fn row() -> Div {
    div().flex().items_center().gap_2()
}
pub(crate) fn column() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}
/// The two stores expose different task states but share the same list geometry.
pub(crate) fn work_line(id: impl Into<ElementId>, selected: bool) -> Stateful<Div> {
    let c = colors();
    let line = row()
        .id(id)
        .w_full()
        .h(px(42.))
        .flex_none()
        .min_w_0()
        .gap(px(11.))
        .px(px(17.))
        .text_size(px(12.))
        .cursor_pointer()
        .border_b_1()
        .border_color(rgb(c.rule));
    if selected {
        line.bg(rgb(c.select))
    } else {
        line.hover(|s| s.bg(rgb(colors().hover)))
    }
}

pub(crate) enum ProgressMark {
    Open,
    Blocked,
    Started,
    Review,
    Completed,
    Cancelled,
}

pub(crate) fn progress_mark(mark: ProgressMark) -> Div {
    use crate::icons::{Icon, icon_at};
    let c = colors();
    let ink = rgb(c.muted);
    let circle = div()
        .size(px(13.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .border(px(1.5))
        .border_color(ink);
    match mark {
        ProgressMark::Open => circle,
        ProgressMark::Blocked => circle.child(div().w(px(6.)).h(px(1.)).bg(ink)),
        ProgressMark::Started => circle
            .justify_start()
            .child(div().w(px(5.)).h(px(10.)).rounded_l(px(5.)).bg(ink)),
        ProgressMark::Review => circle.child(div().size(px(5.)).rounded_full().bg(ink)),
        ProgressMark::Completed => circle.bg(ink).child(icon_at(Icon::Check, c.panel, 10.)),
        ProgressMark::Cancelled => circle.child(icon_at(Icon::Close, c.muted, 10.)),
    }
}

pub(crate) fn title(label: impl Into<String>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(20.))
        .truncate()
        .child(label.into())
}
pub(crate) fn mono(label: impl Into<String>) -> Div {
    div()
        .font_family("Maple Mono NF CN")
        .text_size(px(13.))
        .truncate()
        .child(label.into())
}
pub(crate) fn chip(label: impl Into<String>, color: Rgba) -> Div {
    let mut tint = color;
    tint.a = 0.08;
    let c = colors();
    let tint = if color == rgb(c.red) {
        rgb(c.error_fill)
    } else if color == rgb(c.amber) {
        rgb(c.amber_fill)
    } else if color == rgb(c.accent) {
        rgb(c.event_fill)
    } else if color == rgb(c.info) {
        rgb(c.info_fill)
    } else {
        tint
    };
    div()
        .flex_none()
        .bg(tint)
        .px_2()
        .py_0p5()
        .rounded(px(4.))
        .text_color(color)
        .text_size(px(12.))
        .child(label.into())
}
pub(crate) fn action_label(edit: &Edit) -> &'static str {
    match edit {
        Edit::Create { .. } => "新建工作",
        Edit::Schedule {
            replace: Some(_), ..
        } => "移动",
        Edit::Schedule { .. } => "新增时段",
        Edit::Unschedule { .. } => "取消时段",
        Edit::Rename { .. } => "改标题",
        Edit::Due { .. } => "改截止",
        Edit::Dependency { add: true, .. } => "添加前置",
        Edit::Dependency { add: false, .. } => "解除前置",
        _ => "变更",
    }
}

pub(crate) fn changes(r: &PlanRow, undo: bool) -> (&str, &str) {
    if undo && r.selected {
        (&r.after, &r.before)
    } else {
        (&r.before, &r.after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_action_owns_exactly_one_hover_handler() {
        let _ = primary_button("save", "保存");
        let _ = primary(clickable("confirm").child("确认"));
        let _ = button("apply", "应用");
    }
}
