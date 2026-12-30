//! Only a local, interactive conversation can bind a native program to a folder.
//! The chooser never writes a command, a path, or a prompt into the transcript.
mod choices;
mod view;
use super::*;
use choices::Choice;
use mcbtodo_client::desk::AgentProject;
use std::path::{Path, PathBuf};

pub(super) struct Picker {
    chat: Id,
    seen: Observation,
    choices: Vec<Choice>,
    selected: Option<usize>,
    loading: bool,
    inventory_issue: Option<&'static str>,
    directory: Entity<InputState>,
    reviewing: bool,
    reviewed: Option<AgentProject>,
    issue: Option<&'static str>,
}

impl Picker {
    fn choice(&self) -> Option<&Choice> {
        self.choices.get(self.selected?)
    }
    fn native(&self) -> Option<&str> {
        self.choice().filter(|p| p.project).map(|p| p.name.as_str())
    }

    fn current(&self, desk: &Desk) -> bool {
        self.seen.same_scope(desk)
            && self.chat == desk.conversation_id()
            && desk.can_select_project_agent()
    }
}

impl AgentKit {
    pub(in crate::desk::ui) fn project_title(&self) -> Option<&'static str> {
        match self.panel.as_ref()? {
            PanelState::Project(p) if p.issue.is_some() => Some("请检查项目"),
            PanelState::Project(p) if p.reviewed.is_some() => Some("核对项目"),
            PanelState::Project(_) => Some("选择项目"),
            #[cfg(feature = "team")]
            PanelState::Skills(_) => None,
        }
    }
}

impl Workbench {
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

    pub(in crate::desk::ui) fn open_active_project(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.project_ready() {
            self.error = Some("请先回到本机库主的会话并结束当前操作。".into());
            cx.notify();
            return;
        }
        self.dismiss_chat_controls(w, cx);
        let directory = cx.new(|cx| InputState::new(w, cx).placeholder("选择文件夹或输入绝对路径"));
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
            choices: Vec::new(),
            selected: None,
            loading: true,
            inventory_issue: None,
            directory: directory.clone(),
            reviewing: false,
            reviewed: None,
            issue: None,
        })));
        let desk = self.shown.clone();
        let token = Id::new_v4();
        self.agents.loading = Some(token);
        cx.spawn_in(w, async move |this, cx| {
            let (normal, hosts) = cx
                .background_spawn(async move { (desk.agent_programs(), choices::projects(&desk)) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(PanelState::Project(p)) = &app.agents.panel else {
                    if app.agents.loading == Some(token) {
                        app.agents.loading = None;
                    }
                    return;
                };
                if p.directory != directory {
                    return;
                }
                let current = p.current(&app.shown);
                let same = app.agents.loading == Some(token);
                let issue = match (&normal, &hosts) {
                    _ if !same || !current => Some("程序列表已变化，请重新打开。"),
                    (Err(_), _) => Some("会话程序读取失败，请在程序设置中检查配置。"),
                    (_, Err(reason)) => Some(*reason),
                    _ => None,
                };
                if same {
                    app.agents.loading = None;
                    if current {
                        app.agents.error = normal.as_ref().err().map(ToString::to_string);
                        app.agents.programs = normal.unwrap_or_default();
                    }
                }
                let choices = if same && current {
                    choices::inventory(&app.agents, &hosts.unwrap_or_default())
                } else {
                    vec![]
                };
                if let Some(PanelState::Project(p)) = &mut app.agents.panel {
                    p.selected = choices::initial(&choices, app.shown.agent_name());
                    p.choices = choices;
                    p.loading = false;
                    p.inventory_issue = issue;
                    // A conversation-only choice removes the path field. Keep
                    // Escape scoped to the sheet even after asynchronous discovery.
                    if p.choice().is_some_and(|c| !c.project) {
                        w.focus(&app.focus, cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn select_agent(
        &mut self,
        choice: &Choice,
        directory: &Entity<InputState>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(PanelState::Project(p)) = &mut self.agents.panel else {
            return;
        };
        if p.reviewing || p.directory != *directory || !p.current(&self.shown) {
            return;
        }
        let Some(index) = p.choices.iter().position(|c| c == choice) else {
            return;
        };
        p.selected = Some(index);
        p.reviewed = None;
        p.issue = None;
        if choice.project {
            p.directory.update(cx, |s, cx| s.focus(w, cx));
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    // Changing a recipient cannot bind the directory, attach a file or send a
    // draft. Recheck the actual executable and protocol, including same-name
    // replacements, before passing it through the existing recipient flow.
    fn use_conversation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.project_ready() {
            return;
        }
        let Some(PanelState::Project(p)) = &mut self.agents.panel else {
            return;
        };
        if !p.current(&self.shown) || p.reviewing {
            return;
        }
        let Some(choice) = p.choice().filter(|c| !c.project).cloned() else {
            return;
        };
        let Some(program) = choice.recipient.clone() else {
            return;
        };
        let directory = p.directory.clone();
        p.reviewing = true;
        p.issue = None;
        let desk = self.shown.clone();
        cx.spawn_in(w, async move |this, cx| {
            let programs = cx
                .background_spawn(async move { desk.agent_programs() })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                let ready = app.project_ready();
                let Some(PanelState::Project(p)) = &mut app.agents.panel else {
                    return;
                };
                if p.directory != directory {
                    return;
                }
                p.reviewing = false;
                if !ready
                    || !p.current(&app.shown)
                    || p.choice() != Some(&choice)
                    || !programs.as_ref().is_ok_and(|list| list.contains(&program))
                    || !app.agents.programs.contains(&program)
                {
                    p.issue = Some("程序或会话已变化，请重新选择。");
                    cx.notify();
                    return;
                }
                app.dismiss_kit(w, cx);
                app.choose_recipient(&program.name, w, cx);
            });
        })
        .detach();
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
        let Some(agent) = p.native().map(str::to_owned) else {
            p.reviewing = false;
            p.issue = Some("请选择支持本机目录的程序。");
            cx.notify();
            return;
        };
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let original = path.clone();
            let name = agent.clone();
            let result = cx
                .background_spawn(async move { location::review(&desk, &name, &path) })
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
                    && p.native() == Some(agent.as_str())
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
        let Some(project) = p.reviewed.clone().filter(|v| Some(v.agent()) == p.native()) else {
            return;
        };
        self.dismiss_kit(w, cx);
        self.submit(Source::Project(Box::new(project)), w, cx);
    }
}

fn displayable(path: &Path) -> bool {
    path.to_str()
        .is_some_and(|s| !s.chars().any(char::is_control))
}
