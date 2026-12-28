//! Selecting a row only inspects it. Project paths, restricted recipients and
//! terminal launchers never share settings or approval state.
use super::{
    location::{self, Candidate, Matches, Owner, Saved},
    *,
};
use crate::components::pane::{self, Role};
use gpui_kit::prelude::FluentBuilder as _;
use std::collections::BTreeMap;

#[derive(PartialEq, Clone)]
enum Selected {
    Project(&'static str),
    Installed(AgentProgram),
}

#[derive(Default)]
struct Editor {
    input: Option<Entity<InputState>>,
    found: Option<Matches>,
    defaults: Matches,
    stale: bool,
    pending: Option<Candidate>,
    lookup: Option<Id>,
    message: Option<&'static str>,
}

impl Editor {
    fn candidates(&self) -> &[Candidate] {
        &self.found.as_ref().unwrap_or(&self.defaults).candidates
    }
    fn typing(&self, cx: &App) -> bool {
        self.input
            .as_ref()
            .is_some_and(|i| !i.read(cx).value().is_empty() || i.read(cx).is_composing())
    }
}

#[derive(Default)]
pub(in crate::desk::ui) struct ProgramSettings {
    selected: Option<Selected>,
    other_entries: bool,
    saved: Option<Result<Saved, &'static str>>,
    editors: BTreeMap<&'static str, Editor>,
    scan: Option<Id>,
    scroll: ScrollHandle,
}

impl ProgramSettings {
    pub(in crate::desk::ui) fn selected(&self) -> bool {
        self.selected.is_some()
    }
    pub(in crate::desk::ui) fn composing(&self, cx: &App) -> bool {
        self.editors
            .values()
            .filter_map(|e| e.input.as_ref())
            .any(|f| f.read(cx).is_composing())
    }
    pub(in crate::desk::ui) fn dirty(&self, cx: &App) -> usize {
        self.editors
            .values()
            .filter(|e| e.pending.is_some() || e.typing(cx))
            .count()
    }
    fn loaded(&self, owner: Owner) -> Option<&Saved> {
        self.saved
            .as_ref()?
            .as_ref()
            .ok()
            .filter(|s| s.owner == owner)
    }
}

fn path_text(path: &std::path::Path) -> Div {
    div()
        .flex_none()
        .min_w_0()
        .text_size(px(13.))
        .line_height(px(20.))
        .whitespace_normal()
        .child(path.display().to_string())
}
fn note(s: impl Into<String>) -> Div {
    caption(s.into())
        .whitespace_normal()
        .line_height(px(20.))
        .flex_none()
}

impl Workbench {
    fn project_owner(&self) -> Option<Owner> {
        if self.offline.is_some() || self.read_denied {
            return None;
        }
        Owner::current(&self.shown)
    }

