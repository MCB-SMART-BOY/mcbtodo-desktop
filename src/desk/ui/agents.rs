//! Device programs and explicit, one-turn Vault attachments.
use super::*;
mod catalog;
mod location;
mod programs;
mod project;
pub(super) use catalog::ProgramSettings;
use mcbtodo_client::desk::AgentProgram;
#[cfg(feature = "team")]
use mcbtodo_client::desk::VaultSkill;

/// Keep all program forms aligned as the inspector grows.
pub(super) fn program_inset(width: f32) -> f32 {
    ((width - 608.) / 2.).max(if width < 440. { 16. } else { 28. })
}

#[derive(Default)]
pub(in crate::desk) struct AgentKit {
    pub(in crate::desk) programs: Vec<AgentProgram>,
    #[cfg(feature = "team")]
    pub(in crate::desk) chat: Vec<VaultSkill>,
    #[cfg(feature = "team")]
    pub(super) jobs: Vec<VaultSkill>,
    // Only names from an explicit, authorized review, never the skill body.
    #[cfg(feature = "team")]
    skill_names: Option<(materials::Recipient, Vec<String>)>,
    loading: Option<Id>,
    launching: Option<Id>,
    pub(super) program_status: Option<Result<String, String>>,
    error: Option<String>,
    panel: Option<PanelState>,
}
enum PanelState {
    Project(Box<project::Picker>),
    #[cfg(feature = "team")]
    Skills(Box<Selection>),
}
#[cfg(feature = "team")]
struct Selection {
    token: Id,
    jobs: bool,
    recipient: materials::Recipient,
    // A preview only owns a pending edit. Closing the sheet drops it.
    mention: Option<materials::PendingMention>,
    skills: Vec<VaultSkill>,
    selected: Vec<VaultSkill>,
    preview: usize,
    loading: bool,
    error: Option<String>,
}
#[cfg(feature = "team")]
#[derive(PartialEq, Eq, Debug)]
enum SkillChange {
    Unchanged,
    Removal,
    Addition,
}

#[cfg(feature = "team")]
impl SkillChange {
    // Re-selecting the same set in a different order is not an attachment.
    fn between<T: PartialEq>(before: &[T], after: &[T]) -> Self {
        if after.iter().any(|skill| !before.contains(skill)) {
            Self::Addition
        } else if before.iter().any(|skill| !after.contains(skill)) {
            Self::Removal
        } else {
            Self::Unchanged
        }
    }
}

impl AgentKit {
    pub(in crate::desk) fn showing(&self) -> bool {
        self.panel.is_some()
    }
    #[cfg(feature = "team")]
    pub(in crate::desk) fn reset_selection(&mut self) {
        self.panel = None;
        self.chat.clear();
        self.jobs.clear();
        self.skill_names = None;
    }
    #[cfg(feature = "team")]
    fn attachments(&mut self, jobs: bool) -> &mut Vec<VaultSkill> {
        if jobs { &mut self.jobs } else { &mut self.chat }
    }
    #[cfg(feature = "team")]
    fn selection(&mut self) -> Option<&mut Selection> {
        match &mut self.panel {
            Some(PanelState::Skills(s)) => Some(s),
            _ => None,
        }
    }
}

#[cfg(feature = "team")]
pub(super) fn skill_name(name: &str) -> &str {
    match name {
        "mcbtodo-daily-review" => "每日复盘",
        "mcbtodo-replan" => "智能排期",
        "mcbtodo-weekly-plan" => "周计划",
        "mcbtodo-dependencies" => "依赖分析",
        "mcbtodo-inbox" => "收件箱整理",
        other => other,
    }
}
#[cfg(feature = "team")]
fn skill_preview(
    skills: &[VaultSkill],
    selected: &[VaultSkill],
    query: &str,
    exact: bool,
) -> Option<usize> {
    // A stale named selection must not silently open a different skill.
    if exact {
        return skills.iter().position(|s| s.name == query);
    }
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return skills
            .iter()
            .position(|s| selected.contains(s))
            .or_else(|| (!skills.is_empty()).then_some(0));
    }
    skills
        .iter()
        .position(|s| s.name.to_lowercase() == query)
        .or_else(|| {
            skills.iter().position(|s| {
                skill_name(&s.name).to_lowercase().contains(&query)
                    || s.name.to_lowercase().contains(&query)
                    || s.description.to_lowercase().contains(&query)
            })
        })
}

impl Workbench {
    #[cfg(feature = "team")]
    pub(super) fn visible_skill_names(&self) -> &[String] {
        let Some((owner, names)) = &self.agents.skill_names else {
            return &[];
        };
        if *owner == materials::Recipient::current(&self.shown) {
            names
        } else {
            &[]
        }
    }

    #[cfg(feature = "team")]
    fn open_skills(&mut self, jobs: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.review_skills(jobs, None, w, cx);
    }

