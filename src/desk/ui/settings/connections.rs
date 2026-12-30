//! Device-only connection inspector. Discovery is explicit and never dispatches a prompt.
use super::chat::composer::{LOCAL_MODEL_EDITORS, MODEL_EDITORS, model_program};
use super::*;
use mcbtodo_client::desk::{AgentProgram, ModelService};
mod services;

/// A settings search result can navigate to a connection, never activate it.
#[derive(Clone, PartialEq)]
pub(super) struct Target {
    pub(super) agent: &'static str,
    pub(super) title: String,
    source: SourceRow,
}

#[derive(Clone, PartialEq)]
enum SourceRow {
    Existing(String),
    Service(ModelService),
}

pub(super) fn targets(desk: &Desk) -> Vec<Target> {
    let mut rows = Vec::new();
    for agent in MODEL_EDITORS.into_iter().chain(LOCAL_MODEL_EDITORS) {
        if MODEL_EDITORS.contains(&agent)
            && let Ok(labels) = desk.existing_models(agent)
        {
            rows.extend(labels.into_iter().map(|label| {
                let title = short_model(&label).to_owned();
                Target {
                    agent,
                    title,
                    source: SourceRow::Existing(label),
                }
            }));
        }
        if let Ok(services) = desk.services(agent) {
            rows.extend(services.into_iter().map(|s| Target {
                agent,
                title: format!("{} · {}", s.name, s.model),
                source: SourceRow::Service(s),
            }));
        }
    }
    rows
}

fn short_model(label: &str) -> &str {
    label
        .split_once(" · http")
        .map_or(label, |(model, _)| model)
}

const VISIBLE_MODELS: usize = 5;

enum Existing {
    Models {
        choices: Vec<String>,
        has_default: bool,
    },
    Unavailable(String),
}

impl Existing {
    // Existing clients own their default. Another model from the same account
    // can be used for this chat without changing either client's configuration.
    fn discover(default: Result<String, String>, mut choices: Vec<String>) -> Self {
        let has_default = default.is_ok();
        match default {
            Ok(label) => {
                choices.retain(|m| m != &label);
                choices.insert(0, label);
            }
            Err(message) if choices.is_empty() => return Self::Unavailable(message),
            Err(_) => {}
        }
        Self::Models {
            choices,
            has_default,
        }
    }
    fn default_index(&self) -> Option<usize> {
        matches!(
            self,
            Self::Models {
                has_default: true,
                ..
            }
        )
        .then_some(0)
    }
    fn selected(&self, current: Option<&str>) -> Option<usize> {
        match (self, current) {
            (Self::Models { choices, .. }, Some(label)) => {
                choices.iter().position(|id| id == label)
            }
            _ => self.default_index(),
        }
    }
    fn label(&self, choice: Option<usize>) -> Option<&str> {
        let Self::Models { choices, .. } = self else {
            return None;
        };
        choices.get(choice?).map(String::as_str)
    }
}

struct Provider {
    name: &'static str,
    program_error: Option<String>,
    account: Existing,
    local: Option<(String, String)>,
    preferred: Option<String>,
    services: Vec<ModelService>,
    peers: std::collections::BTreeMap<Id, Vec<String>>,
}

impl Provider {
    fn probe(desk: &Desk, name: &'static str) -> Self {
        let programs = if LOCAL_MODEL_EDITORS.contains(&name) {
            desk.agent_programs().unwrap_or_default()
        } else {
            vec![]
        };
        Self::inspect(desk, name, &programs)
    }

    fn installed(name: &str, programs: &[AgentProgram]) -> bool {
        programs
            .iter()
            .any(|p| p.name == name && model_program(name, &p.protocol))
    }

