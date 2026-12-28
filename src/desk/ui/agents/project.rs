//! Only a local, interactive conversation can bind a native program to a folder.
//! The chooser never writes a command, a path, or a prompt into the transcript.
use super::*;
use mcbtodo_client::desk::AgentProject;
use std::path::{Path, PathBuf};

pub(super) struct Picker {
    chat: Id,
    seen: Observation,
    agent: &'static str,
    directory: Entity<InputState>,
    reviewing: bool,
    reviewed: Option<AgentProject>,
    issue: Option<&'static str>,
}

impl Picker {
    fn current(&self, desk: &Desk) -> bool {
        self.seen.same_scope(desk)
            && self.chat == desk.conversation_id()
            && desk.can_select_project_agent()
    }
}

impl AgentKit {
    pub(in crate::desk::ui) fn project_title(&self) -> Option<&'static str> {
        let p = match self.panel.as_ref()? {
            PanelState::Project(p) => p,
            #[cfg(feature = "team")]
            PanelState::Skills(_) => return None,
        };
        Some(if p.issue.is_some() {
            "请检查项目"
        } else if p.reviewed.is_some() {
            "核对项目"
        } else {
            "选择项目"
        })
    }
}

impl Workbench {
    pub(in crate::desk::ui) fn open_active_project(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = if self.shown.agent_name() == "opencode" {
            "opencode"
        } else {
            "codex"
        };
        self.open_project(name, w, cx);
    }

    fn project_ready(&self) -> bool {
        self.page == Page::Chat
            && !self.sending
            && !self.read_denied
            && self.offline.is_none()
            && self.form.is_none()
            && !self.shown.confirm
            && self.settings.is_none()
            && self.shown.can_select_project_agent()
    }

    pub(in crate::desk::ui) fn open_project(
        &mut self,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_ready() {
            self.error = Some("请先回到本机库主的会话并结束当前操作。".into());
            cx.notify();
            return;
        }
        self.dismiss_chat_controls(w, cx);
        let agent = if name == "opencode" {
            "opencode"
        } else {
            "codex"
        };
        let directory =
            cx.new(|cx| InputState::new(w, cx).placeholder("选择目录，或输入项目的绝对路径"));
        if let Some(project) = self.shown.agent_project()
            && let Some(path) = project.path().to_str()
        {
            directory.update(cx, |field, cx| field.set_value(path.to_owned(), w, cx));
        }
        cx.subscribe_in(&directory, w, |app, field, event: &InputEvent, w, cx| {
            let Some(PanelState::Project(p)) = &mut app.agents.panel else {
                return;
            };
            if *field != p.directory || field.read(cx).is_composing() {
                return;
            }
            match event {
                InputEvent::Change => {
                    p.reviewed = None;
                    p.issue = None;
                    cx.notify();
                }
                InputEvent::PressEnter {
                    secondary: true, ..
                } if p.reviewed.is_some() => app.use_project(w, cx),
                InputEvent::PressEnter { .. } => app.review_project(cx),
                _ => {}
            }
        })
        .detach();
        directory.update(cx, |field, cx| field.focus(w, cx));
        self.agents.panel = Some(PanelState::Project(Box::new(Picker {
            chat: self.shown.conversation_id(),
            seen: Observation::capture(&self.shown),
            agent,
            directory,
            reviewing: false,
            reviewed: None,
            issue: None,
        })));
        cx.notify();
    }

