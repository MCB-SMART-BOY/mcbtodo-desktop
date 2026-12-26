//! A window-local destination, kept separate from workspace navigation and history.
use super::chat::{composer::agent_label, rule, section};
use super::*;
use crate::appearance::layers::Hours;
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

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Appearance,
    Schedule,
    Chat,
    Models,
    Privacy,
    Recovery,
    Keys,
}

impl Tab {
    const ALL: [Self; 7] = [
        Self::Appearance,
        Self::Schedule,
        Self::Chat,
        Self::Models,
        Self::Privacy,
        Self::Recovery,
        Self::Keys,
    ];
    fn item(self) -> (&'static str, Icon) {
        match self {
            Self::Appearance => ("外观", Icon::Contrast),
            Self::Schedule => ("日程", Icon::Calendar),
            Self::Chat => ("会话", Icon::Chat),
            Self::Models => ("模型与连接", Icon::Model),
            Self::Privacy => ("能力与权限", Icon::Lock),
            Self::Recovery => ("数据与恢复", Icon::History),
            Self::Keys => ("快捷键", Icon::Command),
        }
    }
}

pub(in crate::desk) struct Settings {
    tab: Tab,
    hours: Option<[Entity<InputState>; 2]>,
    highlighted_option: Option<usize>,
    quick: bool,
    discard_focus: Option<gpui_kit::FocusHandle>,
    drafts_expanded: bool,
    access: access::AccessPage,
    scroll: ScrollHandle,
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

    fn new(tab: Tab) -> Self {
        Self {
            tab,
            hours: None,
            highlighted_option: None,
            quick: false,
            discard_focus: None,
            drafts_expanded: false,
            access: Default::default(),
            scroll: ScrollHandle::new(),
            level: None,
            query: None,
            connections: None,
        }
    }
}