    pub(in crate::desk::ui) fn refresh_program_catalog(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.offline.is_some() || self.read_denied {
            return;
        }
        self.load_programs(cx);
        let Some(owner) = self.project_owner() else {
            return;
        };
        let Some(s) = &mut self.settings else { return };
        let token = Id::new_v4();
        s.programs.scan = Some(token);
        for e in s.programs.editors.values_mut() {
            e.lookup = None;
        }
        cx.spawn_in(w, async move |this, cx| {
            let (saved, rows) = cx
                .background_spawn(async move {
                    let saved = Saved::load(owner);
                    let rows = chat::composer::MODEL_EDITORS.map(|name| {
                        let stale = saved
                            .as_ref()
                            .ok()
                            .and_then(|s| s.get(name))
                            .is_some_and(|c| !c.matches());
                        (name, location::find(name).unwrap_or_default(), stale)
                    });
                    (saved, rows)
                })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                if app.project_owner() != Some(owner) {
                    return;
                }
                let Some(s) = &mut app.settings else { return };
                if s.programs.scan != Some(token) {
                    return;
                }
                s.programs.scan = None;
                s.programs.saved = Some(saved);
                for (name, found, stale) in rows {
                    let editor = s.programs.editors.entry(name).or_default();
                    editor.defaults = found;
                    editor.stale = stale;
                    if editor.pending.is_none() && !editor.typing(cx) {
                        editor.found = None;
                        editor.message = None;
                    }
                }
                if s.programs.selected.is_none()
                    && let Some(name) = chat::composer::MODEL_EDITORS.into_iter().find(|name| {
                        s.programs
                            .editors
                            .get(name)
                            .is_some_and(|e| e.defaults.automatic().is_some())
                            || s.programs
                                .loaded(owner)
                                .is_some_and(|v| v.get(name).is_some())
                    })
                {
                    app.select_entry(Selected::Project(name), false, w, cx);
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }

    fn select_entry(
        &mut self,
        selection: Selected,
        reveal: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_denied || self.offline.is_some() {
            return;
        }
        let owner = self.project_owner();
        let Some(s) = &mut self.settings else { return };
        match &selection {
            Selected::Project(name) => {
                if owner.is_none() {
                    return;
                }
                let editor = s.programs.editors.entry(name).or_default();
                if editor.input.is_none() && location::supported(&self.shown) {
                    let name = *name;
                    let field =
                        cx.new(|cx| InputState::new(w, cx).placeholder("命令名或程序绝对路径"));
                    cx.subscribe_in(&field, w, move |a, field, event: &InputEvent, _, cx| {
                        let Some(editor) = a
                            .settings
                            .as_mut()
                            .and_then(|s| s.programs.editors.get_mut(name))
                        else {
                            return;
                        };
                        if editor.input.as_ref() != Some(field) {
                            return;
                        }
                        match event {
                            InputEvent::Change => {
                                editor.lookup = None;
                                editor.pending = None;
                                editor.message = None;
                                editor.found = Some(Matches::default());
                                cx.notify();
                            }
                            InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                                a.find_program(name, cx)
                            }
                            _ => {}
                        }
                    })
                    .detach();
                    editor.input = Some(field);
                }
            }
            Selected::Installed(p) if !self.agents.programs.contains(p) => return,
            _ => {}
        }
        if s.programs.selected.as_ref() != Some(&selection) {
            self.agents.program_status = None;
            s.programs.scroll = ScrollHandle::new();
        }
        s.programs.selected = Some(selection);
        if reveal {
            self.inspect_program(w, cx)
        }
    }

    fn active_editor(&mut self, name: &'static str) -> Option<&mut Editor> {
        let owner = self.project_owner()?;
        let programs = &mut self.settings.as_mut()?.programs;
        if programs.scan.is_some() || programs.selected != Some(Selected::Project(name)) {
            return None;
        }
        programs.loaded(owner)?;
        programs.editors.get_mut(name)
    }

    fn browse_program(&mut self, name: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor(name) else {
            return;
        };
        let Some(field) = editor.input.clone() else {
            return;
        };
        if field.read(cx).is_composing() {
            return;
        }
        let token = Id::new_v4();
        editor.lookup = Some(token);
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            directories: false,
            files: true,
            multiple: false,
            prompt: Some("选择 Agent 程序".into()),
        });
        cx.spawn_in(w, async move |this, cx| {
            let selected = picker.await;
            let _ = this.update_in(cx, |a, w, cx| {
                let Some(editor) = a.active_editor(name) else {
                    return;
                };
                if editor.lookup != Some(token) {
                    return;
                }
                editor.lookup = None;
                match selected {
                    Ok(Ok(Some(files))) if files.len() == 1 && location::visible(&files[0]) => {
                        field.update(cx, |s, cx| {
                            s.set_value(files[0].to_string_lossy().into_owned(), w, cx)
                        });
                        a.find_program(name, cx);
                    }
                    Ok(Ok(None)) => {}
                    _ => editor.message = Some("无法选择程序，请直接输入可显示的绝对路径。"),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn find_program(&mut self, name: &'static str, cx: &mut Context<Self>) {
        let Some(e) = self.active_editor(name) else {
            return;
        };
        let Some(field) = &e.input else { return };
        if field.read(cx).is_composing() {
            return;
        }
        let text = field.read(cx).value().to_string();
        let query = if text.is_empty() {
            name.to_owned()
        } else {
            text
        };
        let token = Id::new_v4();
        e.lookup = Some(token);
        e.pending = None;
        e.message = None;
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_spawn(async move { location::find(&query) })
                .await;
            let _ = this.update(cx, |a, cx| {
                let Some(e) = a
                    .settings
                    .as_mut()
                    .and_then(|s| s.programs.editors.get_mut(name))
                else {
                    return;
                };
                if e.lookup != Some(token) {
                    return;
                }
                e.lookup = None;
                match found {
                    Ok(matches) => {
                        if matches.candidates.is_empty() {
                            e.message = Some(
                                "未找到可执行入口。桌面和终端的 PATH 可能不同，请选择程序文件。",
                            );
                        }
                        e.found = Some(matches);
                    }
                    Err(message) => {
                        e.message = Some(message);
                        e.found = Some(Matches::default());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_program(
        &mut self,
        name: &'static str,
        reset: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending {
            return;
        }
        let Some(owner) = self.project_owner() else {
            return;
        };
        let Some(e) = self.active_editor(name) else {
            return;
        };
        if e.lookup.is_some() || e.input.as_ref().is_some_and(|i| i.read(cx).is_composing()) {
            return;
        }
        let value = if reset {
            None
        } else if let Some(c) = &e.pending {
            Some(c.clone())
        } else {
            return;
        };
        let Some(s) = &mut self.settings else { return };
        let Some(saved) = s.programs.loaded(owner) else {
            return;
        };
        let result = saved.save(&self.shown, name, value.as_ref());
        let e = s.programs.editors.entry(name).or_default();
        if let Err(message) = result {
            e.message = Some(message);
        } else {
            if let Some(field) = &e.input {
                field.update(cx, |s, cx| s.set_value("", w, cx));
            }
            e.pending = None;
            e.found = None;
            self.refresh_program_catalog(w, cx);
            self.agents.program_status = Some(Ok(if reset {
                "已恢复自动查找。下次核对项目时生效。"
            } else {
                "已保存入口。下次核对项目时生效，当前会话保持原选择。"
            }
            .into()));
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn catalog_row(
        &self,
        selection: Selected,
        subtitle: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (name, glyph, id) = match &selection {
            Selected::Project(name) => (*name, Icon::Folder, format!("project-entry-{name}")),
            Selected::Installed(p) => (
                p.name.as_str(),
                Icon::Command,
                format!("installed-{}-{}", p.protocol, p.name),
            ),
        };
        let selected = self
            .settings
            .as_ref()
            .is_some_and(|s| s.programs.selected.as_ref() == Some(&selection));
        pane::entry(
            id.clone(),
            glyph,
            chat::agent_label(name).to_owned(),
            Some(subtitle),
            selected,
        )
        .debug_selector(|| id)
        .child(icon(Icon::Right, colors().muted))
        .on_click(cx.listener(move |a, _, w, cx| a.select_entry(selection.clone(), true, w, cx)))
    }

    pub(in crate::desk::ui) fn program_catalog(&self, heading: Div, cx: &mut Context<Self>) -> Div {
        let Some(s) = &self.settings else {
            return div();
        };
        let mut list = column()
            .id("program-catalog")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&s.scroll)
            .px_2()
            .py_2();
        let available = self.offline.is_none() && !self.read_denied;
        let heading = heading.when(available, |h| {
            h.child(
                control("refresh-programs")
                    .child(icon(Icon::Redo, colors().muted))
                    .child("重新检测")
                    .on_click(cx.listener(|a, _, w, cx| a.refresh_program_catalog(w, cx))),
            )
        });
        let main = column().flex_1().min_h_0().child(heading);
        if !available {
            return main.child(note("请先恢复本机访问。").p_4());
        }
        list = list.child(pane::group("本机程序"));
        if let Some(owner) = self.project_owner() {
            let state = &s.programs;
            for name in chat::composer::MODEL_EDITORS {
                let detail = if state.scan.is_some() {
                    "正在查找…".into()
                } else if let Some(saved) = state.loaded(owner) {
                    if let Some(c) = saved.get(name) {
                        format!(
                            "{} · {}",
                            if state.editors.get(name).is_some_and(|e| e.stale) {
                                "需重新核对"
                            } else {
                                "手选"
                            },
                            c.entry.display()
                        )
                    } else if let Some(first) =
                        state.editors.get(name).and_then(|e| e.defaults.automatic())
                    {
                        format!("自动 · {}", first.entry.display())
                    } else {
                        "未找到可用的默认入口".into()
                    }
                } else {
                    "请重新检测本机偏好".into()
                };
                list = list.child(self.catalog_row(Selected::Project(name), detail, cx));
            }
            let desk = &self.shown;
            let program = desk.agent_project();
            let model = chat::agent_label(desk.agent_name());
            list = list
                .child(note("这里的选择只在下次核对项目时生效。").px_2().py_1())
                .child(pane::rule())
                .child(pane::group("此次会话"))
                .child(
                    pane::fact(
                        "当前接收方",
                        if desk.agent_name() == "local" {
                            "本机记录".into()
                        } else {
                            model.to_string()
                        },
                    )
                    .px_2(),
                );
            if let Some(program) = program {
                list = list.child(path_text(program.program()).px_2());
            }
        } else {
            list =
                list.child(note("仅使用本机库主身份进入本地工作区时，可以查看项目程序。").px_2());
        }
        let expanded = s.programs.other_entries;
        list = list.child(pane::rule()).child(
            pane::entry(
                "other-programs",
                Icon::Command,
                "其他入口",
                Some("受限连接、自定义接收方和独立终端".into()),
                false,
            )
            .aria_expanded(expanded)
            .child(icon(
                if expanded { Icon::Down } else { Icon::Right },
                colors().muted,
            ))
            .on_click(cx.listener(|app, _, _, cx| {
                if let Some(s) = &mut app.settings {
                    s.programs.other_entries = !s.programs.other_entries;
                    cx.notify();
                }
            })),
        );
        main.child(if expanded {
            self.installed_programs(list, cx)
        } else {
            list
        })
    }

    // The modal and settings display the very same inventory, in the same order.
    // Only the modal exposes a direct command alongside the entry.
    pub(super) fn installed_programs(
        &self,
        mut list: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.agents.loading.is_some() {
            return list.child(note("正在检测…").px_2());
        }
        if let Some(error) = &self.agents.error {
            return list.child(note(error.clone()).text_color(rgb(colors().red)).px_2());
        }
        list = list.child(pane::group(if self.settings.is_some() {
            "受限连接与自定义接收方"
        } else {
            "会话接收方"
        }));
        if self.agents.recipients().next().is_none() {
            list = list.child(note("尚未检测到可用接收方。").px_2());
        }
        let entry = |p: &AgentProgram, cx: &mut Context<Self>| {
            let protocol = programs::protocol_label(&p.protocol);
            if self.settings.is_some() {
                return self.catalog_row(Selected::Installed(p.clone()), protocol.into(), cx);
            }
            let name = &p.name;
            let active = p.protocol != "tui" && self.shown.agent_name() == name;
            let path = if active && let Some(project) = self.shown.agent_project() {
                format!("本机项目 · {}", project.program().display())
            } else {
                format!("{protocol} · {}", p.program.display())
            };
            let detail = if active && let Some((model, _)) = self.shown.active_model() {
                format!("{model} · {path}")
            } else {
                path
            };
            pane::entry(
                format!("program-info-{name}"),
                Icon::Command,
                chat::agent_label(name),
                Some(detail.clone()),
                active,
            )
            .cursor_default()
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
            })
            .child(self.program_action(p, cx))
        };
        for p in self.agents.recipients() {
            list = list.child(entry(p, cx));
        }
        let mut terminals = self
            .agents
            .programs
            .iter()
            .filter(|p| p.protocol == "tui")
            .peekable();
        if terminals.peek().is_some() {
            list = list.child(pane::rule()).child(pane::group("独立终端"));
            for p in terminals {
                list = list.child(entry(p, cx));
            }
        }
        list.child(
            note("自定义程序在 shell-agents.toml 配置。修改后重新检测。")
                .px_2()
                .py_1(),
        )
    }

    pub(in crate::desk::ui) fn program_inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let Some(s) = &self.settings else {
            return div();
        };
        let mut content = column()
            .id("program-inspector")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_3()
            .py_3()
            .gap_2()
            .track_scroll(&s.programs.scroll);
        let mut footer = pane::footer();
        let visible = self.offline.is_none() && !self.read_denied;
        match s.programs.selected.as_ref().filter(|_| visible) {
            Some(Selected::Project(name)) if self.project_owner().is_some() => {
                content = content.child(title(chat::agent_label(name).to_owned()).flex_none());
                if s.programs.scan.is_some() {
                    content = content.child(note("正在查找本机程序…"));
                } else if let Some(Err(message)) = &s.programs.saved {
                    content = content.child(note(*message).text_color(rgb(colors().red)));
                } else if let Some(saved) = self.project_owner().and_then(|o| s.programs.loaded(o))
                    && let Some(e) = s.programs.editors.get(name)
                {
                    content = content.child(self.project_program_details(name, e, saved, cx));
                    if let Some(c) = &e.pending
                        && e.lookup.is_none()
                    {
                        let name = *name;
                        let pending = c.clone();
                        footer = footer.child(
                            primary_button("save-program", "保存入口")
                                .debug_selector(|| "save-program".into())
                                .on_click(cx.listener(move |a, _, w, cx| {
                                    if a.active_editor(name)
                                        .is_some_and(|e| e.pending.as_ref() == Some(&pending))
                                    {
                                        a.save_program(name, false, w, cx);
                                    }
                                })),
                        );
                    }
                } else {
                    content = content.child(note("请重新检测后核对程序。"));
                }
            }
            Some(Selected::Installed(p))
                if self.agents.loading.is_none() && self.agents.programs.contains(p) =>
            {
                content = content
                    .child(
                        title(chat::agent_label(&p.name).to_owned())
                            .flex_none()
                            .whitespace_normal(),
                    )
                    .child(pane::fact(
                        "连接方式",
                        programs::protocol_label(&p.protocol),
                    ))
                    .child(pane::rule())
                    .child(note("程序位置"))
                    .child(path_text(&p.program));
                if p.protocol == "tui" {
                    content = content.children(self.terminal_notice());
                } else {
                    content = content.child(note(
                        "选择接收方会返回会话。项目程序的路径偏好不影响此连接。",
                    ));
                }
                footer = footer.child(self.program_action(p, cx));
            }
            _ => content = content.child(note("当前程序不可用或已发生变化。请重新检测并选择。")),
        }
        pane::frame(Role::Inspect, width)
            .child(pane::header("程序详情"))
            .child(content.children(self.program_status()))
            .child(
                footer
                    .child(div().flex_1())
                    .child(self.program_toggle(true, cx)),
            )
    }

    fn project_program_details(
        &self,
        name: &'static str,
        e: &Editor,
        saved: &Saved,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = saved.get(name);
        let mut body = column()
            .flex_none()
            .gap_2()
            .child(pane::fact(
                "项目协议",
                if name == "codex" {
                    "Codex App Server"
                } else {
                    "OpenCode ACP"
                },
            ))
            .child(note(if current.is_some() {
                "已保存 · 本机当前库主"
            } else {
                "自动 · 桌面 PATH 首项"
            }));
        if let Some(c) = current.or(e.defaults.automatic()) {
            body = body.child(path_text(&c.entry));
            if c.target != c.entry {
                body = body.child(note("实际文件")).child(path_text(&c.target));
            }
        } else if e.defaults.first_blocked {
            body = body.child(note("首项不可用，未自动改选。"));
        } else {
            body = body.child(note("未找到程序。终端和桌面的 PATH 可能不同。"));
        }
        let enabled = location::supported(&self.shown);
        if e.stale {
            body = body.child(
                note("已保存的程序有变化，请重新选择。不会自动改用其他程序。")
                    .text_color(rgb(colors().amber)),
            );
        }
        if current.is_some() && enabled {
            body = body.child(
                button("auto-program", "恢复自动查找")
                    .debug_selector(|| "auto-program".into())
                    .on_click(cx.listener(move |a, _, w, cx| a.save_program(name, true, w, cx))),
            );
        }
        if let Some(field) = &e.input
            && enabled
        {
            body = body
                .child(pane::rule())
                .child(note("查找其他入口"))
                .child(
                    Input::new(field)
                        .aria_label("命令名或程序绝对路径")
                        .h(px(34.)),
                )
                .child(
                    row()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            button("check-program", "查找")
                                .on_click(cx.listener(move |a, _, _, cx| a.find_program(name, cx))),
                        )
                        .child(button("browse-program", "选择文件…").on_click(
                            cx.listener(move |a, _, w, cx| a.browse_program(name, w, cx)),
                        )),
                );
        } else {
            body = body.child(note("当前客户端只支持自动查找，无法保存手选路径。"));
        }
        if e.lookup.is_some() {
            return body.child(note("正在核对入口…"));
        }
        if let Some(message) = &e.message {
            body = body.child(note(*message).text_color(rgb(colors().amber)));
        } else if e.typing(cx) && e.found.as_ref().is_some_and(|m| m.candidates.is_empty()) {
            body = body.child(note("按 Enter 或点「查找」核对入口。"));
        }
        if !e.candidates().is_empty() {
            body = body.child(note(format!("可执行入口 · {} 个", e.candidates().len())));
        }
        for (i, c) in e.candidates().iter().enumerate() {
            let alias = c.alias_of(&e.candidates()[..i]);
            let mut line = column()
                .flex_none()
                .gap_1()
                .py_1()
                .child(path_text(&c.entry));
            if let Some(j) = alias {
                line = line.child(note(format!("第 {} 项的同文件入口", j + 1)));
            }
            if e.pending.as_ref() == Some(c) {
                line = line.child(note("待保存").text_color(rgb(colors().accent)));
                if c.entry != c.target {
                    line = line.child(note("实际文件")).child(path_text(&c.target));
                }
            } else if current == Some(c) {
                line = line.child(note("已保存"));
            } else if enabled {
                let selected = c.clone();
                line = line.child(
                    control(("pick-program", i))
                        .justify_start()
                        .px_0()
                        .aria_label(format!("选择入口 {}", c.entry.display()))
                        .child(if current.is_none() && e.defaults.automatic() == Some(c) {
                            "自动首选 · 固定此入口"
                        } else {
                            "选这个入口"
                        })
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            let Some(e) = a.active_editor(name) else {
                                return;
                            };
                            if e.candidates().contains(&selected) && e.lookup.is_none() {
                                e.pending = Some(selected.clone());
                                e.message = None;
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(line);
        }
        if e.pending.is_some() || e.typing(cx) {
            body = body.child(
                control("cancel-path")
                    .child("取消本次选择")
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if let Some(e) = a.active_editor(name) {
                            e.pending = None;
                            if let Some(i) = &e.input {
                                i.update(cx, |s, cx| s.set_value("", w, cx));
                            }
                            a.refresh_program_catalog(w, cx);
                        }
                    })),
            );
        }
        body.child(pane::rule()).child(note("查找只读取文件信息。请核对来源和协议，脚本及其依赖由你信任。选择项目时会再次核对，发送时程序可在本机环境运行。"))
    }
}