    fn inspect(desk: &Desk, name: &'static str, programs: &[AgentProgram]) -> Self {
        let program_error = if LOCAL_MODEL_EDITORS.contains(&name) {
            (!Self::installed(name, programs))
                .then(|| format!("未检测到可用的 {}", agent_label(name)))
        } else {
            desk.native_program(name).err().map(|e| e.to_string())
        };
        let services = desk.service_options(name);
        let program_error = services
            .as_ref()
            .err()
            .map(|e| e.to_string())
            .or(program_error);
        let account = match &program_error {
            None if LOCAL_MODEL_EDITORS.contains(&name) => {
                Existing::Unavailable("仅使用本机服务".into())
            }
            None => Existing::discover(
                desk.existing_model(name).map_err(|e| e.to_string()),
                desk.existing_models(name).unwrap_or_default(),
            ),
            Some(error) => Existing::Unavailable(error.clone()),
        };
        Self {
            name,
            local: program_error
                .is_none()
                .then(|| desk.local_model(name))
                .flatten(),
            program_error,
            account,
            preferred: MODEL_EDITORS
                .contains(&name)
                .then(|| desk.default_existing(name))
                .flatten(),
            peers: services
                .as_ref()
                .ok()
                .into_iter()
                .flatten()
                .map(|(s, p)| (s.id, p.clone()))
                .collect(),
            services: services
                .unwrap_or_default()
                .into_iter()
                .map(|(s, _)| s)
                .collect(),
        }
    }

    // Only a service bound to this client counts. A shared endpoint
    // that belongs to another program cannot stand in for an installation.
    fn local_client(desk: &Desk, name: &'static str, programs: &[AgentProgram]) -> Option<Self> {
        let provider = Self::inspect(desk, name, programs);
        provider.available_locally(programs).then_some(provider)
    }

    fn available_locally(&self, programs: &[AgentProgram]) -> bool {
        Self::installed(self.name, programs) || self.services.iter().any(|s| !s.model.is_empty())
    }

    fn stale_default(&self) -> Option<&str> {
        self.preferred
            .as_deref()
            .filter(|label| self.account.selected(Some(label)).is_none())
    }

    fn status(&self) -> (&'static str, u32) {
        if self.program_error.is_some() {
            ("需安装或修复", colors().amber)
        } else if self.stale_default().is_some() {
            ("默认连接已失效", colors().amber)
        } else if self.preferred.is_some() || self.services.iter().any(|s| s.default) {
            ("已设置默认连接", colors().info)
        } else if self.account.default_index().is_some() {
            ("已找到配置", colors().positive)
        } else if self.local.is_some() {
            ("已设本机模型", colors().info)
        } else if self.services.iter().any(|s| !s.model.is_empty()) {
            ("已绑定本机服务", colors().info)
        } else if !self.services.is_empty() {
            ("可绑定共享服务", colors().info)
        } else if matches!(self.account, Existing::Models { .. }) {
            ("请选择模型", colors().info)
        } else {
            ("已安装", colors().muted)
        }
    }

    fn rank(&self) -> u8 {
        if self.program_error.is_some() {
            0
        } else if self.preferred.is_some() || self.services.iter().any(|s| s.default) {
            5
        } else if self.account.default_index().is_some() {
            4
        } else if self.local.is_some() || self.services.iter().any(|s| !s.model.is_empty()) {
            3
        } else if matches!(self.account, Existing::Models { .. }) {
            2
        } else {
            1
        }
    }
}

fn preferred(providers: &[Provider], requested: &str) -> usize {
    providers
        .iter()
        .position(|p| p.name == requested)
        .unwrap_or_else(|| {
            providers
                .iter()
                .enumerate()
                .rev()
                .max_by_key(|(_, p)| p.rank())
                .map_or(0, |(i, _)| i)
        })
}

impl ModelSettings {
    pub(super) fn blocked(&self, cx: &App) -> bool {
        let form = &self.forms[self.selected];
        form.search.read(cx).is_composing() || form.editor.blocked(cx)
    }
}

impl Settings {
    pub(in crate::desk) fn dirty_connections(&self, cx: &App) -> usize {
        #[cfg(target_os = "linux")]
        let paths = self.programs.dirty(cx);
        #[cfg(not(target_os = "linux"))]
        let paths = 0;
        paths
            + usize::from(self.hours_changed(cx))
            + usize::from(self.access.dirty())
            + self.connections.as_ref().map_or(0, |model| {
                model
                    .forms
                    .iter()
                    .filter(|form| form.editor.dirty(cx))
                    .count()
            })
    }
}

