//! Account roles and text labels do not grant access or change the owning scope.
use super::*;
mod picker;
use picker::{Role, validate_accounts};

pub(super) struct Roles {
    executor: Performer,
    person: Entity<InputState>,
    original_names: [String; 2],
    reviewer: Option<Performer>,
    reviewer_name: Entity<InputState>,
    observers: Vec<Performer>,
    additions: Entity<InputState>,
    other_author: bool,
    query: Entity<InputState>,
    picker: Option<Role>,
    pub(super) unassign: bool,
}

fn person(text: &str) -> Result<Performer, &'static str> {
    let name = text.trim();
    if name.is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return Err("请填写姓名，最多 256 字节。");
    }
    Ok(Performer::Person(name.into()))
}

// Existing assignments can be reviewed even after uninstalling a program.
// Only a device-known profile or local analysis can be newly assigned.
fn assignable_agent(name: &str, known: bool) -> bool {
    builtin(name) || (cfg!(target_os = "linux") && name != "local" && known)
}

#[cfg(target_os = "linux")]
fn extra_profile(name: &str) -> bool {
    !matches!(name, "codex" | "opencode" | "local") && !builtin(name)
}

fn observers(previous: &[Performer], text: &str) -> Result<Vec<Performer>, &'static str> {
    let mut list = previous.to_vec();
    for name in text
        .split([',', '，', '、'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let role = if name == "我" {
            Performer::Me
        } else {
            person(name)?
        };
        if list.contains(&role) {
            return Err("旁观者已在列表中。");
        }
        if list.len() == 16 {
            return Err("最多可以添加 16 位旁观者。");
        }
        list.push(role);
    }
    Ok(list)
}

