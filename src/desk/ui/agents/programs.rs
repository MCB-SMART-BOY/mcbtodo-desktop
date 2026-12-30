//! One device inventory for the conversation, assignment and settings views.
//! The SDK decides which programs can run. An interactive terminal is never
//! a recipient of questions, skills or background work.
use super::*;
use chat::composer::{LOCAL_MODEL_EDITORS, model_program};

fn receives(protocol: &str) -> bool {
    LOCAL_MODEL_EDITORS.contains(&protocol)
        || matches!(
            protocol,
            "codex" | "opencode" | "acp" | "cli" | "text" | "json"
        )
}

pub(super) fn protocol_label(protocol: &str) -> &'static str {
    match protocol {
        "codex" => "App Server · 可选模型",
        "opencode" => "ACP · 可选模型",
        "acp" => "ACP · 流式回复 · 可配置工具审批",
        "cli" => "命令行 · 单轮回复与草稿",
        "pi" => "Pi · 本机模型 · 仅文字",
        "omp" => "OMP 原生 RPC · 本机模型 · 仅文字",
        "text" => "标准输入与输出 · 仅文字",
        "json" => "JSON · 自定义适配器",
        "tui" => "交互式终端",
        _ => "未支持的协议",
    }
}

impl AgentKit {
    pub(in crate::desk) fn supports_service(p: &AgentProgram) -> bool {
        model_program(&p.name, &p.protocol)
    }

    pub(in crate::desk::ui) fn recipients(&self) -> impl Iterator<Item = &AgentProgram> {
        self.programs.iter().filter(|p| {
            receives(&p.protocol)
                && p.name != "local"
                && (!LOCAL_MODEL_EDITORS.contains(&p.name.as_str()) || Self::supports_service(p))
        })
    }
    pub(in crate::desk::ui) fn protocol(&self, name: &str) -> Option<&str> {
        self.recipients()
            .find(|p| p.name == name)
            .map(|p| p.protocol.as_str())
    }
}

fn open_terminal(desk: &mut Desk, selected: &AgentProgram) -> anyhow::Result<()> {
    anyhow::ensure!(
        desk.can_select_project_agent(),
        "只有本机库主可打开个人终端。"
    );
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
        let chosen =
            !terminal && self.shown.agent_name() == name && self.shown.agent_project().is_none();
        let action = if terminal {
            "打开终端"
        } else if chosen {
            "本会话在用"
        } else if AgentKit::supports_service(p) {
            "配置模型"
        } else {
            "用于会话"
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
                if !app
                    .shown
                    .agent_programs()
                    .is_ok_and(|p| p.contains(&selected))
                {
                    app.agents.program_status = Some(Err("程序已变化，请重新检测。".into()));
                    cx.notify();
                    return;
                }
                if terminal {
                    app.launch_terminal(selected.clone(), cx);
                    return;
                }
                if AgentKit::supports_service(&selected) {
                    app.configure_model(&name, w, cx);
                } else {
                    app.submit(
                        Source::Button(DeskAction::Agent(AgentSelection::Select(name.clone()))),
                        w,
                        cx,
                    );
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
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_clients_require_a_discovered_matching_protocol_for_service_controls() {
        let mut kit = AgentKit::default();
        for name in LOCAL_MODEL_EDITORS {
            assert_eq!(kit.protocol(name), None);
            for protocol in ["acp", "cli", "opencode", "text"] {
                kit.programs.push(AgentProgram {
                    name: name.into(),
                    protocol: protocol.into(),
                    program: "/fake".into(),
                });
                assert_eq!(kit.protocol(name), None);
            }
            kit.programs.push(AgentProgram {
                name: name.into(),
                protocol: name.into(),
                program: "/fake".into(),
            });
            assert_eq!(kit.protocol(name), Some(name));
            assert!(!chat::composer::MODEL_EDITORS.contains(&name));
        }
        assert_eq!(kit.recipients().count(), 2);
        assert!(kit.recipients().all(AgentKit::supports_service));
        assert_eq!(chat::agent_label("omp"), "OMP");
        assert!(protocol_label("omp").contains("RPC"));
        assert!(!model_program("writer", "omp"));
    }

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