impl Workbench {
    fn edit_hours(&mut self, h: Hours, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.settings else { return };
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

    #[cfg(all(feature = "team", target_os = "linux"))]
    pub(super) fn open_member_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_preferences(w, cx);
        if self.settings.is_some() {
            self.select_settings(Tab::Privacy, w, cx);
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
        settings.quick = false;
        settings.tab = tab;
        settings.highlighted_option = None;
        settings.scroll = ScrollHandle::new();
        settings.query = None;
        if tab == Tab::Schedule && settings.hours.is_none() {
            self.edit_hours(self.preference_layers.hours(), w, cx);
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

    fn close_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(settings) = &mut self.settings else {
            return;
        };
        if self.sending {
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

    fn settings_root(&self, cx: &mut Context<Self>) -> Div {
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
                app.start_search(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &PickPrev, _, cx| app.search_step(-1, cx)))
            .capture_action(cx.listener(|app, _: &PickNext, _, cx| app.search_step(1, cx)))
            .capture_action(cx.listener(|app, _: &Back, w, cx| {
                cx.stop_propagation();
                if app.settings.as_ref().is_some_and(|s| s.query.is_some()) {
                    app.end_search(w, cx)
                } else {
                    app.close_settings(w, cx)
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
            (Tab::Models, "模型与连接", Icon::Model),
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

    pub(super) fn settings_view(
        &self,
        settings: &Settings,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        if settings.discard_focus.is_some() {
            return window_content()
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
                        .child(title("离开设置并放弃连接草稿？"))
                        .child(
                            caption(format!(
                                "有 {} 份连接设置尚未保存。离开后需要重新填写。",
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
                );
        }
        let narrow = width < 730.;
        let short = height < 630. || (settings.tab == Tab::Models && height < 780.);
        let destination = match self.page {
            Page::Chat => "返回会话",
            Page::Board => "返回工作台",
            Page::Review => "返回审阅",
            Page::Scopes if self.room.is_journal() => "返回手账",
            Page::Scopes => "返回工作环境",
        };
        let bar = row()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .px(px(if width < 720. { 10. } else { 17. }))
            .bg(rgb(colors().bg))
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(brand(width >= 950.))
            .child(div().mx_2().w(px(1.)).h(px(17.)).bg(rgb(colors().border)))
            .child(
                control("settings-back")
                    .child(icon(Icon::Left, colors().subtle))
                    .child(destination)
                    .on_click(cx.listener(|app, _, w, cx| app.close_settings(w, cx))),
            )
            .child(div().flex_1())
            .child(self.settings_search(settings, width, cx))
            .when(width >= 800., |b| b.child(caption("Esc 返回").ml_3()));
        let mut nav = column()
            .id("settings-tabs")
            .flex_none()
            .w(px(if narrow { 64. } else { 215. }))
            .h_full()
            .px_3()
            .py_4()
            .overflow_y_scroll()
            .gap_1()
            .bg(rgb(colors().bg))
            .border_r_1()
            .border_color(rgb(colors().border))
            .when(!narrow, |n| n.child(title("设置").px_2().mb_3()));
        for tab in Tab::ALL {
            let selected = tab == settings.tab && settings.query.is_none();
            let (label, kind) = tab.item();
            nav = nav.child(
                control(label)
                    .h(px(38.))
                    .gap_2()
                    .when(!narrow, |c| c.justify_start().px_3())
                    .when(selected, |c| {
                        c.bg(rgb(colors().select))
                            .text_color(rgb(colors().text))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(
                        row()
                            .justify_center()
                            .flex_none()
                            .size(px(25.))
                            .rounded(px(7.))
                            .child(icon(
                                kind,
                                if selected {
                                    colors().text
                                } else {
                                    colors().subtle
                                },
                            )),
                    )
                    .when(!narrow, |c| c.child(label))
                    .aria_label(label)
                    .when(narrow, |c| {
                        c.tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)
                        })
                    })
                    .on_click(cx.listener(move |app, _, w, cx| app.select_settings(tab, w, cx))),
            );
        }
        let tab = settings.tab;
        let mut main = column()
            .size_full()
            .max_w(px(744.))
            .pt(px(if short { 6. } else { 22. }))
            .pb_3();
        if self.offline.is_some() {
            main = main.child(self.connection_banner(cx));
        }
        if let Some(error) = preferences_error() {
            main = main.child(
                row()
                    .px_4()
                    .gap_2()
                    .flex_none()
                    .child(caption(error).flex_1().text_color(rgb(colors().red)))
                    .child(button("refresh-device", "重新载入").on_click(cx.listener(
                        |app, _, w, cx| {
                            Appearance::reload(w, cx);
                            app.preference_layers.reload();
                            cx.notify();
                        },
                    ))),
            );
        }
        if let Some(query) = &settings.query {
            main = main.child(self.search_results(query, cx));
        } else if tab == Tab::Models
            && let Some(form) = &settings.connections
        {
            main = main.child(self.model_settings(form, short, cx));
        } else {
            let (label, _) = tab.item();
            let heading = row()
                .h(px(if short { 46. } else { 57. }))
                .px_4()
                .flex_none()
                .child(title(label).text_size(px(20.)));
            let content = match tab {
                Tab::Appearance => vec![self.appearance_choices(cx)],
                Tab::Schedule => vec![self.schedule_settings(cx)],
                Tab::Chat => vec![self.chat_settings(narrow, settings.level, cx)],
                Tab::Privacy => self.privacy(narrow, cx),
                Tab::Recovery => vec![self.recovery_page(cx)],
                Tab::Keys => vec![shortcuts(narrow, self.chat_options.ctrl_enter)],
                Tab::Models => vec![column().child(caption("工作区重新连接后会自动检测模型。"))],
            };
            main = main.child(heading).child(
                column()
                    .id(("settings-page", tab as usize))
                    .flex_1()
                    .overflow_y_scroll()
                    .px_4()
                    .py_3()
                    .gap_2()
                    .track_scroll(&settings.scroll)
                    .children(content.into_iter().map(|section| {
                        section
                            .flex_none()
                            .p(px(if narrow { 12. } else { 18. }))
                            .border_t_1()
                            .border_color(rgb(colors().rule))
                    })),
            );
        }
        self.settings_root(cx).child(bar).child(
            row().gap_0().flex_1().min_h_0().child(nav).child(
                column()
                    .bg(rgb(colors().panel))
                    .h_full()
                    .items_center()
                    .flex_1()
                    .px(px(if narrow { 0. } else { 18. }))
                    .child(main),
            ),
        )
    }
}

fn shortcuts(narrow: bool, ctrl_enter: bool) -> Div {
    let send = if ctrl_enter { "Ctrl Enter" } else { "Enter" };
    let mut page = column().gap_1().child(
        caption("Ctrl F 搜索设置与快捷键。输入文字时，工作台的单键命令暂停。").whitespace_normal(),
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
