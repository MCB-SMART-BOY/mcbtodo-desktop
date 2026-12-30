//! Append a reviewed profile. Never run the program or read a key while editing.
use super::*;
use anyhow::{Context as _, ensure};
use mcbtodo_client::model::WorkspacePaths;
use serde::{Deserialize, Serialize};

#[derive(Default, Serialize, Deserialize)]
struct Profile {
    program: String,
    protocol: String,
    #[serde(default)]
    tools: bool,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    env: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    model: Option<String>,
}

impl Profile {
    fn template(paths: &WorkspacePaths, name: &str) -> anyhow::Result<Self> {
        #[derive(Deserialize)]
        struct Template {
            agents: BTreeMap<String, Profile>,
        }
        let text = AgentProgram::template(paths, name)?;
        toml::from_str::<Template>(&text)?
            .agents
            .remove(name)
            .context("模板不可用")
    }

    fn append(&self, paths: &WorkspacePaths, name: &str) -> anyhow::Result<AgentProgram> {
        ensure!(
            (1..=32).contains(&name.len())
                && name
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_'))
                && name != "local"
                && !chat::composer::model_program(name, name),
            "请用 1–32 个英文字母、数字、短横线或下划线，避开保留名称"
        );
        ensure!(
            std::path::Path::new(&self.program).is_absolute(),
            "请填写程序的绝对路径"
        );
        ensure!(
            !AgentProgram::installed(paths)?
                .iter()
                .any(|p| p.name == name),
            "此名称已在使用"
        );
        let expected = AgentProgram {
            name: name.into(),
            program: self.program.clone().into(),
            protocol: self.protocol.clone(),
        };
        let path = paths.config_path().with_file_name("shell-agents.toml");
        let snapshot = paths.read_config_snapshot(path, |s, _| Ok(s.to_owned()))?;
        let original = snapshot
            .value()
            .map_err(|_| anyhow::anyhow!("请先核对原有配置"))?;
        let next = format!("{original}\n[agents.{name}]\n{}", toml::to_string(self)?);
        // Validate the whole prospective file with the same loader as dispatch.
        let scratch = tempfile::tempdir()?;
        let test = WorkspacePaths::from_home(scratch.path().to_owned());
        let preview = test.config_path().with_file_name("shell-agents.toml");
        test.read_config_snapshot(preview, |s, _| Ok(s.to_owned()))?
            .save(&test, &next, |s| Ok(s.clone()))?;
        ensure!(
            AgentProgram::installed(&test)?.contains(&expected),
            "未找到安全的可执行程序，请检查路径、权限和接入方式"
        );
        snapshot.save(paths, &next, |s| Ok(s.clone()))?;
        Ok(expected)
    }
}

const MODES: [(&str, &str); 5] = [
    ("text", "文字"),
    ("cli", "CLI"),
    ("acp", "ACP"),
    ("json", "JSON"),
    ("tui", "独立终端"),
];

pub(super) struct Addition {
    fields: [Entity<InputState>; 5],
    mode: String,
    tools: bool,
}
impl Addition {
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.fields.iter().any(|f| f.read(cx).is_composing())
    }
    pub(super) fn dirty(&self, cx: &App) -> bool {
        self.mode != "text" || self.fields.iter().any(|f| !f.read(cx).value().is_empty())
    }
    fn new(name: &str, profile: Profile, w: &mut Window, cx: &mut Context<Workbench>) -> Self {
        let args = if profile.args.is_empty() {
            String::new()
        } else {
            serde_json::to_string(&profile.args).unwrap_or_default()
        };
        let fields = [
            (name.into(), "例如 my-agent"),
            (profile.program, "程序的完整路径"),
            (args, "[]"),
            (profile.env.join(" "), "例如 GEMINI_API_KEY"),
            (profile.model.unwrap_or_default(), "由程序决定"),
        ]
        .map(|(value, placeholder)| {
            let field = cx.new(|cx| InputState::new(w, cx).placeholder(placeholder));
            field.update(cx, |s, cx| s.set_value(value, w, cx));
            field
        });
        Self {
            fields,
            mode: profile.protocol,
            tools: false,
        }
    }
    fn save(&self, cx: &App) -> anyhow::Result<AgentProgram> {
        let [name, program, args, env, model] = self
            .fields
            .each_ref()
            .map(|f| f.read(cx).value().trim().to_owned());
        let env = if matches!(self.mode.as_str(), "acp" | "cli") {
            env.split_whitespace().map(String::from).collect()
        } else {
            vec![]
        };
        let model = (self.mode == "acp" && !model.is_empty()).then_some(model);
        let args = if args.is_empty() {
            vec![]
        } else {
            serde_json::from_str(&args)
                .map_err(|_| anyhow::anyhow!("固定参数请用 JSON 字符串数组，留空表示无参数"))?
        };
        Profile {
            program,
            protocol: self.mode.clone(),
            args,
            env,
            model,
            tools: self.mode == "acp" && self.tools,
        }
        .append(&WorkspacePaths::discover()?, &name)
    }
}

