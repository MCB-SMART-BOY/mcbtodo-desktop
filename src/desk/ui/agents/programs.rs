//! One device inventory for the conversation, assignment and settings views.
//! The SDK decides which programs can run. An interactive terminal is never
//! a recipient of questions, skills or background work.
use super::*;

fn receives(protocol: &str) -> bool {
    matches!(
        protocol,
        "codex" | "opencode" | "acp" | "cli" | "pi" | "text" | "json"
    )
}

pub(super) fn protocol_label(protocol: &str) -> &'static str {
    match protocol {
        "codex" => "App Server · 可选模型",
        "opencode" => "ACP · 可选模型",
        "acp" => "ACP · 流式回复 · 可配置工具审批",
        "cli" => "命令行 · 单轮回复与草稿",
        "pi" => "Pi · 本机模型 · 仅文字",
        "text" => "标准输入与输出 · 仅文字",
        "json" => "JSON · 自定义适配器",
        "tui" => "交互式终端",
        _ => "未支持的协议",
    }
}

impl AgentKit {
    pub(in crate::desk::ui) fn recipients(&self) -> impl Iterator<Item = &AgentProgram> {
        self.programs
            .iter()
            .filter(|p| receives(&p.protocol) && p.name != "local")
    }
    pub(in crate::desk::ui) fn protocol(&self, name: &str) -> Option<&str> {
        self.recipients()
            .find(|p| p.name == name)
            .map(|p| p.protocol.as_str())
    }
}

fn open_terminal(desk: &mut Desk, selected: &AgentProgram) -> anyhow::Result<()> {
    anyhow::ensure!(
        selected.protocol == "tui" && desk.agent_programs()?.contains(selected),
        "终端程序已变化，请重新检测后再核对。"
    );
    desk.send_ephemeral(&format!("/agent-tui {}", selected.name))
}

