//! A window-local destination, kept separate from workspace navigation and history.
use super::chat::{composer::agent_label, rule, section};
use super::*;
use crate::appearance::layers::Hours;
use crate::components::pane::{self, Role};
mod paper;
use crate::{
    Appearance,
    appearance::{layers::Level, preferences_error},
};
use gpui_kit::{component::switch::Switch, prelude::FluentBuilder as _};
mod access;
mod chat_options;
mod connections;
mod recovery;
mod search;
pub(super) use search::setting_targets;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Tab {
    Appearance,
    Schedule,
    Chat,
    Programs,
    Models,
    Privacy,
    Members,
    Recovery,
    Keys,
    #[cfg(target_os = "android")]
    Phone,
}

impl Tab {
    const GROUPS: &'static [(&'static str, &'static [Self])] = &[
        (
            "日常使用",
            &[Self::Appearance, Self::Schedule, Self::Chat, Self::Keys],
        ),
        (
            "Agent",
            &[
                #[cfg(target_os = "linux")]
                Self::Programs,
                #[cfg(target_os = "linux")]
                Self::Models,
                Self::Privacy,
            ],
        ),
        (
            "工作区",
            &[
                Self::Members,
                Self::Recovery,
                #[cfg(target_os = "android")]
                Self::Phone,
            ],
        ),
    ];
    fn item(self) -> (&'static str, Icon) {
        match self {
            Self::Appearance => ("外观与布局", Icon::Contrast),
            Self::Schedule => ("日程", Icon::Calendar),
            Self::Chat => ("会话偏好", Icon::Chat),
            Self::Programs => ("Agent 程序", Icon::Command),
            Self::Models => ("受限连接", Icon::Model),
            Self::Privacy => ("发送与工具", Icon::Lock),
            Self::Members => ("成员与权限", Icon::Scope),
            Self::Recovery => ("记录与回执", Icon::History),
            Self::Keys => ("快捷键", Icon::Command),
            #[cfg(target_os = "android")]
            Self::Phone => ("通知与备份", Icon::Bell),
        }
    }
}

pub(in crate::desk) struct Settings {
    tab: Tab,
    hours: Option<[Entity<InputState>; 2]>,
    saved_hours: Hours,
    panels: paper::Panels,
    #[cfg(target_os = "linux")]
    pub(super) programs: agents::ProgramSettings,
    highlighted_option: Option<usize>,
    quick: bool,
    discard_focus: Option<gpui_kit::FocusHandle>,
    drafts_expanded: bool,
    access: access::AccessPage,
    pub(super) scroll: ScrollHandle,
    positions: std::collections::HashMap<Tab, ScrollHandle>,
    level: Option<Level>,
    query: Option<search::Query>,
    connections: Option<connections::ModelSettings>,
}

impl Settings {
    pub(super) fn desktop_controls(&self) -> bool {
        self.quick
            && self.tab == Tab::Appearance
            && self.query.is_none()
            && self.discard_focus.is_none()
    }

    fn hours_changed(&self, cx: &App) -> bool {
        self.hours.as_ref().is_some_and(|fields| {
            fields.iter().any(|field| field.read(cx).is_composing())
                || parse_hours(&fields[0].read(cx).value(), &fields[1].read(cx).value())
                    != Some(self.saved_hours)
        })
    }

    fn show(&mut self, tab: Tab) {
        if self.tab != tab {
            let next = self.positions.remove(&tab).unwrap_or_default();
            self.positions
                .insert(self.tab, std::mem::replace(&mut self.scroll, next));
        }
        self.tab = tab;
        self.quick = false;
        self.panels.select(tab);
        self.query = None;
        self.highlighted_option = None;
    }

    fn new(tab: Tab) -> Self {
        Self {
            tab,
            hours: None,
            saved_hours: Hours::default(),
            panels: Default::default(),
            #[cfg(target_os = "linux")]
            programs: Default::default(),
            highlighted_option: None,
            quick: false,
            discard_focus: None,
            drafts_expanded: false,
            access: Default::default(),
            scroll: ScrollHandle::new(),
            positions: Default::default(),
            level: None,
            query: None,
            connections: None,
        }
    }
}