impl Workbench {
    fn begin_addition(&mut self, name: &'static str, w: &mut Window, cx: &mut Context<Self>) {
        if self.project_owner().is_none() {
            return;
        }
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        let profile = if name.is_empty() {
            Ok(Profile {
                protocol: "text".into(),
                ..Default::default()
            })
        } else {
            WorkspacePaths::discover().and_then(|p| Profile::template(&p, name))
        };
        self.agents.program_status = None;
        match profile {
            Ok(profile) => {
                let addition = Addition::new(name, profile, w, cx);
                addition.fields[0].update(cx, |s, cx| s.focus(w, cx));
                s.programs.addition = Some(addition);
            }
            Err(_) => self.agents.program_status = Some(Err("无法读取模板，请重新检测。".into())),
        }
        cx.notify();
    }
    fn add_profile(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.project_owner().is_none() || self.settings_blocked(cx) {
            return;
        }
        let Some(s) = self.settings.as_mut() else {
            return;
        };
        if s.programs.selected != Some(Selected::Add) {
            return;
        }
        let Some(a) = s.programs.addition.as_ref() else {
            return;
        };
        match a.save(cx) {
            Ok(program) => {
                s.programs.addition = None;
                s.programs.selected = Some(Selected::Installed(program));
                self.refresh_program_catalog(w, cx);
                self.agents.program_status = Some(Ok("已添加，程序未启动。".into()));
            }
            Err(e) => self.agents.program_status = Some(Err(e.to_string())),
        }
        cx.notify();
    }