impl Workbench {
    pub(in crate::desk) fn load_programs(&mut self, cx: &mut Context<Self>) {
        let token = Id::new_v4();
        self.agents.loading = Some(token);
        self.agents.program_status = None;
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let data = cx
                .background_spawn(async move { desk.agent_programs() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.agents.loading != Some(token) {
                    return;
                }
                app.agents.loading = None;
                match data {
                    Ok(programs) => {
                        app.agents.programs = programs;
                        app.agents.error = None;
                    }
                    Err(e) => {
                        app.agents.programs.clear();
                        app.agents.error = Some(e.to_string());
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }

    pub(in crate::desk::ui) fn open_programs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.page != Page::Chat {
            return;
        }
        self.close_chat_popovers(w);
        self.agents.panel = Some(PanelState::Programs);
        self.load_programs(cx);
        w.focus(&self.focus, cx);
        cx.notify();
    }

    // No composer submission. Keep the active identity, recipient, history,
    // draft, skills and any pending approval untouched.
    fn launch_terminal(&mut self, selected: AgentProgram, cx: &mut Context<Self>) {
        if self.sending || self.agents.loading.is_some() || self.agents.launching.is_some() {
            return;
        }
        let token = Id::new_v4();
        self.agents.launching = Some(token);
        self.agents.program_status = None;
        let mut desk = self.shown.clone();
        let name = selected.name.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { open_terminal(Arc::make_mut(&mut desk), &selected) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.agents.launching == Some(token) {
                    app.agents.launching = None;
                    app.agents.program_status = Some(
                        result
                            .map(|_| format!("已请求在新终端打开 {name}，请在终端中继续。"))
                            .map_err(|e| format!("{name} · {e:#}")),
                    );
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn program_action(&self, p: &AgentProgram, cx: &mut Context<Self>) -> Stateful<Div> {
        let name = p.name.clone();
        let terminal = p.protocol == "tui";
        let chosen = !terminal
            && self.shown.agent_name() == name
            && (self.shown.agent_project().is_none() || self.settings.is_none());
        let action = if terminal {
            "打开终端"
        } else if chosen {
            "本会话在用"
        } else if self.settings.is_some() && chat::composer::MODEL_EDITORS.contains(&name.as_str())
        {
            "配置模型"
        } else {
            "选择"
        };
        let selected = p.clone();
        control(format!("use-agent-{name}"))
            .aria_label(format!("{action} · {name}"))
            .flex_none()
            .child(action)
            .text_color(rgb(if chosen {
                colors().muted
            } else {
                colors().accent
            }))
            .on_click(cx.listener(move |app, _, w, cx| {
                if chosen
                    || app.read_denied
                    || app.sending
                    || app.offline.is_some()
                    || app.agents.loading.is_some()
                    || !app.agents.programs.contains(&selected)
                {
                    return;
                }
                if terminal {
                    app.launch_terminal(selected.clone(), cx);
                    return;
                }
                app.agents.panel = None;
                if app.settings.is_some() {
                    if let Some(&editor) =
                        chat::composer::MODEL_EDITORS.iter().find(|n| **n == name)
                    {
                        app.configure_model(editor, w, cx);
                    } else {
                        app.submit(
                            Source::Button(DeskAction::Agent(AgentSelection::Select(name.clone()))),
                            w,
                            cx,
                        );
                    }
                } else {
                    app.choose_recipient(&name, w, cx);
                }
            }))
    }

    pub(super) fn terminal_notice(&self) -> Option<Div> {
        self.agents.programs.iter().any(|p| p.protocol == "tui").then(|| {
            caption("终端以本人权限在独立目录运行，可用个人登录，可能联网计费。工作台不传问题或附件，不接收结果。")
                .line_height(px(19.)).flex_none().text_color(rgb(colors().amber))
        })
    }

    pub(super) fn program_status(&self) -> Option<Div> {
        if self.agents.launching.is_some() {
            return Some(caption("正在打开终端…"));
        }
        self.agents
            .program_status
            .as_ref()
            .map(|status| match status {
                Ok(text) => caption(text).text_color(rgb(colors().positive)),
                Err(error) => caption(error).text_color(rgb(colors().red)),
            })
    }

    pub(super) fn programs_panel(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        dialog(width)
            .p_5()
            .gap_3()
            .max_h(px((height - 24.).max(170.)))
            .child(
                row()
                    .justify_between()
                    .child(title("选择 Agent"))
                    .child(self.close_kit(cx)),
            )
            .children(self.terminal_notice())
            .child(
                self.installed_programs(
                    column()
                        .id("installed-programs")
                        .min_h_0()
                        .overflow_y_scroll(),
                    cx,
                )
                .max_h(px((height - 228.).max(88.))),
            )
            .children(self.program_status())
            .child(
                row()
                    .justify_between()
                    .child(button("reload-drivers", "重新检测").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.load_programs(cx);
                            cx.notify();
                        },
                    )))
                    .child(button("more-drivers", "连接设置…").on_click(cx.listener(
                        |app, _, w, cx| {
                            app.agents.panel = None;
                            app.open_agent_settings(w, cx);
                        },
                    ))),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_and_unknown_protocols_never_receive_questions_or_jobs() {
        let mut kit = AgentKit::default();
        for protocol in [
            "codex", "opencode", "json", "text", "pi", "acp", "cli", "tui", "other",
        ] {
            kit.programs.push(AgentProgram {
                name: format!("local-{protocol}"),
                protocol: protocol.into(),
                program: "/usr/bin/test".into(),
            });
        }
        assert_eq!(kit.recipients().count(), 7);
        assert_eq!(kit.protocol("local-acp"), Some("acp"));
        assert_eq!(kit.protocol("local-cli"), Some("cli"));
        assert_eq!(kit.protocol("local-tui"), None);
        assert_eq!(kit.protocol("local-other"), None);
        assert_eq!(kit.protocol("codex"), None);
    }
}
