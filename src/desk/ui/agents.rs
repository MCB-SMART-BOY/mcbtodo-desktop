//! Device programs and explicit, one-turn Vault attachments.
use super::*;
use mcbtodo_client::desk::{AgentProgram, VaultSkill};

#[derive(Default)]
pub(in crate::desk) struct AgentKit {
    pub(in crate::desk) programs: Vec<AgentProgram>,
    pub(in crate::desk) chat: Vec<VaultSkill>,
    pub(super) jobs: Vec<VaultSkill>,
    loading: Option<Id>,
    error: Option<String>,
    panel: Option<PanelState>,
}
enum PanelState {
    Programs,
    Skills(Box<Selection>),
}
struct Selection {
    token: Id,
    jobs: bool,
    skills: Vec<VaultSkill>,
    selected: Vec<VaultSkill>,
    preview: usize,
    loading: bool,
    error: Option<String>,
}
impl AgentKit {
    pub(super) fn showing(&self) -> bool {
        self.panel.is_some()
    }
    pub(in crate::desk) fn reset_selection(&mut self) {
        self.panel = None;
        self.chat.clear();
        self.jobs.clear();
    }
    fn attachments(&mut self, jobs: bool) -> &mut Vec<VaultSkill> {
        if jobs { &mut self.jobs } else { &mut self.chat }
    }
    fn selection(&mut self) -> Option<&mut Selection> {
        match &mut self.panel {
            Some(PanelState::Skills(s)) => Some(s),
            _ => None,
        }
    }
}