    pub(super) fn add_program_inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let inset = program_inset(width);
        let mut body = pane::scroll("new-program")
            .px(px(inset))
            .py(px(22.))
            .gap_2();
        let mut actions = None;
        if let Some(a) = self
            .settings
            .as_ref()
            .and_then(|s| s.programs.addition.as_ref())
        {
            let field = |i: usize, label: &'static str| {
                column()
                    .flex_none()
                    .gap_1()
                    .mb_1()
                    .child(chat::section(label).mb(px(2.)))
                    .child(
                        Input::new(&a.fields[i])
                            .aria_label(label)
                            .tab_index(i as isize)
                            .w_full()
                            .h(px(36.))
                            .bg(rgb(colors().field)),
                    )
            };
            let mut modes = row().flex_none().flex_wrap().gap_1();
            for (mode, label) in MODES {
                modes = modes.child(
                    control(mode)
                        .child(label)
                        .aria_selected(mode == a.mode)
                        .when(mode == a.mode, |c| {
                            c.bg(rgb(colors().hover))
                                .text_color(rgb(colors().text))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(a) = app
                                .settings
                                .as_mut()
                                .and_then(|s| s.programs.addition.as_mut())
                            {
                                a.mode = mode.into();
                                app.agents.program_status = None;
                                cx.notify();
                            }
                        })),
                );
            }
            body = body
                .child(field(0, "程序名称"))
                .child(field(1, "可执行文件绝对路径"))
                .child(chat::section("接入方式"))
                .child(modes)
                .child(note(match a.mode.as_str() {
                    "tui" => "在独立终端使用个人登录与文件权限，不接收会话内容。",
                    "json" => "按本机用户权限运行，读取 JSON 并返回文字与草稿。只添加可信程序。",
                    "acp" => "使用程序自己的服务。可选指定模型，权限请求需逐次确认。",
                    "cli" => "每轮从标准输入读取请求，输出文字或计划草稿。",
                    _ => "向标准输入写入问题，直接读取文字答复。每次启动新进程。",
                }))
                .child(field(2, "固定参数（可留空）"))
                .child(note(r#"例如 ["--stdio"]，不要填写密钥。"#));
            if matches!(a.mode.as_str(), "acp" | "cli") {
                body = body
                    .child(field(3, "转交的密钥环境变量名（可留空）"))
                    .child(note("仅填变量名，如 GEMINI_API_KEY。程序可能联网计费。"));
            }
            if a.mode == "acp" {
                body = body.child(field(4, "模型 ID（可留空）")).child(
                    control("agent-tools")
                        .child(if a.tools {
                            "已启用工具审批"
                        } else {
                            "启用工具审批"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(a) = app
                                .settings
                                .as_mut()
                                .and_then(|s| s.programs.addition.as_mut())
                            {
                                a.tools = !a.tools;
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(note(
                "仅追加到本机 shell-agents.toml。不会修改程序原有配置。",
            ));
            actions = Some(
                row()
                    .flex_none()
                    .mt_3()
                    .justify_end()
                    .child(
                        control("reset-agent")
                            .child("放弃填写")
                            .on_click(cx.listener(|app, _, _, cx| {
                                if let Some(s) = &mut app.settings {
                                    s.programs.addition = None;
                                    app.agents.program_status = None;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(
                        primary_button("save-agent", "保存到本机")
                            .on_click(cx.listener(|app, _, w, cx| app.add_profile(w, cx))),
                    ),
            );
        } else {
            body = body
                .child(
                    control("custom-agent")
                        .h(px(42.))
                        .justify_start()
                        .text_color(rgb(colors().text))
                        .child(icon(Icon::Plus, colors().muted))
                        .child("手动添加本机程序")
                        .child(div().flex_1())
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| app.begin_addition("", w, cx))),
                )
                .child(pane::rule())
                .child(title("从模板开始").text_size(px(16.)).px_2())
                .child(
                    note("模板仅预填参数，请先安装程序并核对路径。")
                        .px_2()
                        .mb_2(),
                );
            for name in AgentProgram::templates() {
                body = body.child(
                    control(name)
                        .justify_start()
                        .h(px(32.))
                        .text_color(rgb(colors().subtle))
                        .child(program_name(name).to_string())
                        .child(div().flex_1())
                        .aria_label(format!("{} 模板 ({name})", program_name(name)))
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.begin_addition(name, w, cx)),
                        ),
                );
            }
        }
        pane::frame(Role::Inspect, width)
            .child(pane::header("添加程序"))
            .child(body.children(self.program_status()).children(actions))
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
    #[test]
    fn validates_without_launch_and_preserves_other_settings() -> anyhow::Result<()> {
        let tmp = tempfile::tempdir()?;
        let paths = WorkspacePaths::from_home(tmp.path().to_owned());
        for name in AgentProgram::templates() {
            Profile::template(&paths, name)?;
        }
        let path = paths.config_path().with_file_name("shell-agents.toml");
        let mut profile = Profile {
            program: "/usr/bin/cat".into(),
            protocol: "text".into(),
            ..Default::default()
        };
        assert!(profile.append(&paths, "bad.name").is_err());
        assert!(!path.exists());
        let local = profile.append(&paths, "my-agent")?;
        let before = std::fs::read_to_string(&path)?;
        assert!(profile.append(&paths, "my-agent").is_err());
        profile.program = "/missing/agent".into();
        assert!(profile.append(&paths, "bad-path").is_err());
        assert_eq!(std::fs::read_to_string(&path)?, before);
        assert!(AgentProgram::installed(&paths)?.contains(&local));
        Ok(())
    }
}