impl Roles {
    pub(super) fn new(
        execution: &Execution,
        desk: &Desk,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> Self {
        let assignment = &execution.assignment;
        // Editing another author's "Me" must keep their ID. An explicit
        // Member pointing at the current user must stay an explicit Member.
        let resolve = |p: &Performer| match p {
            Performer::Me => team::actor(p, execution.assigned_by, desk.user_id()),
            _ => p.clone(),
        };
        let executor = assignment
            .executor
            .as_ref()
            .map(resolve)
            .unwrap_or(Performer::Me);
        let reviewer = assignment.reviewer.as_ref().map(resolve);
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("搜索账号名称或编号"));
        cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        let mut input = |role: Option<&Performer>, hint: &'static str| {
            let state = cx.new(|cx| InputState::new(w, cx).placeholder(hint));
            if let Some(Performer::Person(name)) = role {
                state.update(cx, |s, cx| s.set_value(name.clone(), w, cx));
            }
            state
        };
        Self {
            unassign: false,
            picker: None,
            query,
            original_names: [Some(&executor), reviewer.as_ref()].map(|role| match role {
                Some(Performer::Person(name)) => name.clone(),
                _ => String::new(),
            }),
            person: input(Some(&executor), "执行者姓名"),
            reviewer_name: input(reviewer.as_ref(), "复核人姓名"),
            additions: input(None, "姓名标签，用逗号分隔"),
            executor,
            reviewer,
            observers: assignment.observers.iter().map(resolve).collect(),
            other_author: execution.assigned_by.is_some_and(|id| id != desk.user_id())
                && *assignment != Assignment::default(),
        }
    }

    // Recovery exports only text supplied in this editor. Do not include the
    // original assignment, the account picker or any cached work metadata.
    pub(super) fn unsent_text(&self, cx: &App) -> String {
        [&self.person, &self.reviewer_name, &self.additions]
            .into_iter()
            .enumerate()
            .filter_map(|(i, field)| {
                let value = field.read(cx).value();
                (!value.is_empty()
                    && self
                        .original_names
                        .get(i)
                        .is_none_or(|initial| initial.as_str() != value.as_ref()))
                .then(|| value.to_string())
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub(super) fn picking(&self) -> bool {
        self.picker.is_some()
    }

    pub(super) fn value(
        &self,
        original: &Assignment,
        app: &Workbench,
        cx: &Context<Workbench>,
    ) -> Result<Assignment, &'static str> {
        let desk = &app.shown;
        if self.unassign {
            return Ok(Assignment::default());
        }
        if self.picking() {
            return Err("请选择账号，或先返回分工。");
        }
        let executor = match &self.executor {
            Performer::Person(_) => person(&self.person.read(cx).value())?,
            // Changing reviewers on an existing assignment shouldn't require
            // reconnecting that agent or sending it a message.
            Performer::Agent(name)
                if original.executor.as_ref() != Some(&self.executor)
                    && !assignable_agent(name, app.known_program(name)) =>
            {
                if !cfg!(target_os = "linux") {
                    return Err("此平台仅支持新指派本机分析。");
                }
                return Err("本机找不到所选 Agent，请检查程序配置或重新选择。");
            }
            role => role.clone(),
        };
        let reviewer = match &self.reviewer {
            Some(Performer::Person(_)) => Some(person(&self.reviewer_name.read(cx).value())?),
            role => role.clone(),
        };
        let value = Assignment {
            executor: Some(executor),
            reviewer,
            observers: observers(&self.observers, &self.additions.read(cx).value())?,
        };
        validate_accounts(&value, desk.user_id(), app.members.rows(desk))?;
        Ok(value)
    }
}

fn field(input: &Entity<InputState>, label: &'static str) -> Div {
    div().min_w_0().flex_1().child(
        Input::new(input)
            .bg(gpui_kit::rgb(crate::appearance::colors().field))
            .aria_label(label)
            .w_full()
            .h(px(32.)),
    )
}

fn choice(
    token: Id,
    label: impl Into<String>,
    on: bool,
    act: impl Fn(&mut Roles, &mut Window, &mut Context<Workbench>) + 'static,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    let label = label.into();
    control(format!("role-{label}"))
        .flex_1()
        .h(px(28.))
        .px_1()
        .text_size(px(13.))
        .bg(rgb(if on { colors().select } else { colors().card }))
        .text_color(rgb(if on { colors().accent } else { colors().subtle }))
        .child(div().min_w_0().truncate().child(label))
        .on_click(cx.listener(move |app, _, w, cx| {
            if !app.sending
                && let Some(edit) = &mut app.team_panel.editor
                && edit.token == token
                && let Draft::Assign(roles) = &mut edit.draft
            {
                act(roles, w, cx);
                app.error = None;
                cx.notify();
            }
        }))
}

impl Workbench {
    pub(super) fn roles_editor(&self, roles: &Roles, token: Id, cx: &mut Context<Self>) -> Div {
        if roles.unassign {
            return column()
                .gap_2()
                .child(caption(
                    "将清除当前执行者、复核人和旁观者，保留所有历史执行记录。",
                ))
                .child(row().child(choice(
                    token,
                    "返回修改",
                    false,
                    |r, _, _| r.unassign = false,
                    cx,
                )));
        }
        if let Some(role) = roles.picker {
            return self.member_picker(roles, token, role, cx);
        }
        let mut body = column().gap_2().child(caption("执行者")).child(
            row()
                .gap_1()
                .child(choice(
                    token,
                    "本人",
                    roles.executor == Performer::Me,
                    |r, _, _| r.executor = Performer::Me,
                    cx,
                ))
                .child(choice(
                    token,
                    "账号",
                    matches!(roles.executor, Performer::Member(_)),
                    |r, w, cx| r.pick(Role::Execute, w, cx),
                    cx,
                ))
                .child(choice(
                    token,
                    "标签",
                    matches!(roles.executor, Performer::Person(_)),
                    |r, w, cx| {
                        r.executor = Performer::Person(String::new());
                        r.person.update(cx, |s, cx| s.focus(w, cx));
                    },
                    cx,
                ))
                .child(choice(
                    token,
                    "Agent",
                    matches!(roles.executor, Performer::Agent(_)),
                    |r, _, _| {
                        if !matches!(r.executor, Performer::Agent(_)) {
                            r.executor = Performer::Agent(team::DEPENDENCIES.into());
                        }
                    },
                    cx,
                )),
        );
        match &roles.executor {
            Performer::Me => {}
            Performer::Member(id) => body = body.child(self.picked_member(*id, Role::Execute)),
            Performer::Person(_) => {
                body = body
                    .child(field(&roles.person, "执行者姓名标签").flex_none())
                    .child(caption("姓名标签由指派者代记，不绑定账号。"));
            }
            Performer::Agent(name) => {
                for pair in [
                    #[cfg(target_os = "linux")]
                    [("Codex", "codex"), ("OpenCode", "opencode")],
                    [
                        (team::DEPENDENCIES, team::DEPENDENCIES),
                        (team::SCHEDULE, team::SCHEDULE),
                    ],
                ] {
                    let mut choices = row().gap_1();
                    for (label, program) in pair {
                        choices = choices.child(choice(
                            token,
                            label,
                            program == name,
                            move |r, _, _| r.executor = Performer::Agent(program.into()),
                            cx,
                        ));
                    }
                    body = body.child(choices);
                }
                #[cfg(target_os = "linux")]
                {
                    let mut installed = column()
                        .id("role-installed-agents")
                        .flex_none()
                        .gap_1()
                        .max_h(px(92.))
                        .overflow_y_scroll();
                    let mut any = false;
                    for profile in self
                        .agents
                        .programs
                        .iter()
                        .filter(|p| extra_profile(&p.name))
                    {
                        any = true;
                        let program = profile.name.clone();
                        let display = crate::desk::ui::chat::agent_label(&program);
                        let label = if display.eq_ignore_ascii_case(&profile.protocol) {
                            display.to_owned()
                        } else {
                            format!("{display}   ·   {}", profile.protocol)
                        };
                        let tip = format!("{label}\n{}", profile.program.display());
                        installed = installed.child(
                            choice(
                                token,
                                label,
                                &program == name,
                                move |r, _, _| r.executor = Performer::Agent(program.clone()),
                                cx,
                            )
                            .flex_none()
                            .justify_start()
                            .px_2()
                            .tooltip(move |w, cx| {
                                crate::desk::ui::calendar::hover_note(&tip).build(w, cx)
                            }),
                        );
                    }
                    if any {
                        body = body.child(installed);
                    }
                }
                body = body.child(caption(if builtin(name) {
                    "本机分析，仅在点「运行 Agent」时启动。".to_owned()
                } else if cfg!(target_os = "linux")
                    && assignable_agent(name, self.known_program(name))
                {
                    "只保存分工。后台运行前会单独确认发送内容。".to_owned()
                } else if cfg!(target_os = "linux") {
                    format!("本机找不到 {name}，可保留已有分工或改派。")
                } else {
                    format!("已指派 {name}。外部 Agent 仅能在 Linux 运行，可保留分工或改派。")
                }));
            }
        }
        body = body.child(caption("复核人")).child(
            row()
                .gap_1()
                .child(choice(
                    token,
                    "不指定",
                    roles.reviewer.is_none(),
                    |r, _, _| r.reviewer = None,
                    cx,
                ))
                .child(choice(
                    token,
                    "本人复核",
                    roles.reviewer == Some(Performer::Me),
                    |r, _, _| r.reviewer = Some(Performer::Me),
                    cx,
                ))
                .child(choice(
                    token,
                    "选账号",
                    matches!(roles.reviewer, Some(Performer::Member(_))),
                    |r, w, cx| r.pick(Role::Review, w, cx),
                    cx,
                ))
                .child(choice(
                    token,
                    "填姓名",
                    matches!(roles.reviewer, Some(Performer::Person(_))),
                    |r, w, cx| {
                        r.reviewer = Some(Performer::Person(String::new()));
                        r.reviewer_name.update(cx, |s, cx| s.focus(w, cx));
                    },
                    cx,
                )),
        );
        match &roles.reviewer {
            Some(Performer::Person(_)) => {
                body = body
                    .child(field(&roles.reviewer_name, "复核人姓名标签").flex_none())
                    .child(caption("由指派者代记复核意见。"))
            }
            Some(Performer::Agent(name)) => {
                body = body.child(caption(format!("当前复核人 · Agent {name}")))
            }
            Some(Performer::Member(id)) => body = body.child(self.picked_member(*id, Role::Review)),
            Some(Performer::Me) => {}
            None => body = body.child(caption("由指派者核对结果。")),
        }
        body = body.child(caption("旁观者"));
        if !roles.observers.is_empty() {
            let mut list = row().gap_1().flex_wrap();
            for (index, actor) in roles.observers.iter().enumerate() {
                let expected = actor.clone();
                let tip = self.members.full_label(&self.shown, actor);
                list = list.child(
                    control(format!("remove-observer-{index}"))
                        .max_w(gpui_kit::relative(1.0))
                        .h(px(26.))
                        .bg(rgb(colors().card))
                        .child(
                            caption(self.members.label(&self.shown, actor))
                                .min_w_0()
                                .truncate(),
                        )
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                        })
                        .child(icon(Icon::Close, colors().subtle))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !app.sending
                                && let Some(edit) = &mut app.team_panel.editor
                                && edit.token == token
                                && let Draft::Assign(r) = &mut edit.draft
                                && r.observers.get(index) == Some(&expected)
                            {
                                r.observers.remove(index);
                                cx.notify();
                            }
                        })),
                );
            }
            body = body.child(list);
        }
        if roles.observers.len() < 16 {
            body = body.child(
                row()
                    .gap_1()
                    .child(field(&roles.additions, "旁观者姓名标签"))
                    .child(
                        choice(
                            token,
                            "添加账号",
                            false,
                            |r, w, cx| r.pick(Role::Observe, w, cx),
                            cx,
                        )
                        .flex_none()
                        .px_2(),
                    ),
            );
        }
        if roles.other_author {
            body = body.child(
                caption("保存后你将成为指派者。已绑定的账号仍指向原成员。")
                    .text_color(rgb(colors().amber)),
            );
        }
        body = body.child(caption("分工不改变范围和权限。"));
        if self
            .selected()
            .is_some_and(|r| r.item.execution.assignment != Assignment::default())
        {
            body = body.child(row().child(choice(
                token,
                "取消指派",
                false,
                |r, _, _| r.unassign = true,
                cx,
            )));
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_analyses_and_recognized_programs_are_new_assignment_choices() {
        for name in [team::DEPENDENCIES, team::SCHEDULE] {
            assert!(assignable_agent(name, false));
        }
        for name in ["codex", "opencode", "writer", "pi-dev"] {
            assert_eq!(assignable_agent(name, true), cfg!(target_os = "linux"));
        }
        assert!(!assignable_agent("local", true));
        assert!(!assignable_agent("removed-profile", false));
        #[cfg(target_os = "linux")]
        {
            for name in [
                "local",
                "codex",
                "opencode",
                team::DEPENDENCIES,
                team::SCHEDULE,
            ] {
                assert!(!extra_profile(name));
            }
            assert!(extra_profile("pi-dev"));
        }
    }

    #[test]
    fn observers_preserve_existing_actors_and_reject_duplicates_or_overflow() {
        let old = [
            Performer::Agent(team::DEPENDENCIES.into()),
            Performer::Person("王、李".into()),
        ];
        let roles = observers(&old, "李明， 我").unwrap();
        assert_eq!(roles[..2], old);
        assert_eq!(
            &roles[2..],
            &[Performer::Person("李明".into()), Performer::Me]
        );
        assert!(observers(&roles, "我").is_err());
        assert!(observers(&roles, "王, 王").is_err());
        assert!(observers(&[], &"人".repeat(86)).is_err());
        let names = (1..=16)
            .map(|n| n.to_string())
            .collect::<Vec<_>>()
            .join(",");
        assert_eq!(observers(&[], &names).unwrap().len(), 16);
        assert!(observers(&[Performer::Me], &names).is_err());
    }
}
