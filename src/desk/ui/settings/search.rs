//! Search only actions and a snapshot of available model/service names.
//! Never index addresses, credentials or chat history.
use super::chat::composer::{LOCAL_MODEL_EDITORS, MODEL_EDITORS};
use super::*;

pub(super) struct Query {
    input: Entity<InputState>,
    connections: Vec<connections::Target>,
    local_models: Vec<&'static str>,
    #[cfg(target_os = "linux")]
    programs: Vec<mcbtodo_client::desk::AgentProgram>,
    matches: Vec<Hit>,
    selected: usize,
    scroll: UniformListScrollHandle,
}

macro_rules! destinations {
    ($($item:ident),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum Destination { $($item),+, ModelEditor(&'static str) }
        impl Destination {
            const ITEMS: &'static [Self] = &[$(Self::$item),+];
            fn key(self) -> &'static str {
                match self {
                    $(Self::$item => stringify!($item),)+
                    Self::ModelEditor(name) => agent_label(name),
                }
            }
        }
    }
}
destinations! {
    Appearance, Schedule, Send, Tools, Sidebar, Inheritance, Programs, Local,
    Access, Rights, Grants, Recovery, Keys,
}
use Destination::*;

impl Destination {
    fn entry(self) -> (Tab, &'static str, &'static str) {
        match self {
            Appearance => (
                Tab::Appearance,
                "主题、外观与侧边栏",
                "深色 浅色 跟随系统 夜间 亮色 暗色 配色 隐藏 紧凑 展开 theme dark light appearance sidebar",
            ),
            Schedule => (
                Tab::Schedule,
                "偏好排期时段",
                "周历 小时 显示 缩放 并行 重叠 睡眠 休息 时间范围 工作时间 开始时间 结束时间 日历 推荐 空档 schedule calendar hours",
            ),
            Send => (
                Tab::Chat,
                "发送消息与换行",
                "回车 输入 enter ctrl shift send",
            ),
            Tools => (
                Tab::Chat,
                "展开工具调用",
                "自动 显示 折叠 默认 命令 结果 tool calls expand",
            ),
            Sidebar => (
                Tab::Chat,
                "上下文侧栏",
                "侧边栏 右侧 工作 显示 context panel sidebar",
            ),
            Inheritance => (
                Tab::Chat,
                "设置继承与覆盖",
                "设备 用户 工作区 范围 此会话 恢复 默认值 scope vault user device override chat",
            ),
            Programs => (
                Tab::Programs,
                "Agent 程序、连接与模型",
                "受限连接 独立终端 供应商 服务与默认模型 提供商 重新检测 provider model default 添加 agent 程序 路径 path 项目 手选 命令名 二进制 接入 自制 自定义 shell-agents.toml tui cli acp json text",
            ),
            ModelEditor(name) => (
                Tab::Programs,
                agent_label(name),
                match name {
                    "opencode" => "已有配置 接入 登录 open code",
                    "codex" => "已有配置 接入 登录 openai gpt",
                    "omp" => "本机模型 文字对话 rpc oh my pi",
                    _ => "本机模型 文字对话 rpc",
                },
            ),
            Local => (
                Tab::Programs,
                "本机模型服务",
                "本地模型 服务地址 添加服务 删除服务 编辑服务 测试连接 自定义 供应商 默认模型 服务商 共享服务 共用服务 绑定 解除绑定 local url endpoint api",
            ),
            Access => (
                Tab::Privacy,
                "发送与工具权限",
                "主体 能力与权限 工具审批 工具请求 允许工具 外发 发送消息 附件 附上当前工作 共享计划 共享草稿 草拟 起草 建议 草案 数据 隐私 shell 命令 权限管理 安全 permission privacy agent tools",
            ),
            Rights => (
                Tab::Members,
                "查看我的范围权限",
                "当前用户 主体 权限明细 可用 读取 采纳 编辑 工作 计划 查看 已授权 未授权",
            ),
            Grants => (
                Tab::Members,
                "范围授权与来源",
                "管理本范围授权 授权管理 授权来源 查看授权来源 成员 委托 撤权 撤销授权 收回权限 grant revoke",
            ),
            Recovery => (
                Tab::Recovery,
                "数据与恢复",
                "存档 本机 档案 留存 备份 数据与恢复 回执 核对 待确认 断线 重连 个人记录 history receipts recovery",
            ),
            Keys => (
                Tab::Keys,
                "键盘快捷键",
                "热键 键位 按键 快捷方式 shortcut key",
            ),
        }
    }
}
// The workspace picker gets static destinations only. Dynamic connection
// and program names stay in the window-local Ctrl+F query.
pub(in crate::desk::ui) fn setting_targets(
    local_models: &[&'static str],
) -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    Destination::listed(local_models).map(|d| {
        let (_, title, aliases) = d.entry();
        (d.key(), title, aliases)
    })
}

impl Destination {
    fn available(self) -> bool {
        cfg!(target_os = "linux") || !matches!(self, Programs | ModelEditor(_) | Local)
    }

    fn listed(local_models: &[&'static str]) -> impl Iterator<Item = Self> {
        // Never admit an arbitrary profile name to the global index. The
        // service editor registry supplies the public titles and stable keys.
        let models = MODEL_EDITORS.into_iter().chain(
            LOCAL_MODEL_EDITORS
                .into_iter()
                .filter(|name| local_models.contains(name)),
        );
        Self::ITEMS
            .iter()
            .copied()
            .chain(models.map(ModelEditor))
            .filter(|d| d.available())
    }

    fn from_key(key: &str) -> Option<Self> {
        let key = if key == "Models" { "Programs" } else { key };
        Self::listed(&LOCAL_MODEL_EDITORS).find(|d| d.key() == key)
    }
}

fn results(input: &str, local_models: &[&'static str]) -> Vec<Destination> {
    let q = input.trim().to_lowercase().replace('+', " ");
    if q.is_empty() {
        return [Programs, Access, Send, Inheritance, Appearance, Keys]
            .into_iter()
            .filter(|d| d.available())
            .collect();
    }
    let words = q.split_whitespace().collect::<Vec<_>>();
    let mut matches = Vec::new();
    for item in Destination::listed(local_models) {
        let (tab, title, aliases) = item.entry();
        let label = title.to_lowercase();
        let haystack = format!("{} {label} {aliases}", tab.item().0.to_lowercase());
        let keyboard = item == Keys
            && palette::guide_keys().any(|(a, b)| {
                let shortcut = format!("{a} {b}").to_lowercase();
                words.iter().all(|w| shortcut.contains(w))
            });
        if keyboard || words.iter().all(|w| haystack.contains(w)) {
            let rank = if label == q {
                0
            } else if label.starts_with(&q) {
                1
            } else if label.contains(&q) {
                2
            } else if keyboard {
                4
            } else {
                3
            };
            matches.push((rank, item));
        }
    }
    matches.sort_by_key(|m| m.0);
    matches.into_iter().map(|m| m.1).collect()
}

#[derive(Clone, Copy)]
enum Hit {
    Setting(Destination),
    Connection(usize),
    #[cfg(target_os = "linux")]
    Program(usize),
}

impl Query {
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing()
    }
    fn filter(&mut self, text: &str) {
        self.selected = 0;
        self.matches = results(text, &self.local_models)
            .into_iter()
            .map(Hit::Setting)
            .collect();
        let q = text.trim().to_lowercase();
        if !q.is_empty() {
            // A profile lookup opens the inventory for review. It never
            // selects a program or starts an interactive terminal.
            #[cfg(target_os = "linux")]
            for (index, p) in self.programs.iter().enumerate() {
                let label = format!("{} {}", p.name.to_lowercase(), p.protocol);
                if chat::composer::model_program(&p.name, &p.protocol)
                    && (MODEL_EDITORS.contains(&p.name.as_str())
                        || self.local_models.contains(&p.name.as_str()))
                {
                    continue;
                }
                if p.name.eq_ignore_ascii_case(&q) {
                    self.matches.insert(0, Hit::Program(index));
                } else if q.split_whitespace().all(|word| label.contains(word)) {
                    self.matches.push(Hit::Program(index));
                }
            }
            for (index, target) in self.connections.iter().enumerate() {
                let name = format!("{} {}", target.agent, target.title.to_lowercase());
                if q.split_whitespace().all(|word| name.contains(word)) {
                    self.matches.push(Hit::Connection(index));
                }
            }
        }
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
    fn label(&self, hit: Hit) -> (String, String, Icon) {
        match hit {
            Hit::Setting(item) => {
                let (tab, label, _) = item.entry();
                let (category, icon) = tab.item();
                (label.to_owned(), category.to_owned(), icon)
            }
            #[cfg(target_os = "linux")]
            Hit::Program(i) => {
                let p = &self.programs[i];
                (p.name.clone(), p.protocol.clone(), Icon::Command)
            }
            Hit::Connection(i) => {
                let target = &self.connections[i];
                (
                    target.title.clone(),
                    agent_label(target.agent).to_owned(),
                    Icon::Model,
                )
            }
        }
    }
}
impl Workbench {
    pub(in crate::desk::ui) fn searchable_local_models(&self) -> Vec<&'static str> {
        #[cfg(target_os = "linux")]
        {
            LOCAL_MODEL_EDITORS
                .into_iter()
                .filter(|&name| {
                    self.model_editors().any(|editor| editor == name)
                        || self
                            .agents
                            .programs
                            .iter()
                            .any(|p| p.name == name && p.protocol == name)
                })
                .collect()
        }
        #[cfg(not(target_os = "linux"))]
        Vec::new()
    }

    pub(in crate::desk::ui) fn visit_setting(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(destination) = Destination::from_key(key) else {
            return false;
        };
        self.jump_setting(Hit::Setting(destination), w, cx)
    }

    pub(super) fn start_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let local_models = self.searchable_local_models();
        let Some(state) = &mut self.settings else {
            return;
        };
        if self.sending {
            return;
        }
        state.panels.directory = false;
        let query = state.query.get_or_insert_with(|| {
            let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索设置"));
            cx.subscribe_in(&input, w, |app, field, e: &InputEvent, w, cx| {
                let Some(q) = app
                    .settings
                    .as_mut()
                    .and_then(|s| s.query.as_mut())
                    .filter(|q| q.input == *field)
                else {
                    return;
                };
                if field.read(cx).is_composing() {
                    return;
                }
                match e {
                    InputEvent::Change => {
                        q.filter(&field.read(cx).value());
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        if let Some(&item) = q.matches.get(q.selected) {
                            app.jump_setting(item, w, cx);
                        }
                    }
                    _ => {}
                }
            })
            .detach();
            let mut query = Query {
                input,
                connections: connections::targets(&self.shown),
                local_models,
                #[cfg(target_os = "linux")]
                programs: self
                    .agents
                    .programs
                    .iter()
                    .filter(|p| p.protocol != "tui" || self.shown.can_select_project_agent())
                    .cloned()
                    .collect(),
                matches: Vec::new(),
                selected: 0,
                scroll: Default::default(),
            };
            query.filter("");
            query
        });
        query.input.update(cx, |s, cx| {
            s.focus(w, cx);
            s.select_all(w, cx);
        });
        cx.notify();
    }
    pub(super) fn end_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.settings {
            s.query = None;
        }
        w.focus(&self.focus, cx);
        cx.notify()
    }
    fn jump_setting(&mut self, hit: Hit, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let item = match hit {
            Hit::Setting(item) => item,
            #[cfg(target_os = "linux")]
            Hit::Program(i) => {
                let Some(p) = self
                    .settings
                    .as_ref()
                    .and_then(|s| s.query.as_ref())
                    .and_then(|q| q.programs.get(i))
                    .cloned()
                else {
                    return false;
                };
                if !self.select_settings(Tab::Programs, w, cx) {
                    return false;
                }
                self.inspect_installed(p, w, cx);
                return true;
            }
            Hit::Connection(index) => {
                let Some(target) = self
                    .settings
                    .as_ref()
                    .and_then(|s| s.query.as_ref())
                    .and_then(|q| q.connections.get(index))
                    .cloned()
                else {
                    return false;
                };
                self.select_connection(&target, w, cx);
                return true;
            }
        };
        if !self.select_settings(item.entry().0, w, cx) {
            return false;
        }
        if let Some(s) = &mut self.settings {
            s.highlighted_option = [Send, Tools, Sidebar].iter().position(|d| *d == item);
            if let Some(i) = s.highlighted_option {
                s.scroll.scroll_to_top_of_item(4 + i * 2);
            }
            if item == Schedule
                && let Some(fields) = &s.hours
            {
                fields[0].update(cx, |f, cx| f.focus(w, cx));
            }
        }
        match item {
            ModelEditor(name) => {
                if !self.select_model_provider(name) {
                    self.error = Some("程序已变化，请重新检测。".into());
                    cx.notify();
                    return false;
                }
                self.inspect_program(w, cx);
            }
            Local => {
                self.inspect_preferred_model(w, cx);
                self.select_local_services(w, cx)
            }
            Grants | Rights if !self.lost_access() => {
                if item == Grants {
                    self.show_grants(w, cx);
                }
                if let Some(settings) = &mut self.settings {
                    if item == Rights {
                        settings.access.details = true;
                    }
                    let target = usize::from(item == Rights && self.offline.is_none()) + 1;
                    settings.scroll.scroll_to_top_of_item(target);
                }
            }
            _ => {}
        }
        true
    }
    pub(super) fn search_step(&mut self, step: isize, cx: &mut Context<Self>) {
        if let Some(q) = self.settings.as_mut().and_then(|s| s.query.as_mut()) {
            let len = q.matches.len();
            if len > 0 {
                q.selected = q.selected.saturating_add_signed(step).min(len - 1);
                q.scroll.scroll_to_item(q.selected, ScrollStrategy::Nearest);
                cx.notify();
            }
        }
    }
    pub(super) fn settings_search(
        &self,
        settings: &Settings,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let size = px((width - 125.).clamp(116., 294.));
        if let Some(query) = &settings.query {
            row()
                .key_context("SettingsQuery")
                .w(size)
                .gap_1()
                .child(
                    Input::new(&query.input)
                        .aria_label("搜索设置")
                        .flex_1()
                        .h(px(32.))
                        .bg(rgb(colors().field)),
                )
                .child(
                    control("end-search")
                        .px_1()
                        .aria_label("退出搜索")
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| app.end_search(w, cx))),
                )
                .into_any_element()
        } else {
            control("settings-search")
                .aria_label("搜索设置")
                .child(icon(Icon::Find, colors().muted))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("搜索设置    Ctrl F").build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| app.start_search(w, cx)))
                .into_any_element()
        }
    }
    pub(super) fn search_results(&self, q: &Query, cx: &mut Context<Self>) -> Div {
        let text = q.input.read(cx).value();
        let count = q.matches.len();
        let heading = if text.trim().is_empty() {
            "常用设置".to_owned()
        } else {
            format!("搜索结果  ·  {count}")
        };
        let page = column()
            .px_4()
            .flex_1()
            .min_h_0()
            .child(row().h(px(40.)).child(caption(heading)));
        if count == 0 {
            return page.child(caption(
                "没有找到相关设置。试试「模型」「权限」或「换行」。",
            ));
        }
        page.child(
            uniform_list(
                "setting-results",
                count,
                cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                    let Some(q) = app.settings.as_ref().and_then(|s| s.query.as_ref()) else {
                        return vec![];
                    };

                    range
                        .filter_map(|i| {
                            let item = *q.matches.get(i)?;
                            let (label, category, kind) = q.label(item);
                            Some(
                                div().pb_1().child(
                                    control(("setting-result", i))
                                        .w_full()
                                        .h(px(50.))
                                        .px_3()
                                        .gap_3()
                                        .when(q.selected == i, |b| b.bg(rgb(colors().select)))
                                        .child(icon(kind, colors().accent))
                                        .child(
                                            div()
                                                .flex_1()
                                                .truncate()
                                                .text_color(rgb(colors().text))
                                                .child(label),
                                        )
                                        .child(caption(category))
                                        .child(icon(Icon::Right, colors().muted))
                                        .on_click(cx.listener(move |app, _, w, cx| {
                                            app.jump_setting(item, w, cx);
                                        })),
                                ),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&q.scroll)
            .flex_1()
            .min_h_0(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shared_destinations_are_stable_and_have_no_configuration_data() {
        let mut keys = std::collections::HashSet::new();
        for (key, title, aliases) in setting_targets(&LOCAL_MODEL_EDITORS) {
            assert!(keys.insert(key));
            assert_eq!(Destination::from_key(key).unwrap().entry().1, title);
            assert!(!aliases.is_empty());
            assert!(!title.contains("://") && !aliases.contains("://"));
        }
        assert_eq!(Destination::from_key(""), None);
        assert_eq!(Destination::from_key("Schedule"), Some(Schedule));
        assert_eq!(Destination::from_key("agent-address"), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_native_model_name_takes_priority_over_an_alias_like_api() {
        assert!(!setting_targets(&[]).any(|(_, title, _)| matches!(title, "Pi" | "OMP")));
        assert!(!setting_targets(&["personal-alias"]).any(|(key, _, _)| key == "personal-alias"));
        for name in ["pi", "omp", "opencode", "codex"] {
            let q = format!(" {} ", name.to_uppercase());
            let matches = results(&q, &LOCAL_MODEL_EDITORS);
            assert_eq!(
                matches.first().map(|item| item.entry().1),
                Some(agent_label(name))
            );
            assert_eq!(
                setting_targets(&LOCAL_MODEL_EDITORS)
                    .filter(|(_, label, _)| *label == agent_label(name))
                    .count(),
                1
            );
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn search_routes_by_action_category_or_shortcut() {
        assert_eq!(Destination::from_key("Models"), Some(Programs));
        for (q, target) in [
            ("受限连接", Programs),
            ("共享服务", Local),
            (" codEX ", ModelEditor("codex")),
            ("OpenCode", ModelEditor("opencode")),
            ("自制 Agent", Programs),
            ("PATH", Programs),
            ("程序 路径", Programs),
            ("ACP", Programs),
            ("TUI", Programs),
            ("模型 本地", Local),
            ("工具 审批", Access),
            ("草拟", Access),
            ("共享草稿", Access),
            ("撤权", Grants),
            ("查看我的范围权限", Rights),
            ("换行", Send),
            ("vault", Inheritance),
            ("ctrl shift m", Keys),
            ("当日并行", Keys),
            ("侧栏", Sidebar),
            ("深色", Appearance),
            ("数据与恢复", Recovery),
            ("回执", Recovery),
            ("偏好排期时段", Schedule),
            ("并行 空档", Schedule),
        ] {
            assert_eq!(results(q, &[]).first(), Some(&target), "{q}");
        }
        assert!(results("nothing-here", &[]).is_empty());
        assert!(!results("  ", &[]).is_empty());
    }
}