impl Workbench {
    fn edit_hours(&mut self, h: Hours, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.settings else { return };
        s.saved_hours = self.preference_layers.hours();
        let fields = s.hours.get_or_insert_with(|| {
            std::array::from_fn(|_| {
                let field = cx.new(|cx| InputState::new(w, cx).placeholder("HH:MM"));
                cx.subscribe_in(&field, w, |a, field, e: &InputEvent, w, cx| {
                    if !a.settings.as_ref().is_some_and(|s| s.tab == Tab::Schedule) {
                        return;
                    }
                    match e {
                        InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                            a.save_hours(w, cx)
                        }
                        InputEvent::Focus => field.update(cx, |s, cx| s.select_all(w, cx)),
                        InputEvent::Change => cx.notify(),
                        _ => {}
                    }
                })
                .detach();
                field
            })
        });
        for (field, m) in fields.iter().zip([h.start, h.end]) {
            field.update(cx, |s, cx| {
                s.set_value(format!("{:02}:{:02}", m / 60, m % 60), w, cx)
            });
        }
    }

    fn save_hours(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(fields) = self.settings.as_ref().and_then(|s| s.hours.as_ref()) else {
            return;
        };
        if fields.iter().any(|f| f.read(cx).is_composing()) {
            return;
        }
        let Some(next) = parse_hours(&fields[0].read(cx).value(), &fields[1].read(cx).value())
        else {
            self.preference_layers.error =
                Some("请使用 09:00 等 24 小时制时间，结束须晚于开始且不超过 24:00。".into());
            cx.notify();
            return;
        };
        let result = self.preference_layers.set_hours(&self.shown, next);
        self.preference_layers.error = result.err().map(|error| format!("排期偏好未保存。{error}"));
        if self.preference_layers.error.is_none() {
            self.edit_hours(next, w, cx);
            w.focus(&self.focus, cx);
        }
        cx.refresh_windows();
        cx.notify();
    }
    fn hours_picker(&self, cx: &mut Context<Self>) -> Div {
        let Some(fields) = self.settings.as_ref().and_then(|s| s.hours.as_ref()) else {
            return div();
        };
        let mut row = row().flex_wrap().gap_2();
        for (field, label) in fields.iter().zip(["开始", "结束"]) {
            row = row.child(caption(label)).child(
                div()
                    .w(px(91.))
                    .child(Input::new(field).aria_label(format!("偏好排期{label}"))),
            );
        }
        let changed = parse_hours(&fields[0].read(cx).value(), &fields[1].read(cx).value())
            != Some(self.preference_layers.hours());
        let mut panel = column().gap_1().child(
            row.child(
                primary_button("apply-hours", if changed { "应用" } else { "已保存" })
                    .when(changed, |b| {
                        b.on_click(cx.listener(|a, _, w, cx| a.save_hours(w, cx)))
                    })
                    .when(!changed, |b| b.opacity(0.5).cursor_default()),
            ),
        );
        if let Some(error) = &self.preference_layers.error {
            panel = panel
                .child(caption(error).text_color(rgb(colors().red)))
                .child(
                    control("reload-hours")
                        .child("重新载入")
                        .on_click(cx.listener(|a, _, w, cx| {
                            a.preference_layers.reload();
                            a.sync_chat_options(cx);
                            a.edit_hours(a.preference_layers.hours(), w, cx);
                        })),
                );
        }
        panel
    }

    fn schedule_settings(&self, cx: &mut Context<Self>) -> Div {
        let h = self.preference_layers.hours();
        let span = h.end - h.start;
        let track = div()
            .w_full()
            .relative()
            .h(px(12.))
            .rounded_full()
            .bg(rgb(colors().card))
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .h_full()
                    .rounded_full()
                    .bg(rgb(colors().select))
                    .border_x_2()
                    .border_color(rgb(colors().focus))
                    .left(gpui_kit::relative(h.start as f32 / 1440.))
                    .w(gpui_kit::relative(span as f32 / 1440.)),
            );
        let timeline = column()
            .gap_2()
            .py_2()
            .child(
                row()
                    .justify_between()
                    .child(title(h.label()).text_size(px(21.)))
                    .child(
                        caption(format!("每天 {}", chrome::minutes(span as i64)))
                            .text_color(rgb(colors().accent)),
                    ),
            )
            .child(track)
            .child(
                row().justify_between().children(
                    ["0", "6", "12", "18", "24"]
                        .map(|n| mono(n).text_size(px(11.)).text_color(rgb(colors().muted))),
                ),
            );
        column().gap_3()
            .child(row().justify_between().child(section("周历比例")).child(self.week_zoom(cx)))
            .child(caption("上下滚动可查看全天。调整显示比例不会改变已有日程。"))
            .child(rule())
            .child(section("偏好排期时段"))
            .child(timeline)
            .child(caption(format!("{} · 仅用于你在本机此工作区的日程建议。", self.shown.zone)))
            .child(row().flex_wrap().child(self.hours_picker(cx)).child(div().flex_1())
                .child(control("reset-hours").text_color(rgb(colors().accent))
                    .child("恢复 07:00–23:00")
                    .on_click(cx.listener(|app, _, w, cx| app.edit_hours(Hours::default(), w, cx)))))
            .child(rule())
            .child(caption("输入起止时间，按 Enter 或「应用」一次保存。已有安排保持原样，偏好时段之外也可排期。").line_height(px(22.)))
            .child(caption("工作可同时进行。想错开时间时，可选用建议空档。建议会避开可见的未完成事项，并在需要时查看后续 31 天。").line_height(px(22.)))
    }
    pub(in crate::desk) fn open_preferences(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending
            || self.shown.confirm
            || self.form.is_some()
            || self.room.editing()
            || self.nav.shift.is_some()
        {
            self.notice = Some("请先结束当前操作再打开设置。".into());
            cx.notify();
            return;
        }
        self.close_chat_popovers(w);
        Appearance::reload(w, cx);
        self.preference_layers.reload();
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        self.select_settings(Tab::Appearance, w, cx);
        if let Some(settings) = &mut self.settings {
            settings.quick = true;
        }
    }

    pub(super) fn open_all_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            self.open_preferences(w, cx);
        }
        if let Some(settings) = &mut self.settings {
            settings.quick = false;
            cx.notify();
        }
    }

    #[cfg(all(feature = "team", target_os = "linux"))]
    pub(super) fn open_member_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_preferences(w, cx);
        if self.settings.is_some() {
            self.select_settings(Tab::Members, w, cx);
            self.show_grants(w, cx);
        }
    }

    pub(super) fn open_shortcuts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_preferences(w, cx);
        if self.settings.is_some() {
            self.select_settings(Tab::Keys, w, cx);
        }
    }

    fn select_settings(&mut self, tab: Tab, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        let settings = self.settings.get_or_insert_with(|| Settings::new(tab));
        settings.show(tab);
        if tab == Tab::Schedule && settings.hours.is_none() {
            self.edit_hours(self.preference_layers.hours(), w, cx);
        }
        #[cfg(target_os = "linux")]
        if tab == Tab::Programs && self.offline.is_none() {
            self.refresh_program_catalog(w, cx);
        }
        self.load_connections_if_needed(w, cx);
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(in crate::desk) fn load_connections_if_needed(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.offline.is_none()
            && self
                .settings
                .as_ref()
                .is_some_and(|s| s.tab == Tab::Models && s.connections.is_none())
        {
            self.open_agent_settings(w, cx);
        }
    }

    pub(in crate::desk) fn settings_blocked(&self, cx: &App) -> bool {
        let Some(s) = &self.settings else {
            return false;
        };
        if s.discard_focus.is_some() {
            return true;
        }
        if let Some(q) = &s.query {
            return q.composing(cx);
        }
        match s.tab {
            Tab::Schedule => s
                .hours
                .as_ref()
                .is_some_and(|fields| fields.iter().any(|f| f.read(cx).is_composing())),
            Tab::Models => s.connections.as_ref().is_some_and(|c| c.blocked(cx)),
            Tab::Members | Tab::Privacy => s.access.blocked(),
            #[cfg(target_os = "linux")]
            Tab::Programs => s.programs.composing(cx),
            _ => false,
        }
    }

    pub(in crate::desk) fn leave_settings_for_navigation(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.settings_blocked(cx) {
            return false;
        }
        if self.settings.is_some() {
            self.close_settings(w, cx);
        }
        self.settings.is_none()
    }

    fn close_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        if self.sending || settings.discard_focus.is_some() {
            return;
        }
        if settings.dirty_connections(cx) != 0 {
            settings.discard_focus = Some(w.focused(cx).unwrap_or_else(|| self.focus.clone()));
            w.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        self.leave_settings(w, cx)
    }

    fn leave_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.settings.take().is_none() {
            return;
        }
        if self.page == Page::Chat {
            if let Some(entry) = &self.chat_rename {
                entry.update(cx, |s, cx| s.focus(w, cx));
            } else {
                self.input.update(cx, |s, cx| s.focus(w, cx));
            }
        } else if self.nav.finding {
            self.search.update(cx, |s, cx| s.focus(w, cx));
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(super) fn settings_root(&self, cx: &mut Context<Self>) -> Div {
        window_content()
            .key_context("DailySettings")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|app, _: &Reconnect, w, cx| app.reconnect(w, cx)))
            .capture_action(cx.listener(|_, _: &ChangeAppearance, w, cx| {
                Appearance::cycle(w, cx);
                cx.notify();
            }))
            .capture_action(cx.listener(|app, _: &Find, w, cx| {
                cx.stop_propagation();
                if !app.settings_blocked(cx) {
                    app.start_search(w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &PickPrev, _, cx| app.search_step(-1, cx)))
            .capture_action(cx.listener(|app, _: &PickNext, _, cx| app.search_step(1, cx)))
            .on_action(cx.listener(|app, _: &ToggleList, w, cx| app.toggle_settings_list(w, cx)))
            .on_action(cx.listener(|app, _: &ToggleDetails, w, cx| {
                app.toggle_program_details(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &Back, w, cx| {
                cx.stop_propagation();
                if app.settings.as_ref().is_some_and(|s| s.query.is_some()) {
                    app.end_search(w, cx)
                } else {
                    app.settings_back(w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &Exit, w, cx| {
                if app.can_close(w, cx) {
                    w.remove_window()
                }
            }))
    }

    /// Common device controls live over the current work. Search and the
    /// detailed pages still share the same session and pending connection edits.
    fn appearance_choices(&self, cx: &mut Context<Self>) -> Div {
        let mut theme_choices = chrome::segments();
        for theme in [Appearance::Light, Appearance::Dark, Appearance::System] {
            theme_choices = theme_choices.child(
                chrome::segment(
                    theme.name(),
                    theme == Appearance::preference(),
                    if theme == Appearance::System {
                        68.
                    } else {
                        46.
                    },
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.error = theme.choose(w, cx).err();
                    cx.notify();
                })),
            );
        }
        let mut sidebar_choices = chrome::segments();
        for (label, visible, compact) in [
            ("隐藏", false, false),
            ("紧凑", true, true),
            ("展开", true, false),
        ] {
            let selected = self.panels.sidebar == visible && self.panels.compact == compact;
            sidebar_choices =
                sidebar_choices.child(chrome::segment(label, selected, 46.).on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.error = app
                            .panels
                            .set_sidebar(visible, compact)
                            .err()
                            .map(|e| format!("未能保存侧栏偏好。{e}"));
                        cx.notify();
                    },
                )));
        }
        let group = |label: &str, choices: Div| {
            column()
                .flex_none()
                .items_start()
                .gap(px(6.))
                .child(caption(label))
                .child(choices)
        };
        let mut panel = column()
            .gap_3()
            .child(group("外观", theme_choices))
            .child(group("侧边栏", sidebar_choices));
        if let Some(err) = preferences_error().or_else(|| self.error.clone()) {
            panel = panel.child(caption(err).text_color(rgb(colors().red)));
        }
        panel
    }

    pub(super) fn desktop_controls(&self, body: Div, width: f32, cx: &mut Context<Self>) -> Div {
        let heading = row()
            .flex_none()
            .child(title("桌面设置").text_size(px(15.)).flex_1())
            .child(
                control("find-setting")
                    .aria_label("搜索设置")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("搜索设置    Ctrl F")
                            .build(w, cx)
                    })
                    .child(icon(Icon::Find, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| app.start_search(w, cx))),
            )
            .child(
                control("close-settings")
                    .aria_label("关闭设置")
                    .child(icon(Icon::Close, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| app.close_settings(w, cx))),
            );
        let panel = dialog_surface("desktop-settings")
            .child(heading)
            .child(self.appearance_choices(cx));
        let mut more = column()
            .flex_none()
            .pt_2()
            .mt_1()
            .border_t_1()
            .border_color(rgb(colors().border));
        for (tab, label, glyph) in [
            #[cfg(target_os = "linux")]
            (Tab::Programs, "Agent 程序", Icon::Command),
            #[cfg(target_os = "linux")]
            (Tab::Models, "受限连接", Icon::Model),
            (Tab::Keys, "操作说明与快捷键", Icon::Command),
            (Tab::Appearance, "全部设置", Icon::Settings),
        ] {
            more = more.child(
                control(label)
                    .w_full()
                    .h(px(34.))
                    .justify_start()
                    .child(icon(glyph, colors().subtle))
                    .child(label)
                    .child(div().flex_1())
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |app, _, w, cx| app.select_settings(tab, w, cx))),
            );
        }
        self.settings_root(cx)
            .relative()
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true))
            .child(dialog_overlay(panel.child(more)))
    }

    pub(super) fn settings_discard(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let settings = self.settings.as_ref()?;
        settings.discard_focus.as_ref()?;
        Some(
            window_content()
                .occlude()
                .key_context("DailyClose")
                .track_focus(&self.focus)
                .capture_action(cx.listener(|app, _: &Back, w, cx| {
                    cx.stop_propagation();
                    if let Some(focus) = app.settings.as_mut().and_then(|s| s.discard_focus.take())
                    {
                        w.focus(&focus, cx);
                    }
                    cx.notify()
                }))
                .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                    cx.stop_propagation();
                    app.leave_settings(w, cx)
                }))
                .items_center()
                .justify_center()
                .child(
                    dialog(width.min(490.))
                        .p_4()
                        .gap_3()
                        .child(title("放弃未保存的设置并返回？"))
                        .child(
                            caption(format!(
                                "有 {} 份输入尚未保存。放弃后需要重新填写。",
                                settings.dirty_connections(cx)
                            ))
                            .whitespace_normal(),
                        )
                        .child(
                            row()
                                .flex_wrap()
                                .justify_end()
                                .gap_2()
                                .child(
                                    button("discard-connections", "放弃并返回  Ctrl D")
                                        .text_color(rgb(colors().red))
                                        .on_click(
                                            cx.listener(|app, _, w, cx| app.leave_settings(w, cx)),
                                        ),
                                )
                                .child(
                                    primary_button("keep-connections", "继续编辑  Esc").on_click(
                                        cx.listener(|_, _, w, cx| {
                                            w.dispatch_action(Box::new(Back), cx)
                                        }),
                                    ),
                                ),
                        ),
                ),
        )
    }
}