    #[cfg(feature = "team")]
    pub(super) fn review_skills(
        &mut self,
        jobs: bool,
        mention: Option<(String, materials::PendingMention)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending {
            return;
        }
        let token = Id::new_v4();
        let exact = mention
            .as_ref()
            .is_some_and(|(name, _)| self.visible_skill_names().contains(name));
        let selected = self.agents.attachments(jobs).clone();
        self.agents.panel = Some(PanelState::Skills(Box::new(Selection {
            token,
            jobs,
            recipient: materials::Recipient::current(&self.shown),
            mention: None,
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
                let recipient = materials::Recipient::current(&app.shown);
                if s.recipient != recipient
                    || app.read_denied
                    || app.offline.is_some()
                    || app.shown.agent_access().blocked(true).is_some()
                {
                    s.error = Some("接收方或权限已变化，请重新选择技能。".into());
                    app.agents.skill_names = None;
                } else {
                    match result {
                        Ok(skills) => {
                            s.selected.retain(|v| skills.contains(v));
                            let query = mention.as_ref().map_or("", |(q, _)| q.as_str());
                            let preview = skill_preview(&skills, &s.selected, query, exact);
                            if let Some(index) = preview {
                                s.preview = index;
                                s.mention = mention.map(|(_, edit)| edit);
                            } else if !skills.is_empty() {
                                s.error = Some("没有匹配的技能。请关闭后修改关键词。".into());
                            }
                            let names = skills.iter().map(|s| s.name.clone()).collect();
                            s.skills = skills;
                            app.agents.skill_names = Some((recipient, names));
                        }
                        Err(e) => {
                            s.error = Some(format!("{e:#}"));
                            app.agents.skill_names = None;
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    #[cfg(feature = "team")]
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
        let add = if jobs {
            control("add-skills").child(icon(Icon::Plus, colors().accent))
        } else {
            control("add-skills")
                .px(px(5.))
                .gap(px(4.))
                .text_size(px(12.))
                .child(icon(Icon::Layers, colors().muted))
        };
        let mut strip = row().flex_1().min_w_0().gap_1().child(
            add.child("技能")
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
    #[cfg(feature = "team")]
    fn close_kit(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("cancel-kit")
            .child("关闭")
            .on_click(cx.listener(|app, _, w, cx| app.dismiss_kit(w, cx)))
    }
    fn dismiss_kit(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.agents.panel = None;
        #[cfg(feature = "team")]
        if self.background.reviewing() {
            cx.notify();
            return;
        }
        self.input.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }
    #[cfg(feature = "team")]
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
        if s.recipient != materials::Recipient::current(&self.shown)
            || self.read_denied
            || self.offline.is_some()
            || self.shown.agent_access().blocked(true).is_some()
        {
            return panel.child(caption("接收方或权限已变化，请关闭后重新核对。"));
        }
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
        let token = s.token;
        let preview = s.preview;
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
                if let Some(selection) = app.agents.selection().filter(|s| s.token == token) {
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
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(s) = app.agents.selection()
                                && s.token == token
                                && s.preview == preview
                                && let Some(skill) = s.skills.get(preview)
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
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.agents.selection().is_none_or(|s| s.token != token) {
                            return;
                        }
                        if let Some(PanelState::Skills(s)) = app.agents.panel.take()
                            && !s.loading
                            && s.error.is_none()
                            && s.recipient == materials::Recipient::current(&app.shown)
                            && !app.sending
                            && !app.read_denied
                            && app.offline.is_none()
                            && app.shown.agent_access().blocked(true).is_none()
                        {
                            let change =
                                SkillChange::between(app.agents.attachments(s.jobs), &s.selected);
                            if change == SkillChange::Addition
                                && let Some(edit) = s.mention
                                && !edit.clear(app, w, cx)
                            {
                                app.error = Some("输入已变化，未附上技能。请重新选择。".into());
                            } else if change != SkillChange::Unchanged {
                                app.chat_panels.cancel_timing();
                                *app.agents.attachments(s.jobs) = s.selected;
                            }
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
            PanelState::Project(p) => self.project_panel(p, width, height, cx),
            #[cfg(feature = "team")]
            PanelState::Skills(s) => self.skills_panel(s, width, height, cx),
        };
        self.reading_overlay(body, width, panel, cx, Self::dismiss_kit)
    }
}

#[cfg(all(test, feature = "team"))]
#[test]
fn skill_mention_requires_a_newly_confirmed_attachment() {
    use SkillChange::{Addition, Removal, Unchanged};
    let before = ["one", "two"];
    assert_eq!(SkillChange::between::<&str>(&[], &[]), Unchanged);
    assert_eq!(SkillChange::between(&before, &before), Unchanged);
    assert_eq!(SkillChange::between(&before, &["two", "one"]), Unchanged);
    assert_eq!(SkillChange::between(&before, &["one"]), Removal);
    assert_eq!(SkillChange::between(&before, &[]), Removal);
    assert_eq!(SkillChange::between(&[], &["one"]), Addition);
    assert_eq!(SkillChange::between(&before, &["one", "three"]), Addition);
}
