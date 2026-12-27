//! Shared desktop presentation for daily lists and plan differences.
pub(crate) mod backdrop;
pub(crate) mod graph_paper;
pub(crate) mod time_grid;
pub(crate) use crate::appearance::colors;
use gpui_kit::StatefulInteractiveElement as _;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Background, BoxShadow, Div, ElementId, FontWeight, InteractiveElement as _, ParentElement as _,
    Rgba, Stateful, Styled as _, div, px, rgb, rgba,
};
use mcbtodo_client::model::{Edit, planning::PlanRow};
pub(crate) const HEADER_HEIGHT: f32 = 43.;
pub(crate) const PAGE_BAR: f32 = 45.;
pub(crate) const RAIL_WIDTH: f32 = 224.;
pub(crate) const ICON_RAIL_WIDTH: f32 = 50.;
const SMALL_WINDOW: f32 = 620.;
// On a small canvas the very same navigation opens over its icon column.
// Only an explicit fold is remembered when resizing a window.
// Keep enough room for the work surface. Give the sidebar only the pixels
// gained while resizing; crossing the label threshold never moves the paper.
const WORK_SURFACE: f32 = 924.;
pub(crate) const RAIL_LABELS: f32 = 142.;
pub(crate) const RAIL_DOCK: f32 = WORK_SURFACE + RAIL_LABELS;
pub(crate) const COMPACT_RAIL: f32 = 201.;
const COMPACT_DETAIL: f32 = 246.;

// Use the prototype’s two sets of measurements. Ease the change of density
// over 100 logical pixels so a single resize step never takes a column away.
fn panel_width(viewport: f32, compact: f32, full: f32) -> f32 {
    compact + ((viewport - 1250.) / 100.).clamp(0., 1.) * (full - compact)
}

pub(crate) fn detail_width(width: f32) -> f32 {
    panel_width(width, COMPACT_DETAIL, DETAIL_WIDTH)
}

pub(crate) fn rail_width(window_width: f32, folded: bool) -> f32 {
    if window_width <= SMALL_WINDOW {
        43.
    } else if folded {
        ICON_RAIL_WIDTH
    } else {
        panel_width(window_width, COMPACT_RAIL, RAIL_WIDTH)
            .min((window_width - WORK_SURFACE).max(ICON_RAIL_WIDTH))
    }
}

pub(crate) const GUTTER: f32 = 7.;
pub(crate) const DETAIL_WIDTH: f32 = 278.;

/// The prototype tightens the trailing margin, leaving the bottom inset unchanged.
pub(crate) fn trailing_gutter(viewport: f32) -> f32 {
    if viewport <= SMALL_WINDOW { 4. } else { GUTTER }
}

/// Keep the active field and its resting button at the same coordinates.
pub(crate) fn search_bounds(width: f32) -> (f32, f32) {
    // Between the 64%, 48% and desktop sizes, let the margins catch up
    // before growing again. Neither focus nor a one-pixel resize moves tools.
    let narrow = (width * 0.64).min(371.);
    let medium = (width * 0.48).min(438.);
    let field = narrow.max(medium).max(width * 0.36).min(620.);
    let offset = ((width - 1050.) / 300.).clamp(0., 1.) * width * 0.01;
    ((width - field) / 2. + offset, field)
}

// The input never moves when results open, even on the smallest supported window.
pub(crate) fn search_popup_bounds(width: f32) -> (f32, f32) {
    let (x, field) = search_bounds(width);
    let panel = field.max(420.).min((width - 32.).max(0.));
    let left = (x + (field - panel) / 2.).clamp(12., (width - panel - 12.).max(12.));
    (left, panel)
}

pub(crate) fn search_field(width: f32, active: bool) -> Div {
    let (x, size) = search_bounds(width);
    row()
        .absolute()
        .left(px(x))
        .top(px(7.))
        .w(px(size))
        .h(px(29.))
        .occlude()
        .px_2()
        .rounded(px(7.))
        .border_1()
        .border_color(rgb(if active {
            colors().focus
        } else {
            colors().border
        }))
        .bg(rgb(colors().field))
        .child(crate::icons::icon(
            crate::icons::Icon::Find,
            colors().accent,
        ))
}

pub(crate) fn search_panel(width: f32) -> Div {
    let (x, size) = search_popup_bounds(width);
    column()
        .absolute()
        .left(px(x))
        .top(px(HEADER_HEIGHT))
        .w(px(size))
        .occlude()
        .rounded(px(11.))
        .border_1()
        .border_color(rgb(colors().border))
        .shadow(flyout_shadow())
        .bg(popup_surface())
}