fn shortcuts(narrow: bool, ctrl_enter: bool) -> Div {
    let send = if ctrl_enter { "Ctrl Enter" } else { "Enter" };
    let mut page = column().gap_1().child(
        caption(if cfg!(target_os = "android") {
            "供外接键盘参考，部分按键可能由系统处理。"
        } else {
            "Ctrl F 搜索设置与快捷键。输入文字时，工作台的单键命令暂停。"
        })
        .whitespace_normal(),
    );
    let input = [("设置内搜索", "Ctrl F"), ("会话发送消息", send)];
    for &(group, keys) in [("输入与搜索", &input[..])].iter().chain(palette::GUIDE) {
        page = page.child(section(group).pt_3().pb_1()).child(rule());
        for &(label, key) in keys {
            page = page.child(
                row()
                    .py_1()
                    .when(narrow, |r| r.flex_col().items_start().gap_1())
                    .child(div().flex_1().child(label))
                    .child(chrome::key(key)),
            );
        }
    }
    page
}

fn parse_hours(start: &str, end: &str) -> Option<Hours> {
    let parse = |t: &str| {
        let (h, m) = t.trim().split_once(':')?;
        if h.is_empty()
            || h.len() > 2
            || m.len() != 2
            || !h.bytes().chain(m.bytes()).all(|c| c.is_ascii_digit())
        {
            return None;
        }
        let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
        (h <= 24 && m < 60).then_some(h * 60 + m)
    };
    let h = Hours {
        start: parse(start)?,
        end: parse(end)?,
    };
    h.valid().then_some(h)
}
#[test]
fn schedule_settings_validate_complete_pair() {
    assert_eq!(
        parse_hours("9:00", "18:00"),
        Some(Hours {
            start: 540,
            end: 1080
        })
    );
    assert!(parse_hours("00:00", "24:00").is_some());
    for (s, e) in [
        ("9:60", "18:00"),
        ("18:00", "9:00"),
        ("09:00", "24:01"),
        ("09:00", "09:00"),
        ("x", "24:00"),
    ] {
        assert!(parse_hours(s, e).is_none());
    }
}