    fn browse_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(PanelState::Project(p)) = &mut self.agents.panel else {
            return;
        };
        if p.reviewing {
            return;
        }
        p.reviewing = true;
        let directory = p.directory.clone();
        let before = directory.read(cx).value();
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            directories: true,
            files: false,
            multiple: false,
            prompt: Some("选择项目目录".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let selected = picker.await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(PanelState::Project(p)) = &mut app.agents.panel else {
                    return;
                };
                if p.directory != directory {
                    return;
                }
                p.reviewing = false;
                if !p.current(&app.shown) || directory.read(cx).value() != before {
                    cx.notify();
                    return;
                }
                match selected {
                    Ok(Ok(Some(dirs))) if dirs.len() == 1 => {
                        p.reviewed = None;
                        if let Some(path) = dirs[0]
                            .to_str()
                            .filter(|s| !s.chars().any(char::is_control))
                        {
                            directory.update(cx, |s, cx| s.set_value(path.to_owned(), w, cx));
                            p.issue = None;
                        } else {
                            p.issue = Some("请选择路径可完整显示的项目目录。");
                        }
                    }
                    Ok(Ok(_)) => {}
                    _ => p.issue = Some("无法打开系统选择器，请直接输入项目的绝对路径。"),
                }
                directory.update(cx, |s, cx| s.focus(w, cx));
                cx.notify();
            });
        })
        .detach();
    }

    fn review_project(&mut self, cx: &mut Context<Self>) {
        if !self.project_ready() {
            return;
        }
        let Some(PanelState::Project(p)) = &mut self.agents.panel else {
            return;
        };
        if !p.current(&self.shown) || p.reviewing || p.directory.read(cx).is_composing() {
            return;
        }
        let directory = p.directory.clone();
        let path = PathBuf::from(directory.read(cx).value().as_str());
        p.reviewed = None;
        let access = self.shown.agent_access();
        if let Some(reason) = access.blocked(false) {
            p.issue = Some(reason);
            cx.notify();
            return;
        }
        if access.enabled(mcbtodo_client::desk::AgentCapability::Tools) != Some(true) {
            p.issue = Some("本机项目需要工具权限。请核对「发送与工具」，也可以改用受限连接。");
            cx.notify();
            return;
        }
        if !path.is_absolute() || !displayable(&path) {
            p.issue = Some("请输入绝对路径，或用「浏览」选择一个目录。");
            cx.notify();
            return;
        }
        p.reviewing = true;
        p.issue = None;
        let agent = p.agent;
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let original = path.clone();
            let result = cx
                .background_spawn(async move { location::review(&desk, agent, &path) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(PanelState::Project(p)) = &mut app.agents.panel else {
                    return;
                };
                if p.directory != directory {
                    return;
                }
                p.reviewing = false;
                if p.current(&app.shown)
                    && p.agent == agent
                    && directory.read(cx).value().as_str() == original.as_os_str()
                {
                    match result {
                        Ok(project)
                            if displayable(project.program()) && displayable(project.path()) =>
                        {
                            p.reviewed = Some(project)
                        }
                        Err(reason) => p.issue = Some(reason),
                        Ok(_) => p.issue = Some("程序或项目路径无法完整显示。请重新选择。"),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn use_project(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.project_ready() {
            return;
        }
        let Some(PanelState::Project(p)) = &self.agents.panel else {
            return;
        };
        if !p.current(&self.shown) || p.reviewing || p.directory.read(cx).is_composing() {
            return;
        }
        let Some(project) = p.reviewed.clone() else {
            return;
        };
        self.dismiss_kit(w, cx);
        self.submit(Source::Project(Box::new(project)), w, cx);
    }

    pub(super) fn project_panel(
        &self,
        p: &Picker,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = dialog(width)
            .p_4()
            .gap_3()
            .max_h(px((height - 28.).max(170.)))
            .child(
                row()
                    .justify_between()
                    .child(title("在本机项目中工作"))
                    .child(self.close_kit(cx)),
            );
        if !p.current(&self.shown) || !self.project_ready() {
            return panel.child(caption("身份或会话已变化。请关闭后重新选择。"));
        }
        let mut agents = row().gap_2().child(chat::section("程序"));
        for agent in ["codex", "opencode"] {
            let selected = p.agent == agent;
            agents = agents.child(
                control(agent)
                    .child(chat::agent_label(agent))
                    .bg(rgb(if selected {
                        colors().selected_tint
                    } else {
                        colors().panel
                    }))
                    .text_color(rgb(if selected {
                        colors().accent
                    } else {
                        colors().text
                    }))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if let Some(PanelState::Project(p)) = &mut app.agents.panel
                            && !p.reviewing
                            && !selected
                        {
                            p.agent = agent;
                            p.reviewed = None;
                            p.issue = None;
                            p.directory.update(cx, |s, cx| s.focus(w, cx));
                            cx.notify();
                        }
                    })),
            );
        }
        let folder = row()
            .gap_2()
            .child(div().flex_1().min_w_0().child(Input::new(&p.directory)))
            .child(
                button("project-folder", "浏览…")
                    .on_click(cx.listener(|app, _, w, cx| app.browse_project(w, cx))),
            );
        let warning = "程序使用你的系统账号、原有登录和工具，能访问该账号可见的文件。项目目录是启动位置，操作可能修改其他目录、联网或计费。工具权限和审批沿用原程序设置。";
        let mut detail = column()
            .id("project-review")
            .overflow_y_scroll()
            .gap_2()
            .child(agents)
            .child(folder)
            .child(caption(warning).line_height(px(20.)));
        if let Some(issue) = p.issue {
            detail = detail.child(caption(issue).text_color(rgb(colors().amber)));
        }
        let action = if let Some(project) = &p.reviewed {
            detail = detail
                .child(chat::rule())
                .child(caption(format!(
                    "{} · {}",
                    chat::agent_label(project.agent()),
                    project.program().display()
                )))
                .child(
                    caption(format!("工作目录 · {}", project.path().display()))
                        .text_color(rgb(colors().text)),
                )
                .child(caption("仅选择程序和项目。回到会话再发送问题。"));
            primary_button("use-project", "使用此项目 · Ctrl+Enter")
                .on_click(cx.listener(|app, _, w, cx| app.use_project(w, cx)))
        } else {
            primary_button(
                "review-project",
                if p.reviewing {
                    "正在检查…"
                } else {
                    "核对项目 · Enter"
                },
            )
            .on_click(cx.listener(|app, _, _, cx| app.review_project(cx)))
        };
        panel.child(detail).child(
            row()
                .justify_between()
                .child(
                    control("restricted-agent")
                        .child("改用受限连接…")
                        .on_click(cx.listener(|app, _, w, cx| {
                            if let Some(PanelState::Project(p)) = &app.agents.panel {
                                let name = p.agent;
                                app.dismiss_kit(w, cx);
                                app.configure_model(name, w, cx);
                            }
                        })),
                )
                .child(action),
        )
    }
}

fn displayable(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| !s.chars().any(char::is_control))
}