#[cfg(test)]
#[test]
fn search_stays_anchored_across_the_old_breakpoint() {
    let (x, field) = search_bounds(480.);
    assert!((x - 86.4).abs() < 0.01 && (field - 307.2).abs() < 0.01);
    for width in 480..=2048 {
        let width = width as f32;
        let (x, field) = search_bounds(width);
        let (left, panel) = search_popup_bounds(width);
        assert!(x >= left && x + field <= left + panel + 0.001);
        assert!(left >= 12. && left + panel <= width - 12.);
        let (next_left, next_size) = search_popup_bounds(width + 1.);
        assert!((next_left - left).abs() <= 1. && (next_size - panel).abs() <= 1.);
    }
}

pub(crate) fn search_button(
    id: &'static str,
    prompt: &'static str,
    width: f32,
    viewport: f32,
) -> Stateful<Div> {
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
        .when(viewport > SMALL_WINDOW, |b| {
            b.child(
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
        })
}

fn shade(y: f32, blur: f32, alpha: u32) -> BoxShadow {
    BoxShadow::new(px(0.), px(y), rgba(colors().shadow << 8 | alpha).into()).blur_radius(px(blur))
}

pub(crate) fn paper_shadow() -> Vec<BoxShadow> {
    vec![shade(2., 6., 0x11)]
}

pub(crate) fn flyout_shadow() -> Vec<BoxShadow> {
    if colors().shadow_strength > 1 {
        vec![shade(11., 36., 0x55)]
    } else {
        vec![shade(11., 36., 0x13), shade(2., 6., 0x0b)]
    }
}

pub(crate) fn popup_surface() -> Rgba {
    rgb(colors().panel)
}

pub(crate) fn primary_surface() -> Background {
    rgb(colors().ink).into()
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
        .bg(popup_surface())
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
    let label = label.into();
    let base = clickable(id).px_3().border_1();
    #[cfg(target_os = "android")]
    let base = base
        .role(gpui_kit::accesskit::Role::Button)
        .aria_label(label.clone());
    let base = base.child(label);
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
    let button = control(label);
    #[cfg(target_os = "android")]
    let button = button
        .role(gpui_kit::accesskit::Role::Button)
        .aria_label(label)
        .aria_selected(active);
    button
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
    Archived,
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
        ProgressMark::Archived => icon_at(Icon::Folder, c.muted, 13.),
    }
}

/// All inspector shells keep their title and dismissal control outside
/// the scrolling content, even when presented as a temporary sheet.
pub(crate) fn inspector_header(label: impl Into<String>) -> Div {
    row()
        .h(px(PAGE_BAR))
        .px(px(15.))
        .gap(px(7.))
        .flex_none()
        .border_b_1()
        .border_color(rgb(colors().border))
        .child(
            title(label)
                .text_size(px(12.))
                .flex_1()
                .min_w_0()
                .truncate(),
        )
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

// GPUI clips child layers to a rectangle, even when the parent is rounded.
// Finish the four inside corners after the scroll surfaces, before any sheet.
// The canvas has no hitbox and covers only the paper's 1px inset.
pub(crate) fn paper_corners() -> Div {
    use gpui_kit::{ParentElement as _, PathBuilder, canvas, point};
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| (),
            |bounds, _, window, _| {
                let c = colors();
                let mut mask = PathBuilder::fill();
                let mut rim = PathBuilder::stroke(px(1.));
                for (corner, sx, sy) in [
                    (bounds.origin, 1., 1.),
                    (bounds.top_right(), -1., 1.),
                    (bounds.bottom_left(), 1., -1.),
                    (bounds.bottom_right(), -1., -1.),
                ] {
                    let offset = |x: f32, y: f32| corner + point(px(sx * x), px(sy * y));
                    mask.move_to(corner);
                    for i in 0..=12 {
                        let angle = std::f32::consts::FRAC_PI_2 * (i as f32 / 12.);
                        let (y, x) = angle.sin_cos();
                        let p = offset(9. - 9.5 * x, 9. - 9.5 * y);
                        mask.line_to(p);
                        if i == 0 {
                            rim.move_to(p)
                        } else {
                            rim.line_to(p)
                        }
                    }
                    mask.close();
                }
                if let Ok(path) = mask.build() {
                    window.paint_path(path, rgb(c.bg));
                }
                if let Ok(path) = rim.build() {
                    window.paint_path(path, rgb(c.border));
                }
            },
        )
        .size_full(),
    )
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
