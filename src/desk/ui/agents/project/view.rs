//! A single chooser for the installed inventory. Project review, conversation
//! selection and actual dispatch remain separate actions.
use super::*;
use gpui_kit::Focusable as _;
use gpui_kit::{
    Anchor,
    component::{
        button::{Button, ButtonVariants as _},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
};

impl Workbench {
    fn project_selector(
        &self,
        p: &Picker,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let owner = cx.weak_entity();
        let directory = p.directory.clone();
        let name = p
            .choice()
            .map(|c| chat::agent_label(&c.name))
            .unwrap_or(if p.loading {
                "正在检测…"
            } else if p.choices.is_empty() {
                "添加程序"
            } else {
                "选择程序"
            });
        Button::new("project-agent")
            .ghost()
            .accessibility_label(format!("选择 Agent，当前为{name}"))
            .px(px(6.))
            .h(px(30.))
            .child(icon(Icon::Model, colors().muted))
            .child(
                div()
                    .min_w_0()
                    .max_w(px((width - 170.).clamp(80., 245.)))
                    .truncate()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name.to_owned()),
            )
            .child(icon(Icon::Down, colors().muted))
            .dropdown_menu(move |menu, _, cx| {
                let mut menu = menu
                    .min_w(px(214.))
                    .max_w(px((width - 62.).clamp(214., 350.)))
                    .max_h(px((height - 112.).clamp(100., 314.)))
                    .scrollable(true);
                let Some(view) = owner.upgrade() else {
                    return menu;
                };
                let app = view.read(cx);
                let Some(PanelState::Project(p)) = &app.agents.panel else {
                    return menu;
                };
                if p.directory != directory || p.reviewing || p.loading {
                    return menu;
                }
                for (project, label) in [(true, "可在目录中运行"), (false, "仅用于会话")]
                {
                    let mut group = p.choices.iter().filter(|c| c.project == project).peekable();
                    if group.peek().is_none() {
                        continue;
                    }
                    menu = menu.item(PopupMenuItem::label(label));
                    for choice in group {
                        let choice = choice.clone();
                        let directory = directory.clone();
                        let target = owner.clone();
                        menu = menu.item(
                            PopupMenuItem::new(chat::agent_label(&choice.name).to_owned())
                                .checked(p.choice() == Some(&choice))
                                .on_click(move |_, w, cx| {
                                    let _ = target.update(cx, |app, cx| {
                                        app.select_agent(&choice, &directory, w, cx)
                                    });
                                }),
                        );
                    }
                }
                if !p.choices.is_empty() {
                    menu = menu.separator();
                }
                let target = owner.clone();
                let directory = directory.clone();
                menu.item(
                    PopupMenuItem::new("添加或管理程序…").on_click(move |_, w, cx| {
                        let _ = target.update(cx, |app, cx| {
                            if let Some(PanelState::Project(p)) = &app.agents.panel
                                && p.directory == directory
                                && p.current(&app.shown)
                                && !p.reviewing
                            {
                                app.dismiss_kit(w, cx);
                                app.open_programs(w, cx);
                            }
                        });
                    }),
                )
            })
            .anchor(Anchor::TopLeft)
    }

    fn folder_input(&self, p: &Picker, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = colors();
        // The stroke is drawn *inside* the row. No outside focus shadow can
        // be clipped by the short-window scroller or its left edge.
        row()
            .id("project-directory")
            .track_focus(&p.directory.focus_handle(cx))
            .bg(rgb(c.field))
            .h(px(38.))
            .w_full()
            .flex_none()
            .gap(px(4.))
            .pl(px(9.))
            .pr(px(4.))
            .border_1()
            .border_color(rgb(c.edge))
            .rounded(px(7.))
            .focus(|s| s.border_color(rgb(c.accent)))
            .child(icon(Icon::Folder, c.muted))
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&p.directory)
                        .appearance(false)
                        .aria_label("项目目录的绝对路径")
                        .w_full(),
                ),
            )
            .child(
                control("project-folder")
                    .h(px(28.))
                    .px(px(8.))
                    .text_size(px(12.))
                    .child("浏览…")
                    .on_click(cx.listener(|app, _, w, cx| app.browse_project(w, cx))),
            )
    }

    pub(in crate::desk::ui::agents) fn project_panel(
        &self,
        p: &Picker,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let c = colors();
        let narrow = width < 430.;
        let inset = if narrow { 14. } else { 18. };
        let panel = dialog(width)
            .max_w(px(514.))
            .max_h(px((height - 24.).max(164.)))
            .gap_0()
            .child(
                row()
                    .flex_none()
                    .justify_between()
                    .h(px(45.))
                    .pl(px(inset))
                    .pr(px(inset - 6.))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.))
                            .child("本机项目"),
                    )
                    .child(
                        Button::new("close-project")
                            .ghost()
                            .w(px(26.))
                            .h(px(26.))
                            .px_0()
                            .accessibility_label("关闭")
                            .tooltip("关闭 · Esc")
                            .child(icon(Icon::Close, c.muted))
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss_kit(w, cx))),
                    ),
            );
        if !p.current(&self.shown) || !self.project_ready() {
            return panel.child(caption("身份或会话已变化。请关闭后重新选择。").p_4());
        }
        let recipient = p.choice().is_some_and(|c| !c.project);
        let no_host = !p.loading && !p.choices.iter().any(|c| c.project) && !recipient;
        let mut body = column()
            .id("project-review")
            .overflow_y_scroll()
            .px(px(inset))
            .pb(px(15.))
            .gap(px(9.))
            .child(
                row()
                    .flex_none()
                    .h(px(30.))
                    .gap(px(4.))
                    .child(caption("Agent"))
                    .child(self.project_selector(p, width, height, cx)),
            );
        let message = if recipient {
            match p
                .choice()
                .and_then(|c| c.recipient.as_ref())
                .map(|p| p.protocol.as_str())
            {
                Some("json") => "自定义程序可在本机直接运行。不会绑定目录，请核对发送内容。",
                Some(protocol) if chat::composer::LOCAL_MODEL_EDITORS.contains(&protocol) => {
                    "仅使用本机模型收发文字，不读取个人配置、不绑定项目目录、不调用工具。"
                }
                _ => "此程序仅用于会话。可以手动添加材料，不会绑定项目目录。",
            }
        } else {
            body = body.child(self.folder_input(p, cx));
            if no_host {
                "没有检测到可绑定目录的程序。请在设置中检查程序入口。"
            } else {
                "沿用本机账号与程序审批设置，可读写项目外文件、联网或计费。"
            }
        };
        body = body.child(
            row()
                .items_start()
                .flex_none()
                .gap(px(7.))
                .child(div().pt(px(2.)).child(icon(Icon::Info, c.muted)))
                .child(caption(message).min_w_0().flex_1().line_height(px(19.))),
        );
        if let Some(issue) = p.issue.or(p.inventory_issue) {
            body = body.child(
                caption(issue)
                    .line_height(px(18.))
                    .flex_none()
                    .text_color(rgb(c.amber)),
            );
        }
        let action = if let Some(project) = &p.reviewed {
            body = body.child(chat::rule()).child(
                column()
                    .flex_none()
                    .gap(px(4.))
                    .child(caption(format!(
                        "{} · {}",
                        chat::agent_label(project.agent()),
                        project.program().display()
                    )))
                    .child(
                        caption(format!("工作目录 · {}", project.path().display()))
                            .text_color(rgb(c.text)),
                    )
                    .child(caption("确认后回到会话，草稿不会自动发送。")),
            );
            primary_button("use-project", "使用项目")
                .on_click(cx.listener(|app, _, w, cx| app.use_project(w, cx)))
        } else if recipient {
            primary_button(
                "use-agent-chat",
                if p.reviewing {
                    "正在核对…"
                } else {
                    "用于会话"
                },
            )
            .on_click(cx.listener(|app, _, w, cx| app.use_conversation(w, cx)))
        } else if no_host {
            primary_button("project-setup", "程序设置").on_click(cx.listener(|app, _, w, cx| {
                if let Some(PanelState::Project(p)) = &app.agents.panel
                    && !p.reviewing
                    && p.current(&app.shown)
                {
                    app.dismiss_kit(w, cx);
                    app.open_programs(w, cx);
                }
            }))
        } else {
            primary_button(
                "review-project",
                if p.reviewing {
                    "正在核对…"
                } else {
                    "核对项目"
                },
            )
            .on_click(cx.listener(|app, _, _, cx| app.review_project(cx)))
        };
        let mut footer = row()
            .flex_none()
            .gap(px(5.))
            .justify_between()
            .h(px(53.))
            .pl(px(inset - 7.))
            .pr(px(inset))
            .border_t_1()
            .border_color(rgb(c.rule));
        let left = if let Some(name) = p.native().map(str::to_owned) {
            control("restricted-agent")
                .child(icon(Icon::Lock, c.muted))
                .child("改用受限连接")
                .on_click(cx.listener(move |app, _, w, cx| {
                    if let Some(PanelState::Project(p)) = &app.agents.panel
                        && !p.reviewing
                        && p.current(&app.shown)
                        && p.native() == Some(name.as_str())
                    {
                        app.dismiss_kit(w, cx);
                        app.configure_model(&name, w, cx);
                    }
                }))
        } else if no_host {
            control("cancel-project")
                .child("取消")
                .on_click(cx.listener(|app, _, w, cx| app.dismiss_kit(w, cx)))
        } else {
            control("project-settings")
                .child(icon(Icon::Settings, c.muted))
                .child("程序设置")
                .on_click(cx.listener(|app, _, w, cx| {
                    if let Some(PanelState::Project(p)) = &app.agents.panel
                        && !p.reviewing
                        && p.current(&app.shown)
                    {
                        app.dismiss_kit(w, cx);
                        app.open_programs(w, cx);
                    }
                }))
        };
        footer = footer.child(left.text_size(px(12.)).px(px(7.)).gap(px(5.)));
        let mut action = action.h(px(30.)).px(px(11.)).text_size(px(13.)).gap(px(8.));
        if !narrow && !p.reviewing && p.native().is_some() {
            let key = if p.reviewed.is_some() {
                "Ctrl ↵"
            } else {
                "↵"
            };
            action = action.child(div().text_size(px(12.)).opacity(0.8).child(key));
        }
        panel.child(body).child(footer.child(action))
    }
}
