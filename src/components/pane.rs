//! Shared frame for destinations, local selections, object details.
//! The page supplies one scroll viewport between the fixed header and footer.
use super::*;
use crate::icons::{Icon, icon};
use gpui_kit::component::tooltip::Tooltip;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Role {
    Global,
    List,
    Inspect,
}

/// A pin belongs to the panel, never to the selected item. A transient
/// request is valid only in the presentation where the user made it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inspector {
    pinned: bool,
    temporary: Option<bool>,
}

impl Inspector {
    pub(crate) fn new(pinned: bool) -> Self {
        Self {
            pinned,
            temporary: None,
        }
    }

    pub(crate) fn pinned(&self) -> bool {
        self.pinned
    }

    pub(crate) fn visible(&self, can_dock: bool) -> bool {
        (can_dock && self.pinned) || self.temporary == Some(can_dock)
    }

    pub(crate) fn toggle(&mut self, can_dock: bool) {
        if !self.visible(can_dock) {
            self.temporary = Some(can_dock);
        } else if can_dock {
            self.dismiss();
        } else {
            self.clear_temporary();
        }
    }

    pub(crate) fn toggle_pin(&mut self) {
        self.pinned = !self.pinned;
        // Unpinning leaves the current inspector available until dismissed.
        self.temporary = (!self.pinned).then_some(true);
    }

    pub(crate) fn dismiss(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn clear_temporary(&mut self) {
        self.temporary = None;
    }

    pub(crate) fn fit(&mut self, can_dock: bool) {
        if self.temporary != Some(can_dock) {
            self.clear_temporary();
        }
    }
}

/// Presentation only. The element owns its full hit area immediately.
/// GPUI skips the transition entirely when the user requests reduced motion.
pub(crate) fn appear<E: gpui_kit::IntoElement + gpui_kit::Styled + 'static>(
    id: &'static str,
    view: E,
) -> impl gpui_kit::IntoElement {
    use gpui_kit::{Animation, AnimationExt};
    view.with_animation(
        id,
        Animation::new(std::time::Duration::from_millis(115)),
        |view, t| view.opacity(0.60 + 0.40 * t),
    )
}

pub(crate) const LIST_SPLIT: f32 = 640.;

pub(crate) fn rail(width: f32, visible: bool, compact: bool) -> f32 {
    if visible && width > SMALL_WINDOW {
        rail_width(width, compact)
    } else {
        0.
    }
}

pub(crate) fn paper_inset(width: f32) -> f32 {
    trailing_gutter(width) + 2.
}

pub(crate) fn work_area(width: f32, rail: f32) -> Div {
    // The layout reserves one gutter in total. Without a rail divide that
    // allowance between both edges rather than charging it twice.
    let gap = trailing_gutter(width);
    let leading = if rail == 0. { (gap / 2.).floor() } else { 0. };
    row()
        .items_stretch()
        .gap_0()
        .flex_1()
        .min_h_0()
        .pl(px(leading))
        .pr(px(gap - leading))
        .pb(px(GUTTER))
}

pub(crate) fn paper() -> Div {
    row()
        .relative()
        .gap_0()
        .items_stretch()
        .flex_1()
        .min_w_0()
        .rounded(px(10.))
        .overflow_hidden()
        .border_1()
        .border_color(rgb(colors().border))
        .bg(rgb(colors().panel))
}

pub(crate) fn scroll(id: impl Into<ElementId>) -> Stateful<Div> {
    column().id(id).flex_1().overflow_y_scroll()
}

pub(crate) const ROW_HEIGHT: f32 = if cfg!(target_os = "android") {
    44.
} else {
    36.
};
pub(crate) const SUMMARY_HEIGHT: f32 = 56.;

pub(crate) fn list_width(viewport: f32) -> f32 {
    // 232 at 910, 234 at 1066, 240 at 1360 and 254 at 1440.
    232. + ((viewport - 976.) / 45.).clamp(0., 8.).round()
        + ((viewport - 1360.) * 0.175).clamp(0., 14.).round()
}

/// A visible list uses the whole paper in single-column mode. An
/// automatic collapse never changes the user's preference.
pub(crate) fn list_span(viewport: f32, paper: f32, visible: bool) -> f32 {
    if !visible {
        0.
    } else if paper < LIST_SPLIT {
        paper
    } else {
        list_width(viewport)
    }
}

pub(crate) fn toggle_hidden<K: Eq + std::hash::Hash>(
    hidden: &mut std::collections::HashSet<K>,
    key: K,
) {
    if !hidden.remove(&key) {
        hidden.insert(key);
    }
}

