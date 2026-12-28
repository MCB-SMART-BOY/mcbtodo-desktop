//! The shell owns global navigation. This view owns only the settings list,
//! the current page and an optional program inspector.
use super::*;

const SPLIT: f32 = 640.;
const INSPECT: f32 = 278.;

#[derive(Default)]
pub(super) struct Panels {
    pub(super) directory: bool,
    folded: bool,
    // Automatic preview only shares space. A user selection can take the full pane.
    detail: Option<bool>,
    list_scroll: ScrollHandle,
}

impl Panels {
    pub(super) fn select(&mut self, tab: Tab) {
        self.directory = false;
        if tab != Tab::Programs {
            self.detail = None;
        }
    }

    fn layout(&self, width: f32, can_inspect: bool) -> Layout {
        let solo = width < SPLIT;
        let list = if solo && self.directory {
            width
        } else if solo || self.folded {
            0.
        } else {
            pane::list_width(width + 233.)
        };
        let available = width - list;
        let inspector = if !can_inspect
            || !self.detail.unwrap_or(available >= INSPECT + 360.)
            || (solo && self.directory)
        {
            0.
        } else if available < INSPECT + 360. {
            available
        } else {
            INSPECT
        };
        Layout {
            list,
            body: available - inspector,
            inspector,
        }
    }
}
struct Layout {
    list: f32,
    body: f32,
    inspector: f32,
}