fn skill_name(name: &str) -> &str {
    match name {
        "mcbtodo-daily-review" => "每日复盘",
        "mcbtodo-replan" => "智能排期",
        "mcbtodo-weekly-plan" => "周计划",
        "mcbtodo-dependencies" => "依赖分析",
        "mcbtodo-inbox" => "收件箱整理",
        other => other,
    }
}
fn protocol_label(protocol: &str) -> &'static str {
    match protocol {
        "codex" => "App Server · 流式回复与工具审批",
        "opencode" => "ACP · 流式回复与工具审批",
        "pi" => "Pi · 本地模型 · 仅文字",
        "json" => "JSON · 自定义适配器",
        _ => "标准输入与输出 · 仅文字",
    }
}
impl Workbench {
    pub(in crate::desk) fn load_programs(&mut self, cx: &mut Context<Self>) {
        let token = Id::new_v4();
        self.agents.loading = Some(token);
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
    pub(super) fn open_programs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.page != Page::Chat {
            return;
        }
        self.close_chat_popovers(w);
        self.agents.panel = Some(PanelState::Programs);
        self.load_programs(cx);
        w.focus(&self.focus, cx);
        cx.notify();
    }
    fn open_skills(&mut self, jobs: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        let token = Id::new_v4();
        let selected = self.agents.attachments(jobs).clone();
        self.agents.panel = Some(PanelState::Skills(Box::new(Selection {
            token,
            jobs,
            skills: vec![],
            selected,
            preview: 0,
            loading: true,
            error: None,
        })));
        w.focus(&self.focus, cx);
        cx.notify();
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { desk.vault_skills() })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(s) = app.agents.selection().filter(|s| s.token == token) else {
                    return;
                };
                s.loading = false;
                match result {
                    Ok(skills) => {
                        s.selected.retain(|v| skills.contains(v));
                        s.preview = skills
                            .iter()
                            .position(|v| s.selected.contains(v))
                            .unwrap_or(0);
                        s.skills = skills;
                    }
                    Err(e) => s.error = Some(format!("{e:#}")),
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn skill_button(&self, jobs: bool, cx: &mut Context<Self>) -> Div {
        let selected = if jobs {
            &self.agents.jobs
        } else {
            &self.agents.chat
        };
        let names = selected
            .iter()
            .map(|s| skill_name(&s.name))
            .collect::<Vec<_>>()
            .join("、");
        let mut strip = row().flex_1().min_w_0().gap_1().child(
            control("add-skills")
                .child(icon(Icon::Plus, colors().accent))
                .child("技能")
                .on_click(cx.listener(move |app, _, w, cx| app.open_skills(jobs, w, cx))),
        );
        if !selected.is_empty() {
            strip = strip
                .child(
                    caption(format!("本次附上 {} 项 · {names}", selected.len()))
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(colors().accent)),
                )
                .child(control("clear-skills").child("移除").on_click(cx.listener(
                    move |app, _, _, cx| {
                        app.agents.attachments(jobs).clear();
                        cx.notify();
                    },
                )));
        }
        strip
    }
    fn programs_panel(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let mut list = column()
            .id("installed-programs")
            .overflow_y_scroll()
            .gap_2()
            .max_h(px((height - 265.).max(100.)));
        for p in &self.agents.programs {
            let name = p.name.clone();
            let chosen = self.shown.agent_name() == name;
            let mut detail = p.program.display().to_string();
            if chosen && let Some((model, _)) = self.shown.active_model() {
                detail = format!("{model}   ·   {detail}");
            }
            let card = row()
                .id(format!("use-agent-{name}"))
                .gap_3()
                .flex_none()
                .rounded_md()
                .px_3()
                .py_2()
                .cursor_pointer()
                .bg(rgb(if chosen {
                    colors().selected_tint
                } else {
                    colors().panel
                }))
                .hover(move |s| {
                    s.bg(rgb(if chosen {
                        colors().select
                    } else {
                        colors().hover
                    }))
                })
                .child(
                    div()
                        .w(px(116.))
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(chat::agent_label(&name).to_owned()),
                )
                .child(
                    column()
                        .min_w_0()
                        .flex_1()
                        .gap_1()
                        .child(div().child(protocol_label(&p.protocol)))
                        .child(caption(detail).truncate()),
                )
                .child(
                    caption(if chosen { "本会话在用" } else { "选择" }).text_color(rgb(
                        if chosen {
                            colors().accent
                        } else {
                            colors().muted
                        },
                    )),
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.agents.panel = None;
                    match name.as_str() {
                        "codex" => app.choose_recipient("codex", w, cx),
                        "opencode" => app.choose_recipient("opencode", w, cx),
                        _ => app.pick_recipient(&name, w, cx),
                    }
                }));
            list = list.child(card);
        }
        if self.agents.loading.is_some() {
            list = list.child(caption("正在查找本机程序…"));
        } else if let Some(error) = &self.agents.error {
            list = list.child(caption(error.clone()).text_color(rgb(colors().red)));
        } else if self.agents.programs.is_empty() {
            list = list.child(caption("尚未找到可用程序。请先打开连接设置。"));
        }
        dialog(width).p_5().gap_3().max_h(px((height - 24.).max(170.)))
          .child(row().justify_between().child(title("选择 Agent")).child(self.close_kit(cx)))
          .child(caption("本机可用 · 选择接收方后，可在输入区预览并附上技能。"))
          .child(list)
          .child(caption("其他命令行程序可在本机 shell-agents.toml 配置。选择可信程序，核对它使用的服务和权限。"))
          .child(row().justify_between()
          .child(button("reload-drivers","重新检测").on_click(cx.listener(|app,_,_,cx|{app.load_programs(cx);cx.notify();})))
          .child(button("more-drivers","连接设置…").on_click(cx.listener(|app,_,w,cx|{
            app.agents.panel=None;
            app.open_agent_settings(w,cx);
          }))))
    }
    fn close_kit(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("cancel-kit")
            .child("关闭")
            .on_click(cx.listener(|app, _, w, cx| app.dismiss_kit(w, cx)))
    }
    fn dismiss_kit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.agents.panel = None;
        if !self.background.reviewing() {
            self.input.update(cx, |s, cx| s.focus(w, cx));
        }
        cx.notify();
    }
    fn skills_panel(&self, s: &Selection, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let target = if s.jobs {
            "本批次每项工作".to_owned()
        } else {
            chat::agent_label(self.shown.agent_name()).to_owned()
        };
        let mut panel = dialog(width)
            .w(px((width - 24.).min(825.)))
            .max_h(px((height - 24.).max(170.)))
            .p_5()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(title("Vault 技能"))
                    .child(self.close_kit(cx)),
            )
            .child(caption(format!(
                "本次接收方 · {target}　发送所选文件全文，不会额外开放文件或工具权限。"
            )));
        if s.loading {
            return panel.child(caption("正在读取技能…"));
        }
        if let Some(error) = &s.error {
            return panel.child(caption(error).text_color(rgb(colors().amber)));
        }
        let Some(skill) = s.skills.get(s.preview) else {
            return panel.child(caption(
                "在 Vault 的 .agents/skills/技能名/SKILL.md 中添加技能。",
            ));
        };
        let mut rail = column()
            .id("skill-list")
            .w(px((width * 0.29).min(178.)))
            .overflow_y_scroll()
            .gap_1();
        for (idx, v) in s.skills.iter().enumerate() {
            let selected = s.selected.contains(v);
            let mut item = row()
                .id(("skill", idx))
                .flex_none()
                .gap_1()
                .rounded_lg()
                .cursor_pointer()
                .py_2()
                .px_2()
                .hover(|el| el.bg(rgb(colors().hover)))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(skill_name(&v.name).to_owned()),
                );
            if selected {
                item = item.child(icon(Icon::Check, colors().positive));
            }
            if idx == s.preview {
                item = item
                    .bg(rgb(colors().selected_tint))
                    .text_color(rgb(colors().accent));
            }
            rail = rail.child(item.on_click(cx.listener(move |app, _, _, cx| {
                if let Some(selection) = app.agents.selection() {
                    selection.preview = idx;
                }
                cx.notify();
            })));
        }
        let checked = s.selected.contains(skill);
        let text = column()
            .min_w_0()
            .flex_1()
            .gap_2()
            .h_full()
            .child(
                row()
                    .justify_between()
                    .child(caption(skill.name.clone()).min_w_0().truncate())
                    .child(
                        button(
                            "toggle-skill",
                            if checked {
                                "移除这项"
                            } else {
                                "选用这项"
                            },
                        )
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(s) = app.agents.selection()
                                && let Some(skill) = s.skills.get(s.preview)
                            {
                                if s.selected.contains(skill) {
                                    s.selected.retain(|v| v != skill);
                                } else if s.selected.len() < 32 {
                                    s.selected.push(skill.clone());
                                }
                            }
                            cx.notify();
                        })),
                    ),
            )
            .child(
                column()
                    .id(("preview", s.preview))
                    .min_h_0()
                    .flex_1()
                    .overflow_y_scroll()
                    .bg(rgb(colors().bg))
                    .rounded_lg()
                    .p_3()
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(14.))
                            .line_height(px(22.))
                            .child(skill.content.clone()),
                    ),
            );
        panel = panel.child(
            div()
                .flex()
                .h(px((height - 240.).clamp(120., 460.)))
                .gap_3()
                .child(rail)
                .child(text),
        );
        let count = s.selected.len();
        let bytes = s.selected.iter().map(|v| v.content.len()).sum::<usize>();
        panel.child(
            row()
                .justify_between()
                .child(caption(format!("已选 {count} 项 · {bytes} 字节")))
                .child(
                    primary_button(
                        "attach-skills",
                        if count == 0 {
                            "不附技能"
                        } else {
                            "本次附上"
                        },
                    )
                    .on_click(cx.listener(|app, _, w, cx| {
                        if let Some(PanelState::Skills(s)) = app.agents.panel.take() {
                            *app.agents.attachments(s.jobs) = s.selected;
                        }
                        app.dismiss_kit(w, cx);
                    })),
                ),
        )
    }
    pub(super) fn agent_sheet(
        &self,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = match self.agents.panel.as_ref().expect("agent sheet") {
            PanelState::Programs => self.programs_panel(width, height, cx),
            PanelState::Skills(s) => self.skills_panel(s, width, height, cx),
        };
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" {
                    app.dismiss_kit(w, cx);
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui_kit::rgba(colors().scrim))
                    .justify_center()
                    .child(panel),
            )
    }
}