pub(crate) fn frame(role: Role, width: f32) -> Div {
    let c = colors();
    let pane = column()
        .relative()
        .flex_none()
        .w(px(width))
        .overflow_hidden()
        .border_color(rgb(c.border));
    match role {
        Role::Global => pane.bg(rgb(c.bg)).border_r_1(),
        Role::List => pane.border_r_1().bg(rgb(c.panel)),
        Role::Inspect => pane.border_l_1().bg(rgb(c.panel)),
    }
}

// Dismiss on a complete click inside the scrim. A mouse-down handler on
// the panel's exterior would also dispatch that press to the page underneath.
pub(crate) fn overlay() -> Div {
    row().absolute().inset_0().items_stretch().gap_0().occlude()
}

pub(crate) fn scrim(id: &'static str) -> Stateful<Div> {
    div().id(id).flex_1().bg(gpui_kit::rgba(colors().scrim))
}

pub(crate) fn bar() -> Div {
    row()
        .flex_none()
        .min_w_0()
        .h(px(PAGE_BAR))
        .pl(px(17.))
        .pr(px(10.))
        .gap(px(7.))
        .border_b_1()
        .border_color(rgb(colors().border))
}

pub(crate) fn rescan(id: &'static str) -> Stateful<Div> {
    control(id)
        .child(icon(Icon::Redo, colors().accent))
        .child("重新检测")
}

pub(crate) fn header(label: impl Into<String>) -> Div {
    bar().child(title(label).flex_1().min_w_0().text_size(px(15.)))
}

const DOCK_HEIGHT: f32 = if cfg!(target_os = "android") {
    52.
} else {
    40.
};

pub(crate) fn body_height(height: f32, dock: &Option<Div>) -> f32 {
    if dock.is_some() {
        height - DOCK_HEIGHT
    } else {
        height
    }
}

/// Reserve space only when a hidden column needs an independent way back.
/// The buttons never overlay the content or participate in composer actions.
pub(crate) fn restore(
    global: Option<Stateful<Div>>,
    list: Option<Stateful<Div>>,
    inspect: Option<Stateful<Div>>,
) -> Option<Div> {
    (global.is_some() || list.is_some() || inspect.is_some()).then(|| {
        controls(
            row().flex_none().h(px(DOCK_HEIGHT)).px(px(7.)),
            global,
            list,
            div(),
            inspect,
        )
    })
}

/// Keep navigation and list at the leading edge, details at the trailing
/// edge. An existing action bar can use the middle without a second row.
pub(crate) fn controls(
    bar: Div,
    global: Option<Stateful<Div>>,
    list: Option<Stateful<Div>>,
    middle: Div,
    inspect: Option<Stateful<Div>>,
) -> Div {
    bar.children(global)
        .children(list)
        .child(middle.min_w_0().flex_1())
        .children(inspect)
}

pub(crate) fn footer() -> Div {
    row()
        .min_w_0()
        .flex_none()
        .min_h(px(56.))
        .px(px(11.))
        .py(px(6.))
        .gap(px(7.))
}

pub(crate) fn group(label: impl Into<String>) -> Div {
    caption(label)
        .flex_none()
        .truncate()
        .font_weight(FontWeight::MEDIUM)
        .h(px(32.))
        .line_height(px(32.))
        .px(px(9.))
}

pub(crate) fn rule() -> Div {
    div()
        .flex_none()
        .h(px(1.))
        .my(px(10.))
        .bg(rgb(colors().border))
}

pub(crate) fn entry(
    id: impl Into<ElementId>,
    glyph: Icon,
    label: impl Into<String>,
    subtitle: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let c = colors();
    entry_mark(
        id,
        crate::icons::icon_at(glyph, if selected { c.text } else { c.muted }, 15.),
        label,
        subtitle,
        selected,
    )
}

pub(crate) fn entry_inline(
    id: impl Into<ElementId>,
    glyph: Icon,
    label: impl Into<String>,
    subtitle: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let c = colors();
    entry_mark_inline(
        id,
        crate::icons::icon_at(glyph, if selected { c.text } else { c.muted }, 15.),
        label,
        subtitle,
        selected,
    )
}

pub(crate) fn entry_mark_inline(
    id: impl Into<ElementId>,
    mark: impl gpui_kit::IntoElement,
    label: impl Into<String>,
    subtitle: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let label = label.into();
    let marked = crate::reading::inline(&label);
    entry_contents(id, mark, label, marked, subtitle, selected)
}