impl Workbench {
    pub(in crate::desk::ui) fn inspect_program(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.settings {
            state.panels.detail = Some(true);
            w.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_program_details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let width = self.panes(self.viewport_width()).paper_width();
        if let Some(state) = &mut self.settings
            && state.can_inspect()
            && !state.panels.directory
        {
            state.panels.detail = Some(state.panels.layout(width, true).inspector == 0.);
            w.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(in crate::desk::ui) fn toggle_settings_list(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let solo = self.panes(self.viewport_width()).paper_width() < SPLIT;
        if let Some(s) = &mut self.settings
            && !s.quick
            && s.discard_focus.is_none()
        {
            if solo {
                s.panels.directory = !s.panels.directory;
            } else {
                s.panels.folded = !s.panels.folded;
                s.panels.directory = false;
            }
            w.focus(&self.focus, cx);
            cx.notify();
        }
    }

    pub(super) fn settings_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &self.settings
            && !s.quick
            && !s.panels.directory
        {
            let width = self.panes(self.viewport_width()).paper_width();
            if s.panels.layout(width, s.can_inspect()).inspector > 0. {
                self.toggle_program_details(w, cx);
                return;
            }
            if width < SPLIT {
                self.toggle_settings_list(w, cx);
                return;
            }
        }
        self.close_settings(w, cx);
    }

    fn directory_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle(
            "settings-directory",
            Role::List,
            open,
            if open {
                "收起设置目录"
            } else {
                "展开设置目录"
            },
        )
        .on_click(cx.listener(|a, _, w, cx| a.toggle_settings_list(w, cx)))
    }

    fn settings_directory(&self, state: &Settings, width: f32, cx: &mut Context<Self>) -> Div {
        let mut entries = column()
            .id("settings-tabs")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_2()
            .py_2()
            .track_scroll(&state.panels.list_scroll);
        for &(label, tabs) in Tab::GROUPS {
            entries = entries.child(pane::group(label));
            for &tab in tabs {
                let (name, glyph) = tab.item();
                let current = state.tab == tab && state.query.is_none();
                entries = entries.child(
                    pane::entry(name, glyph, name, None, current)
                        .on_click(cx.listener(move |a, _, w, cx| a.select_settings(tab, w, cx))),
                );
            }
        }
        pane::frame(Role::List, width)
            .child(pane::header("设置").when(state.query.is_none(), |h| {
                h.child(self.settings_search(state, width, cx))
            }))
            .child(entries)
            .child(
                pane::footer()
                    .children(self.reopen_rail(cx))
                    .child(self.directory_toggle(true, cx))
                    .child(div().flex_1())
                    .child(self.return_to_workspace(cx)),
            )
    }

    fn return_to_workspace(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("settings-back")
            .child(icon(Icon::Left, colors().subtle))
            .child("退出设置")
            .on_click(cx.listener(|a, _, w, cx| a.close_settings(w, cx)))
    }

    pub(in crate::desk::ui) fn program_toggle(
        &self,
        open: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        pane::toggle(
            "program-details",
            Role::Inspect,
            open,
            if open {
                "收起程序详情"
            } else {
                "展开程序详情"
            },
        )
        .on_click(cx.listener(|a, _, w, cx| a.toggle_program_details(w, cx)))
    }

    pub(in crate::desk::ui) fn settings_paper(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(s) = &self.settings else {
            return div();
        };
        let inspect = s.can_inspect();
        let layout = s.panels.layout(width, inspect);
        let mut paper = row()
            .items_stretch()
            .min_h_0()
            .min_w_0()
            .size_full()
            .gap_0();
        if layout.list > 0. {
            paper = paper.child(self.settings_directory(s, layout.list, cx));
        }
        if layout.body > 0. {
            let mut body = column().flex_1().min_w_0().min_h_0().overflow_hidden();
            let label = if s.query.is_some() {
                "搜索设置"
            } else {
                s.tab.item().0
            };
            let heading = pane::header(label).when(layout.list == 0. || s.query.is_some(), |h| {
                h.child(self.settings_search(s, layout.body, cx))
            });
            if let Some(q) = &s.query {
                body = body.child(heading).child(self.search_results(q, cx));
            } else {
                let narrow = layout.body < 488.;
                if self.offline.is_some() {
                    body = body.child(self.connection_banner(cx));
                }
                if let Some(error) = preferences_error() {
                    body = body.child(
                        row()
                            .px_4()
                            .gap_2()
                            .flex_none()
                            .child(caption(error).flex_1().text_color(rgb(colors().red)))
                            .child(button("refresh-device", "重新载入").on_click(cx.listener(
                                |a, _, w, cx| {
                                    Appearance::reload(w, cx);
                                    a.preference_layers.reload();
                                    cx.notify();
                                },
                            ))),
                    );
                }
                match s.tab {
                    Tab::Models if s.connections.is_some() => {
                        body = body.child(self.model_settings(
                            s.connections.as_ref().unwrap(),
                            heading,
                            narrow,
                            height < 750.,
                            cx,
                        ))
                    }
                    #[cfg(target_os = "linux")]
                    Tab::Programs => body = body.child(self.program_catalog(heading, cx)),
                    tab => {
                        let content = match tab {
                            Tab::Appearance => vec![self.appearance_choices(cx)],
                            Tab::Schedule => vec![self.schedule_settings(cx)],
                            Tab::Chat => vec![self.chat_settings(narrow, s.level, cx)],
                            Tab::Privacy | Tab::Members => {
                                self.privacy(tab == Tab::Members, narrow, cx)
                            }
                            Tab::Recovery => vec![self.recovery_page(cx)],
                            Tab::Keys => vec![shortcuts(narrow, self.chat_options.ctrl_enter)],
                            Tab::Models => {
                                vec![column().child(caption("工作区重新连接后会自动检测模型。"))]
                            }
                            #[cfg(target_os = "android")]
                            Tab::Phone => vec![self.phone_preferences(cx)],
                            Tab::Programs => vec![],
                        };
                        body = body.child(heading).child(
                            column()
                                .id(("settings-page", tab as usize))
                                .flex_1()
                                .min_h_0()
                                .overflow_y_scroll()
                                .px_4()
                                .py_3()
                                .gap_3()
                                .track_scroll(&s.scroll)
                                .children(content.into_iter().enumerate().map(|(i, section)| {
                                    section.flex_none().when(i != 0, |p| {
                                        p.pt_3().border_t_1().border_color(rgb(colors().rule))
                                    })
                                })),
                        );
                    }
                }
            }
            if layout.list == 0. || (inspect && layout.inspector == 0.) {
                let mut footer = pane::footer();
                if layout.list == 0. {
                    footer = footer
                        .children(self.reopen_rail(cx))
                        .child(self.directory_toggle(false, cx))
                        .child(self.return_to_workspace(cx));
                }
                if inspect && layout.inspector == 0. {
                    footer = footer
                        .child(div().flex_1())
                        .child(self.program_toggle(false, cx));
                }
                body = body.child(footer);
            }
            paper = paper.child(body);
        }
        #[cfg(target_os = "linux")]
        if layout.inspector > 0. {
            paper = paper.child(self.program_inspector(layout.inspector, cx));
        }
        paper
    }

    #[cfg(target_os = "android")]
    fn phone_preferences(&self, cx: &mut Context<Self>) -> Div {
        let allowed = self.can_backup_workspace(cx);
        column()
            .gap_3()
            .child(section("后台操作通知"))
            .child(caption(
                "在系统中管理通知权限。当前授权状态以系统显示为准。",
            ))
            .child(
                button("notification-settings", "管理通知")
                    .h(px(44.))
                    .on_click(cx.listener(|_, _, _, cx| {
                        (cx.global::<crate::AndroidHost>().request_notifications)();
                    })),
            )
            .child(rule())
            .child(section("备份本机工作区"))
            .child(caption(if allowed {
                "选择备份文件的保存位置。导入仅在新安装的启动页提供。"
            } else {
                "请以本机工作区所有者身份进入，先处理未确认的操作和草稿。"
            }))
            .child(
                button("workspace-backup", "备份工作区…")
                    .h(px(44.))
                    .when(!allowed, |b| b.opacity(0.5).cursor_default())
                    .when(allowed, |b| {
                        b.on_click(cx.listener(|app, _, _, cx| {
                            if app.can_backup_workspace(cx) {
                                (cx.global::<crate::AndroidHost>().backup)();
                            }
                        }))
                    }),
            )
    }
}

impl Settings {
    fn can_inspect(&self) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.tab == Tab::Programs
                && self.query.is_none()
                && self.discard_focus.is_none()
                && self.programs.selected()
        }
        #[cfg(not(target_os = "linux"))]
        {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn directory_page_and_inspector_do_not_compete_on_a_phone() {
        let mut p = Panels {
            detail: Some(true),
            ..Default::default()
        };
        let wide = p.layout(1207., true);
        assert_eq!((wide.list, wide.body, wide.inspector), (254., 675., 278.));
        let mid = p.layout(721., true);
        assert_eq!((mid.list, mid.body, mid.inspector), (232., 0., 489.));
        assert_eq!(p.layout(344., true).inspector, 344.);
        p.detail = None;
        assert_eq!(p.layout(344., true).body, 344.);
        assert_eq!(p.layout(1207., true).inspector, INSPECT);
        p.detail = Some(false);
        assert_eq!(p.layout(1207., true).inspector, 0.);
        assert_eq!(p.layout(344., true).body, 344.);
        p.directory = true;
        assert_eq!(p.layout(344., true).list, 344.);
        p.select(Tab::Schedule);
        assert_eq!(p.layout(344., false).body, 344.);
        for n in 250..=1800 {
            let w = n as f32;
            let layout = p.layout(w, true);
            assert!((layout.list + layout.body + layout.inspector - w).abs() < 0.001);
            assert!(layout.body >= 250.);
        }
    }
}