pub(in crate::desk) struct ModelSettings {
    forms: Vec<Connection>,
    selected: usize,
}

// Switching clients must not discard a partially entered local address or
// interpret an index in a different client's list of models.
#[derive(Default, Clone, Copy)]
enum ConnectionCheck {
    #[default]
    Unknown,
    Config,
    Reachable,
    Failed,
}

struct Connection {
    provider: Provider,
    checked: ConnectionCheck,
    personal: bool,
    choice: Option<usize>,
    search: Entity<InputState>,
    editor: services::Editor,
    lookup: Option<gpui_kit::Task<()>>,
    choices: Vec<String>,
    problem: Option<String>,
    status: Option<String>,
}

impl Workbench {
    pub(in crate::desk) fn open_agent_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.select_settings(Tab::Programs, w, cx) {
            #[cfg(target_os = "linux")]
            self.inspect_current_program(w, cx);
        }
    }

    pub(in crate::desk) fn load_connections_if_needed(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.offline.is_some()
            || !self
                .settings
                .as_ref()
                .is_some_and(|s| s.tab == Tab::Programs && s.connections.is_none())
        {
            return;
        }
        let current = match (self.shown.agent_name(), self.shown.last_model()) {
            ("local", Some((name, _, _))) => name,
            (name, _) => name,
        };
        let mut providers = MODEL_EDITORS
            .into_iter()
            .map(|name| Provider::probe(&self.shown, name))
            .collect::<Vec<_>>();
        let programs = self.shown.agent_programs().unwrap_or_default();
        providers.extend(
            LOCAL_MODEL_EDITORS
                .into_iter()
                .filter_map(|name| Provider::local_client(&self.shown, name, &programs)),
        );
        let selected = preferred(&providers, current);

        let forms = providers
            .into_iter()
            .map(|provider| self.connection_form(provider, w, cx))
            .collect();
        if let Some(settings) = &mut self.settings {
            settings.connections = Some(ModelSettings { forms, selected });
            cx.notify();
        }
    }

    fn connection_mut(&mut self) -> Option<&mut Connection> {
        let panel = self.settings.as_mut()?.connections.as_mut()?;
        Some(&mut panel.forms[panel.selected])
    }

    pub(in crate::desk::ui) fn configure_model(
        &mut self,
        requested: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.offline.is_some() || self.form.is_some() || self.shown.confirm {
            self.error = Some("请先恢复连接并完成当前操作。".into());
            cx.notify();
            return;
        }
        if self.select_settings(Tab::Programs, window, cx) {
            if !self.select_model_provider(requested) && LOCAL_MODEL_EDITORS.contains(&requested) {
                self.refresh_connections(None, window, cx);
                if !self.select_model_provider(requested) {
                    self.error = Some("程序已变化，请重新检测。".into());
                    cx.notify();
                    return;
                }
            }
            self.inspect_program(window, cx);
        }
    }

    pub(in crate::desk::ui) fn select_model_provider(&mut self, requested: &str) -> bool {
        if let Some(panel) = self.settings.as_mut().and_then(|s| s.connections.as_mut())
            && let Some(index) = panel
                .forms
                .iter()
                .position(|f| f.provider.name == requested)
        {
            panel.selected = index;
            #[cfg(target_os = "linux")]
            {
                let name = panel.forms[index].provider.name;
                if let Some(s) = &mut self.settings {
                    s.programs.native(name);
                }
            }
            return true;
        }
        false
    }

    pub(super) fn select_connection(
        &mut self,
        target: &Target,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.offline.is_some() {
            return;
        }
        if !self.select_settings(Tab::Programs, w, cx) || !self.select_model_provider(target.agent)
        {
            return;
        }
        self.inspect_program(w, cx);
        self.switch_source(matches!(target.source, SourceRow::Existing(_)), w, cx);
        let Some(form) = self.connection_mut() else {
            return;
        };
        form.reset_status();
        let options = &form.provider.account;
        match &target.source {
            SourceRow::Existing(label) => {
                form.choice = options.selected(Some(label));
                if form.choice.is_none() {
                    form.problem = Some("该配置已变化，请重新检测。".into());
                }
                form.search
                    .update(cx, |s, cx| s.set_value(target.title.clone(), w, cx));
            }
            SourceRow::Service(item) => {
                if !form.provider.services.contains(item) {
                    form.problem = Some("该服务已变化，请重新检测。".into());
                } else if form.editor.original.as_ref() != Some(item) {
                    self.switch_service(Some(item.clone()), w, cx);
                }
            }
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn inspect_preferred_model(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(name) = self.preferred_program() {
            self.select_model_provider(name);
            self.inspect_program(w, cx);
        }
    }
    pub(in crate::desk::ui) fn preferred_program(&self) -> Option<&'static str> {
        let p = self.settings.as_ref()?.connections.as_ref()?;
        Some(p.forms[p.selected].provider.name)
    }
    pub(in crate::desk::ui) fn model_editors(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.settings
            .as_ref()
            .and_then(|s| s.connections.as_ref())
            .into_iter()
            .flat_map(|p| p.forms.iter().map(|f| f.provider.name))
    }
    pub(in crate::desk::ui) fn native_summary(&self, name: &str, cx: &App) -> String {
        let Some(f) = self
            .settings
            .as_ref()
            .and_then(|s| s.connections.as_ref())
            .and_then(|p| p.forms.iter().find(|f| f.provider.name == name))
        else {
            return "正在检测…".into();
        };
        let p = &f.provider;
        if f.editor.dirty(cx) {
            return "未保存".into();
        }
        if p.program_error.is_some() || p.stale_default().is_some() {
            return p.status().0.into();
        }
        if let Some(id) = p.preferred.as_deref() {
            return short_model(id).to_owned();
        }
        if let Some(d) = p.services.iter().find(|r| r.default) {
            return d.model.clone();
        }
        p.status().0.into()
    }
    pub(super) fn select_local_services(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.switch_source(false, w, cx);
    }

    fn switch_source(&mut self, personal: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(form) = self.connection_mut() {
            if personal && !MODEL_EDITORS.contains(&form.provider.name) {
                return;
            }
            if form.personal != personal {
                form.personal = personal;
                form.reset_status();
            }
            if !personal && form.editor.original.is_none() {
                form.editor.endpoint.update(cx, |s, cx| {
                    s.focus(w, cx);
                    s.select_all(w, cx);
                });
            } else {
                w.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    fn connection_form(
        &self,
        provider: Provider,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Connection {
        let active = self
            .shown
            .active_model()
            .filter(|_| self.shown.agent_name() == provider.name);
        let invalid = if active.is_some() {
            self.shown
                .validate_active_service()
                .err()
                .map(|e| e.to_string())
        } else {
            None
        };
        let active = active.filter(|_| invalid.is_none());
        let personal = MODEL_EDITORS.contains(&provider.name)
            && active.map_or_else(
                || {
                    provider.preferred.is_some()
                        || provider.local.is_none()
                            && matches!(&provider.account, Existing::Models { .. })
                },
                |(_, personal)| personal,
            );
        let choice = provider.account.selected(
            active
                .filter(|(_, existing)| *existing)
                .map(|(label, _)| label)
                .or(provider.preferred.as_deref()),
        );
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("筛选供应商或模型"));
        cx.subscribe_in(&search, window, |app, input, event: &InputEvent, _, cx| {
            if let Some(form) = app.connection_mut()
                && form.search == *input
                && matches!(event, InputEvent::Change)
                && form.personal
            {
                form.lookup = None;
                form.checked = ConnectionCheck::Unknown;
                form.status = None;
                cx.notify();
            }
        })
        .detach();
        let current = active
            .filter(|(_, existing)| !*existing)
            .and_then(|(model, _)| {
                Some((self.shown.active_endpoint()?.to_string(), model.to_string()))
            });
        let editor = services::Editor::initial(&provider, current, window, cx);
        Connection {
            provider,
            checked: ConnectionCheck::Unknown,
            personal,
            choice,
            search,
            editor,
            lookup: None,
            choices: vec![],
            problem: invalid,
            status: None,
        }
    }

    // A shared edit can invalidate a sibling's selection even when its
    // inspector is folded. Re-read it without replacing any typed draft.
    pub(in crate::desk::ui) fn refresh_connections(
        &mut self,
        except: Option<&str>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.settings.as_mut().and_then(|s| s.connections.as_mut()) else {
            return;
        };
        let programs = self.shown.agent_programs().unwrap_or_default();
        for form in &mut panel.forms {
            let name = form.provider.name;
            if Some(name) == except || form.editor.blocked(cx) {
                continue;
            }
            let provider = Provider::inspect(&self.shown, name, &programs);
            form.reset_status();
            form.editor.refresh(&provider, w, cx);
            form.rebind(provider);
        }
        let missing = LOCAL_MODEL_EDITORS
            .into_iter()
            .filter(|name| !panel.forms.iter().any(|f| f.provider.name == *name))
            .filter_map(|name| Provider::local_client(&self.shown, name, &programs))
            .collect::<Vec<_>>();
        for provider in missing {
            let form = self.connection_form(provider, w, cx);
            if let Some(panel) = self.settings.as_mut().and_then(|s| s.connections.as_mut()) {
                panel.forms.push(form);
            }
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn refresh_provider(
        &mut self,
        name: &'static str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending {
            return;
        }
        let provider = Provider::probe(&self.shown, name);
        if let Some(form) = self.connection_mut() {
            if form.provider.name != name {
                return;
            }
            form.reset_status();
            form.editor.refresh(&provider, w, cx);
            form.rebind(provider);
            w.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn use_model(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.offline.is_some() || self.form.is_some() || self.shown.confirm {
            return;
        }
        let Some(settings) = self.connection_mut() else {
            return;
        };
        let Some(command) = settings.selection(cx) else {
            return;
        };
        settings.problem = None;
        self.submit(Source::Button(DeskAction::Agent(command)), w, cx);
    }

    pub(in crate::desk) fn finish_model_setup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_none() {
            return;
        }
        if let Some(error) = self.error.take() {
            #[cfg(target_os = "linux")]
            if self
                .settings
                .as_ref()
                .is_some_and(|s| s.tab == Tab::Programs && !s.programs.is_native())
            {
                self.agents.program_status = Some(Err(error));
                return;
            }
            if let Some(panel) = self.connection_mut() {
                panel.problem = Some(error);
            }
        } else {
            self.close_settings(w, cx);
            if self.settings.is_none() && self.page != Page::Chat {
                self.navigate(Page::Chat, w, cx);
            }
        }
    }

    fn model_list(
        &self,
        models: &[String],
        choice: Option<usize>,
        personal: bool,
        form: &Connection,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Stateful<Div> {
        let mut list = column()
            .id(if personal {
                "existing-models"
            } else {
                "models"
            })
            .flex_none()
            .max_h(px(34. * if personal { VISIBLE_MODELS as f32 } else { 3. }))
            .overflow_y_scroll();
        let query = form.query(cx);
        let mut count = 0;
        for (index, id) in models.iter().enumerate() {
            if !query.is_empty() && !id.to_lowercase().contains(&query) {
                continue;
            }
            count += 1;
            let selected = choice == Some(index);
            let hint = id.clone();
            let badge = if personal && form.provider.preferred.as_ref() == Some(id) {
                Some("本机默认")
            } else if personal
                && models.len() > 1
                && form.provider.account.default_index() == Some(index)
            {
                Some("原程序默认")
            } else {
                None
            };
            let model = short_model(id);
            list = list.child(
                control(("select-model", index))
                    .h(px(34.))
                    .justify_start()
                    .aria_label(id.clone())
                    .aria_selected(selected)
                    .text_size(px(13.))
                    .text_color(rgb(if selected {
                        colors().text
                    } else {
                        colors().subtle
                    }))
                    .when(selected, |line| {
                        line.font_weight(FontWeight::MEDIUM).bg(rgb(colors().hover))
                    })
                    .child(div().min_w_0().flex_1().truncate().child(model.to_owned()))
                    .children(badge.map(caption))
                    .children(selected.then(|| icon(Icon::Check, colors().text)))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if let Some(settings) = app.connection_mut()
                            && settings.personal == personal
                        {
                            if personal {
                                settings.choice = Some(index);
                                settings.reset_status();
                            } else if let Some(value) = settings.choices.get(index) {
                                settings.editor.manual = false;
                                settings
                                    .editor
                                    .model
                                    .update(cx, |s, cx| s.set_value(value.clone(), w, cx));
                            }
                            settings.problem = None;
                            cx.notify();
                        }
                    })),
            );
        }
        if count == 0 {
            list = list.child(caption("没有匹配的供应商或模型").py_1());
        }
        list
    }

    #[cfg(target_os = "linux")]
    pub(in crate::desk::ui) fn native_details(
        &self,
        name: &'static str,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some(panel) = self.settings.as_ref().and_then(|s| s.connections.as_ref()) else {
            return caption("请重新检测程序。");
        };
        let settings = &panel.forms[panel.selected];
        if settings.provider.name != name {
            return caption("请重新选择程序。");
        }
        let provider = &settings.provider;
        let program = self
            .agents
            .programs
            .iter()
            .find(|p| p.name == name && p.protocol == name);
        let short = height < 660. || width < 390.;
        let inset = agents::program_inset(width);
        let header = pane::header(agent_label(name))
            .when(
                MODEL_EDITORS.contains(&name) && self.shown.can_select_project_agent(),
                |bar| {
                    bar.child(
                        control("program-project")
                            .child(icon(Icon::Folder, colors().muted))
                            .aria_label("本机项目与路径")
                            .when(width > 375., |c| c.child("项目路径"))
                            .tooltip(|w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new("本机项目与路径")
                                    .build(w, cx)
                            })
                            .on_click(cx.listener(move |a, _, w, cx| {
                                a.inspect_project_program(name, w, cx)
                            })),
                    )
                },
            )
            .child(
                control("refresh-connections")
                    .child(icon(Icon::Refresh, colors().muted))
                    .aria_label("重读配置")
                    .when(width > 455., |c| c.child("重读配置"))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("重读此程序的配置和模型")
                            .build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| app.refresh_provider(name, w, cx))),
            );
        let mut content = pane::scroll(format!("models-{name}"))
            .px(px(inset))
            .py(px(if short { 12. } else { 24. }))
            .gap_2();
        if let Some(program) = program {
            let protocol = match name {
                "codex" => "App Server",
                "pi" => "仅文字 · 默认单轮 · 不调用工具",
                "omp" => "原生 RPC · 仅文字 · 默认单轮 · 不调用工具",
                _ => "ACP",
            };
            let path = program.program.display().to_string();
            content = content.child(
                row()
                    .flex_none()
                    .child(icon(Icon::Command, colors().muted))
                    .child(
                        caption(format!("{path}  ·  {protocol}"))
                            .flex_1()
                            .min_w_0()
                            .truncate(),
                    )
                    .children(
                        (self.shown.agent_project().is_none() && self.shown.agent_name() == name)
                            .then(|| caption("会话在用").text_color(rgb(colors().positive))),
                    ),
            );
        }
        if LOCAL_MODEL_EDITORS.contains(&name)
            && self.shown.agent_name() == name
            && provider.program_error.is_none()
            && crate::desk::session::protocol::continuity(&self.shown).is_some()
        {
            content = content.child(
                caption("可在会话的接收方菜单开启「保留本次对话」。程序仅在内存保留普通文字上下文。附工作、技能或资料时独立发送。停止、切换程序、身份或服务变化、空闲 15 分钟后，旧上下文不再复用。")
                    .line_height(px(21.)),
            );
        }
        if let Some(problem) = &provider.program_error {
            content = content
                .child(
                    caption(problem.clone())
                        .text_color(rgb(colors().amber))
                        .line_height(px(21.)),
                )
                .child(caption("安装后请在程序列表点击「重新检测」。").line_height(px(21.)));
            if MODEL_EDITORS.contains(&name) && problem.contains(&format!("/usr/bin/{name}")) {
                let site = if name == "codex" {
                    "https://developers.openai.com/codex/cli/"
                } else {
                    "https://opencode.ai/docs/"
                };
                content = content.child(
                    outline("agent-install")
                        .child(format!("前往 {} 官网", agent_label(name)))
                        .child(icon(Icon::Right, colors().info))
                        .on_click(move |_, _, cx| cx.open_url(site)),
                );
            }
        } else {
            let mut modes = row()
                .flex_none()
                .mt(px(8.))
                .mb(px(8.))
                .gap(px(14.))
                .border_b_1()
                .border_color(rgb(colors().border));
            for (personal, label) in [(true, "已有配置"), (false, "本机服务")] {
                let active = settings.personal == personal;
                let item = control(label)
                    .px_1()
                    .h(px(38.))
                    .rounded_none()
                    .aria_selected(active)
                    .child(label)
                    .when(active, |s| {
                        s.text_color(rgb(colors().text))
                            .font_weight(FontWeight::MEDIUM)
                            .border_b_2()
                            .border_color(rgb(colors().text))
                    });
                modes = modes.child(item.on_click(cx.listener(move |app, _, w, cx| {
                    app.switch_source(personal, w, cx);
                })));
            }
            if MODEL_EDITORS.contains(&name) {
                content = content.child(modes);
            }
            if settings.personal {
                if let Some(label) = provider.stale_default() {
                    content = content.child(
                        row()
                            .flex_none()
                            .child(
                                caption(format!("默认连接已失效 · {}", short_model(label)))
                                    .text_color(rgb(colors().amber))
                                    .flex_1()
                                    .truncate(),
                            )
                            .child(
                                outline("clear-stale-default")
                                    .child("清除失效默认")
                                    .on_click(
                                        cx.listener(|app, _, _, cx| app.clear_stale_default(cx)),
                                    ),
                            ),
                    );
                }
                content = match &provider.account {
                    Existing::Models { choices, .. } => {
                        let query = settings.query(cx);
                        let results = choices
                            .iter()
                            .filter(|id| query.is_empty() || id.to_lowercase().contains(&query))
                            .count();
                        let mut view = content.child(
                            row()
                                .flex_none()
                                .child(section("供应商与模型"))
                                .child(caption(if query.is_empty() {
                                    format!("{results} 项")
                                } else {
                                    format!("{results} / {}", choices.len())
                                }))
                                .child(div().flex_1())
                                .children(
                                    (results > VISIBLE_MODELS).then(|| caption("滚动查看更多")),
                                ),
                        );
                        if choices.len() > VISIBLE_MODELS {
                            view = view.child(
                                Input::new(&settings.search)
                                    .aria_label("筛选供应商或模型")
                                    .w_full()
                                    .h(px(35.))
                                    .bg(rgb(colors().field)),
                            );
                        }
                        view = view.child(self.model_list(
                            choices,
                            settings.choice,
                            true,
                            settings,
                            cx,
                        ));
                        if provider
                            .account
                            .label(settings.choice)
                            .filter(|id| query.is_empty() || id.to_lowercase().contains(&query))
                            .is_some()
                        {
                            let destination = settings
                                .existing_address()
                                .unwrap_or_else(|| "原程序登录服务".into());

                            view = view.child(
                                column().flex_none().gap_1().child(
                                    row()
                                        .child(
                                            column()
                                                .flex_1()
                                                .gap_1()
                                                .child(caption(destination).truncate()),
                                        )
                                        .child(self.test_button(settings, cx)),
                                ),
                            );
                        } else {
                            view = view
                                .child(caption("请选择会话模型。").text_color(rgb(colors().info)));
                        }
                        view
                    }
                    Existing::Unavailable(message) => content
                        .child(
                            caption(message.clone())
                                .line_height(px(21.))
                                .text_color(rgb(colors().amber)),
                        )
                        .child(
                            caption("准备好后点「重读配置」，也可选择「本机服务」。")
                                .line_height(px(21.)),
                        ),
                };
                if !matches!(provider.account, Existing::Unavailable(_)) {
                    content = content.child(
                        caption("使用原程序的配置，发送时可能联网、计费。命令工具已关闭。")
                            .line_height(px(21.)),
                    );
                }
            } else {
                content = content.child(self.local_fields(settings, width, cx));
            }
        }
        let footer = self.connection_footer(settings, short, cx);
        column()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(header)
            .child(content.child(footer.mt(px(if short { 8. } else { 16. }))))
            .child(
                pane::footer()
                    .child(div().flex_1())
                    .child(self.program_toggle(true, cx)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(name: &'static str, account: bool) -> Provider {
        Provider {
            name,
            program_error: None,
            account: if account {
                Existing::discover(Ok("model".into()), vec![])
            } else {
                Existing::Unavailable("missing".into())
            },
            preferred: None,
            local: None,
            services: vec![],
            peers: Default::default(),
        }
    }

    #[test]
    fn the_service_editor_requires_the_exact_local_program() {
        let mut programs = vec![AgentProgram {
            name: "omp".into(),
            protocol: "acp".into(),
            program: "/fake".into(),
        }];
        let mut local = provider("omp", false);
        local.services.push(ModelService {
            id: Id::new_v4(),
            name: "shared".into(),
            endpoint: "http://127.0.0.1:1234/v1".into(),
            model: String::new(),
            default: false,
        });
        assert!(!local.available_locally(&programs));
        local.services[0].model = "independent".into();
        assert!(local.available_locally(&[]));
        assert!(!Provider::installed("omp", &programs));
        programs[0].protocol = "omp".into();
        assert!(Provider::installed("omp", &programs));
        assert!(!Provider::installed("pi", &programs));
        assert_eq!(
            preferred(&[provider("pi", false), provider("omp", false)], "omp"),
            1
        );
    }

    #[test]
    fn reopening_settings_reflects_the_active_selection_or_requires_review() {
        let configured = Existing::discover(Ok("first".into()), vec!["second".into()]);
        assert_eq!(configured.selected(None), Some(0));
        assert_eq!(configured.selected(Some("second")), Some(1));
        assert_eq!(configured.selected(Some("stale")), None);
    }

    #[test]
    fn removed_default_requires_review_even_if_another_choice_is_available() {
        let mut configured = provider("opencode", true);
        configured.preferred = Some("model".into());
        assert_eq!(configured.stale_default(), None);
        configured.preferred = Some("removed".into());
        assert_eq!(configured.stale_default(), Some("removed"));
        assert_eq!(configured.status().0, "默认连接已失效");
    }

    #[test]
    fn missing_default_requires_explicit_selection_even_for_one_model() {
        let label = "demo/small · https://example.test/v1";
        let mut both = [provider("codex", false), provider("opencode", false)];
        both[1].account = Existing::discover(Err("missing".into()), vec![label.to_owned()]);
        assert_eq!(preferred(&both, "local"), 1);
        assert_eq!(both[1].status().0, "请选择模型");
        assert_eq!(both[1].account.label(None), None);
        assert_eq!(both[1].account.label(Some(0)), Some(label));
        assert_eq!(both[1].account.label(Some(1)), None);
    }

    #[test]
    fn discovery_separates_original_default_from_other_models() {
        let configured = Existing::discover(Ok("a".into()), vec!["b".into(), "a".into()]);
        assert_eq!(configured.label(configured.default_index()), Some("a"));
        assert_eq!(configured.label(Some(1)), Some("b"));
        assert_eq!(configured.label(Some(2)), None);
        let unavailable = Existing::discover(Err("missing".into()), vec![]);
        assert!(matches!(unavailable, Existing::Unavailable(message) if message == "missing"));
    }

    #[test]
    fn automatic_selection_prefers_a_configured_client_but_honours_an_explicit_choice() {
        let mut both = [provider("opencode", false), provider("codex", true)];
        assert_eq!(preferred(&both, "local"), 1);
        assert_eq!(preferred(&both, "opencode"), 0);
        both[1].program_error = Some("missing".into());
        assert_eq!(preferred(&both, "local"), 0);
        both[0].local = Some(("endpoint".into(), "model".into()));
        assert_eq!(preferred(&both, "local"), 0);
        assert_eq!(preferred(&both, "codex"), 1);
    }
}