pub(crate) fn entry_mark(
    id: impl Into<ElementId>,
    mark: impl gpui_kit::IntoElement,
    label: impl Into<String>,
    subtitle: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let label = label.into();
    entry_contents(id, mark, label.clone(), label, subtitle, selected)
}

fn entry_contents(
    id: impl Into<ElementId>,
    mark: impl gpui_kit::IntoElement,
    label: String,
    content: impl gpui_kit::IntoElement,
    subtitle: Option<String>,
    selected: bool,
) -> Stateful<Div> {
    let c = colors();
    let two = subtitle.is_some();
    let h = if two { SUMMARY_HEIGHT } else { ROW_HEIGHT };
    let text = column()
        .flex_1()
        .child(
            div()
                .truncate()
                .text_size(px(13.))
                .line_height(px(20.))
                .when(selected, |d| d.font_weight(FontWeight::MEDIUM))
                .child(content),
        )
        .children(subtitle.map(|sub| caption(sub).line_height(px(18.)).truncate()));
    let line = clickable(id)
        .aria_label(label)
        .aria_selected(selected)
        .min_w_0()
        .w_full()
        .h(px(h))
        .justify_start()
        .px(px(10.))
        .gap(px(9.))
        .text_color(rgb(if selected { c.text } else { c.subtle }))
        .child(mark)
        .child(text);
    if selected {
        line.bg(rgb(c.select))
    } else {
        line.hover(|s| s.bg(rgb(c.hover)))
    }
}

pub(crate) fn fact(label: impl Into<String>, value: impl Into<String>) -> Div {
    row()
        .w_full()
        .min_h(px(32.))
        .flex_none()
        .child(caption(label).flex_none())
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_right()
                .text_size(px(13.))
                .line_height(px(19.))
                .whitespace_normal()
                .child(value.into()),
        )
}

pub(crate) fn toggle(
    id: &'static str,
    role: Role,
    open: bool,
    subject: &'static str,
) -> Stateful<Div> {
    let action = if open { "收起" } else { "展开" };
    let label = format!("{action}{subject}");
    let glyph = match (role, open) {
        (Role::Global, true) => Icon::CloseRail,
        (Role::Global, false) => Icon::OpenRail,
        (Role::List, true) => Icon::CloseList,
        (Role::List, false) => Icon::OpenList,
        (Role::Inspect, true) => Icon::CloseDetails,
        (Role::Inspect, false) => Icon::OpenDetails,
    };
    let c = colors();
    let size = if cfg!(target_os = "android") {
        44.
    } else {
        32.
    };
    control(id)
        .debug_selector(|| id.to_owned())
        .aria_label(label.clone())
        .aria_expanded(open)
        .px_0()
        .size(px(size))
        .occlude()
        .when(!open, |b| {
            b.bg(rgb(c.panel)).border_1().border_color(rgb(c.border))
        })
        .child(icon(glyph, if open { c.accent } else { c.subtle }))
        .tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pins_survive_narrow_sheets_without_opening_them() {
        let mut pane = Inspector::default();
        assert!(!pane.visible(true) && !pane.visible(false));
        pane.toggle(true);
        assert!(pane.visible(true) && !pane.pinned() && !pane.visible(false));
        pane.toggle_pin();
        assert_eq!(pane, Inspector::new(true));
        assert!(!pane.visible(false));
        pane.toggle(false);
        assert!(pane.visible(false));
        pane.toggle(false);
        assert!(!pane.visible(false) && pane.visible(true));
        pane.toggle_pin();
        assert!(!pane.pinned() && pane.visible(true));
        pane.clear_temporary();
        assert!(!pane.visible(true));
        pane.toggle(false);
        assert!(pane.visible(false) && !pane.visible(true));
        pane.fit(true);
        assert!(!pane.visible(false) && !pane.visible(true));
        pane.toggle_pin();
        pane.toggle(false);
        pane.fit(true);
        pane.fit(false);
        assert!(!pane.visible(false) && pane.visible(true));
        pane.dismiss();
        assert_eq!(pane, Inspector::default());
    }

    #[test]
    fn list_does_not_steal_a_calendar_column_at_the_breakpoint() {
        assert_eq!(
            [390., 910., 1066., 1360., 1440., 2000.].map(list_width),
            [232., 232., 234., 240., 254., 254.]
        );
        for width in 390..1800 {
            let x = width as f32;
            assert!(LIST_SPLIT - list_width(x) >= 380.);
            assert_eq!(list_span(x, 390., true), 390.);
            assert_eq!(list_span(x, 900., false), 0.);
            assert!((0. ..=1.).contains(&(list_width(x + 1.) - list_width(x))));
        }
    }
}
