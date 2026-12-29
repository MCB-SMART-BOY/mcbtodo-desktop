use super::*;
use chrono::{DateTime, TimeDelta};
use chrono_tz::Tz;

fn duration(elapsed: TimeDelta) -> String {
    let ms = elapsed.num_milliseconds();
    if ms == 0 {
        return "不足 1 毫秒".into();
    }
    if ms < 1_000 {
        return format!("{ms} 毫秒");
    }
    let sec = elapsed.num_seconds();
    if sec < 60 {
        return format!("{sec} 秒");
    }
    crate::desk::ui::chrome::minutes(elapsed.num_minutes())
}

// Always use the immutable recorded plan, not the current calendar block.
fn interval(start: DateTime<Utc>, end: Option<DateTime<Utc>>, zone: Tz, actual: bool) -> String {
    let clock = if !actual {
        "%R"
    } else if end.is_some_and(|t| t - start < TimeDelta::seconds(1)) {
        "%T%.3f"
    } else {
        "%T"
    };
    let (at, until) = team::local_span(start, end, zone, clock);
    match until {
        None => format!("{at} 起"),
        Some(until) => format!("{at}–{until}"),
    }
}

// Preserve access to the full record when the original exceeds the old
// threshold, even when a formatted link shortens the visible excerpt.
fn result_excerpt(result: &str) -> Option<String> {
    result.chars().nth(78)?;
    // Use a bounded prefix for each collapsed history row. Parse whole
    // blocks so a line inside a code fence is never interpreted as emphasis.
    let prefix = &result[..result.floor_char_boundary(1024)];
    let text = if crate::reading::has_markup(prefix)
        && let Some(::markdown::mdast::Node::Root(doc)) = crate::reading::parse(prefix)
    {
        let prose = doc
            .children
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(" ");
        if prose.trim().is_empty() {
            prefix.to_owned()
        } else {
            prose
        }
    } else {
        prefix.to_owned()
    }
    .replace(['\r', '\n'], " ");
    if let Some((cut, _)) = text.char_indices().nth(75)
        && text.chars().nth(78).is_some()
    {
        return Some(format!("{}…", &text[..cut]));
    }
    Some(text)
}

fn line(label: &'static str, value: impl Into<String>) -> Div {
    field(label, value.into())
}

fn field(label: &'static str, value: impl gpui_kit::IntoElement) -> Div {
    row()
        .flex_none()
        .items_start()
        .min_h(px(22.))
        .gap_1()
        .child(caption(label).flex_none().w(px(60.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(13.))
                .child(value),
        )
}

fn phase(status: RunStatus) -> Div {
    let tone = crate::desk::ui::run_ink(status);
    row()
        .gap_1()
        .child(icon(crate::desk::ui::run_icon(status), tone))
        .child(caption(team::status(status)).text_color(rgb(tone)))
}

fn recorder(user: Id, app: &Workbench) -> String {
    let desk = &app.shown;
    if user == desk.user_id() {
        format!("我（{}）", desk.user_name())
    } else {
        app.members.label(desk, &Performer::Member(user))
    }
}

fn record(item: Id, run: &Run, n: usize, app: &Workbench, cx: &mut Context<Workbench>) -> Div {
    let desk = &app.shown;
    let actor = team::actor(&run.executor, Some(run.assigned_by), desk.user_id());
    let executor = app.members.label(desk, &actor);
    let tip = app.members.full_label(desk, &actor);
    let mut head = row()
        .flex_none()
        .gap_1()
        .flex_wrap()
        .child(
            caption(format!("第 {n} 次 · {executor}"))
                .text_color(rgb(colors().text))
                .flex_1()
                .min_w_0()
                .truncate()
                .id(format!("executor-{}", run.id))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                }),
        )
        .child(phase(run.status));
    if let Some(end) = run.ended {
        head = head.child(caption(duration(end - run.started)));
    }
    let planned = run.planned.map_or_else(
        || "未排期".into(),
        |b| interval(b.start, Some(b.end), desk.zone, false),
    );
    let mut card = column()
        .flex_none()
        .gap_1()
        .pt_2()
        .border_t_1()
        .border_color(rgb(colors().rule))
        .child(head)
        .child(line("原计划", planned))
        .child(line(
            "实际",
            interval(run.started, run.ended, desk.zone, true),
        ));
    let agent = matches!(run.executor, Performer::Agent(_));
    let delegated = matches!(run.executor, Performer::Person(_) | Performer::Agent(_))
        || !responsible(Some(&run.executor), Some(run.assigned_by), run.started_by);
    if let Some(end) = run.ended_by.filter(|&id| id != run.started_by) {
        card = card
            .child(line(
                "开始",
                format!("{} 记录", recorder(run.started_by, app)),
            ))
            .child(line("结束", format!("{} 记录", recorder(end, app))));
    } else if delegated {
        card = card.child(line(
            if agent { "发起人" } else { "记录人" },
            recorder(run.started_by, app),
        ));
    }
    if !run.result.is_empty() {
        let label = if matches!(run.status, RunStatus::Stopped | RunStatus::Failed) {
            "原因"
        } else {
            "共享记录"
        };
        if let Some(excerpt) = result_excerpt(&run.result) {
            card = card.child(line(label, excerpt));
            let id = run.id;
            card = card.child(
                control(format!("read-{id}"))
                    .text_color(rgb(colors().accent))
                    .child("查看共享记录")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.shown.focus != Some(item) || app.read_denied {
                            return;
                        }
                        app.team_panel.reading = Some((item, id));
                        w.focus(&app.focus, cx);
                        cx.notify();
                    })),
            );
        } else {
            card = card.child(field(
                label,
                crate::reading::compact(("run-result", n), &run.result),
            ));
        }
    }
    if agent && run.status == RunStatus::PendingReview {
        use mcbtodo_client::desk::AgentDelivery;
        let hint = match run.agent_delivery {
            Some(AgentDelivery::ReceiptOnly) => {
                "尚未共享成果。发起人可在复核前提交一次核对后的摘要。"
            }
            Some(AgentDelivery::Shared) => "发起人已共享核对后的摘要。私密对话未自动附上。",
            None => "共享记录可能仅为收件说明或节选。材料不足时可暂缓或退回补充。",
        };
        card = card.child(caption(hint).line_height(px(19.)).whitespace_normal());
    }
    if let Some(by) = run.reviewed_by {
        if let Some(reviewer) = run.reviewed_with.as_ref().and_then(|a| a.reviewer.as_ref())
            && (matches!(reviewer, Performer::Person(_) | Performer::Agent(_))
                || !responsible(Some(reviewer), run.review_assigned_by, by))
        {
            card = card
                .child(line(
                    "复核人",
                    app.members.label(
                        desk,
                        &team::actor(reviewer, run.review_assigned_by, desk.user_id()),
                    ),
                ))
                .child(line("记录人", recorder(by, app)));
        } else {
            card = card.child(line("复核人", recorder(by, app)));
        }
    }
    if !run.feedback.is_empty() {
        card = card.child(field(
            "意见",
            crate::reading::compact(("run-feedback", n), &run.feedback),
        ));
    }
    card
}

impl Workbench {
    fn role_line(&self, role: &'static str, actors: &[Performer], by: Option<Id>) -> Stateful<Div> {
        let resolved = actors
            .iter()
            .map(|p| team::actor(p, by, self.shown.user_id()));
        let short = resolved
            .clone()
            .map(|p| self.members.label(&self.shown, &p))
            .collect::<Vec<_>>()
            .join("、");
        let full = resolved
            .map(|p| self.members.full_label(&self.shown, &p))
            .collect::<Vec<_>>()
            .join("\n");
        line(role, short)
            .id(format!("role-line-{role}"))
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(w, cx)
            })
    }

    pub(in crate::desk::ui::inspect) fn execution_panel(
        &self,
        r: &Row,
        cx: &mut Context<Self>,
    ) -> Div {
        let item = r.item.id;
        let e = &r.item.execution;
        let a = &e.assignment;
        let editable = self.team_writable() && !self.team_panel.editing();
        let draft = self
            .team_panel
            .editor
            .as_ref()
            .filter(|edit| edit.item == item && edit.seen.same_scope(&self.shown));
        let mut heading = row().flex_none().min_h(px(30.)).child(
            caption("执行与复核")
                .text_size(px(14.))
                .font_weight(FontWeight::SEMIBOLD)
                .flex_1()
                .text_color(rgb(colors().text)),
        );
        let mut body = column()
            .flex_none()
            .mb_3()
            .py_2()
            .border_t_1()
            .border_color(rgb(colors().rule))
            .gap_1();
        if let Some(other) = self.team_panel.editor.as_ref().filter(|_| draft.is_none())
            && other.seen.same_scope(&self.shown)
            && self.shown.view.rows.iter().any(|r| r.item.id == other.item)
        {
            let (target, token) = (other.item, other.token);
            body = body.child(
                row()
                    .flex_wrap()
                    .child(
                        caption("另一项工作有未保存的执行编辑")
                            .text_color(rgb(colors().amber))
                            .flex_1()
                            .min_w(px(128.)),
                    )
                    .child(
                        button("return-team-editor", "返回编辑").on_click(cx.listener(
                            move |app, _, w, cx| {
                                if !app.sending
                                    && app.form.is_none()
                                    && app.team_panel.editor.as_ref().is_some_and(|e| {
                                        e.token == token && e.seen.same_scope(&app.shown)
                                    })
                                    && app.shown.view.rows.iter().any(|r| r.item.id == target)
                                {
                                    app.select(target, cx);
                                    app.nav.detail_expanded = true;
                                    w.focus(&app.focus, cx);
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            );
        }
        let selected = self.team_panel.selected_run(&self.shown);
        let historical = selected.is_some_and(|id| e.runs.last().is_none_or(|last| last.id != id));
        if editable && !historical && may_assign(r, &self.shown) && draft.is_none() {
            let name = if a.executor.is_none() {
                "指派"
            } else {
                "改派"
            };
            heading = heading.child(self.team_button(name, Command::Assign, false, cx));
        }
        body = body.child(heading);
        if let Some(back) = self.return_center_button(item, cx) {
            body = body.child(back);
        }
        if historical {
            if let Some(edit) = draft {
                // A newer attempt arrived while this editor was open. Keep
                // the unsent text available to copy until its owner cancels.
                return body.child(self.execution_editor(edit, r.item.rev, cx));
            }
            body = body.child(caption("已定位历史执行 · 只读").text_color(rgb(colors().amber)));
            if let Some((i, run)) = e
                .runs
                .iter()
                .enumerate()
                .find(|(_, run)| Some(run.id) == selected)
            {
                body = body.child(record(item, run, i + 1, self, cx));
            } else {
                body = body.child(caption("指定执行已不可见，未打开其他记录。"));
            }
            return body.child(button("latest-run", "查看最新执行").on_click(cx.listener(
                move |app, _, _, cx| {
                    if app.shown.focus == Some(item) {
                        app.team_panel.select_run(item, None);
                        cx.notify();
                    }
                },
            )));
        }
        if let Some(edit) = draft.filter(|edit| matches!(edit.draft, Draft::Assign(_))) {
            return body.child(self.execution_editor(edit, r.item.rev, cx));
        }
        if a.reviewer.is_some() {
            body = body.child(self.role_line("复核人", a.reviewer.as_slice(), e.assigned_by));
        } else if a.executor.is_some() || current_run(e).is_some() {
            body = body.child(line("复核人", "由指派者核对"));
        }
        if let Some(id) = TeamPanel::reviewer(e)
            && (current_run(e).is_some() || a.executor.is_some())
            && !matches!(a.reviewer, Some(Performer::Member(_) | Performer::Me))
        {
            body = body.child(line("复核记录", recorder(id, self)));
        }
        if !a.observers.is_empty() {
            body = body.child(self.role_line("旁观", &a.observers, e.assigned_by));
        }
        if let Some(issuer) = e.assigned_by
            && issuer != self.shown.user_id()
        {
            body =
                body.child(self.role_line("指派者", &[Performer::Member(issuer)], e.assigned_by));
        }
        if r.item.home != self.shown.scope {
            let home = r.item.home;
            body = body.child(
                button("follow-execution-home", "到归属范围查看分工")
                    .on_click(cx.listener(move |app, _, w, cx| app.follow_work(home, item, w, cx))),
            );
        } else if !self.shown.can_write_work() {
            body = body.child(caption("当前范围没有工作写入权限。"));
        } else if let Some(reason) = self.center_blocker()
            && !self.team_panel.editing()
        {
            body = body.child(caption(reason).text_color(rgb(colors().amber)));
        }
        // Keep the focused form and its confirmation together. A lengthy result
        // or expanded history should not push the confirmation below the fold.
        if let Some(edit) = draft {
            body = body.child(self.execution_editor(edit, r.item.rev, cx));
        }
        if let Some(run) = e.runs.last() {
            body = body.child(record(item, run, e.runs.len(), self, cx));
        }
        if draft.is_none() && editable {
            body = body.child(self.execution_actions(r, cx));
        }
        if e.runs.len() > 1 {
            let open = self.team_panel.history == Some(item);
            body = body.child(
                control("execution-history")
                    .justify_start()
                    .child(icon(
                        if open { Icon::Down } else { Icon::Right },
                        colors().accent,
                    ))
                    .child(
                        caption(if open {
                            "收起历史".to_string()
                        } else {
                            format!("更早的执行 · {} 次", e.runs.len() - 1)
                        })
                        .text_color(rgb(colors().accent)),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.shown.focus == Some(item) {
                            app.team_panel.history = (!open).then_some(item);
                            cx.notify();
                        }
                    })),
            );
            if open {
                for (i, run) in e.runs.iter().enumerate().rev().skip(1) {
                    body = body.child(record(item, run, i + 1, self, cx));
                }
            }
        }
        body
    }

    pub(in crate::desk::ui::inspect) fn execution_actions(
        &self,
        r: &Row,
        cx: &mut Context<Self>,
    ) -> Div {
        let e = &r.item.execution;
        let actions = row().gap_1().flex_wrap().mt_1();
        let me = self.shown.user_id();
        if let Some(run) = current_run(e) {
            let command = |outcome| Command::Record(outcome, run.id);
            if run.status == RunStatus::PendingReview {
                let actions = if self.may_record(r, run, Outcome::Deliver) {
                    actions.child(self.team_button(
                        "共享成果",
                        command(Outcome::Deliver),
                        false,
                        cx,
                    ))
                } else {
                    actions
                };
                if !self.may_record(r, run, Outcome::Approve) {
                    return actions.child(caption(
                        if matches!(e.assignment.reviewer, Some(Performer::Member(_))) {
                            "等待指定账号复核。"
                        } else {
                            "等待指派者复核。"
                        },
                    ));
                }
                let delegated = matches!(
                    e.assignment.reviewer,
                    Some(Performer::Person(_) | Performer::Agent(_))
                );
                return actions
                    .child(self.team_button(
                        if delegated {
                            "登记通过"
                        } else {
                            "通过本次执行"
                        },
                        command(Outcome::Approve),
                        true,
                        cx,
                    ))
                    .child(self.team_button(
                        if delegated { "登记退回" } else { "退回" },
                        command(Outcome::Return),
                        false,
                        cx,
                    ));
            }
            // A profile may disappear while its process is still running.
            // The recorded local run governs stop and recovery, never launch.
            #[cfg(target_os = "linux")]
            if run.started_by == me
                && matches!(&run.executor, Performer::Agent(program) if program != "local" && !builtin(program))
                && !self.background.untracked(&self.shown, r.item.id, run.id)
            {
                return self.background_controls(r.item.id, run.id, cx);
            }
            if !self.may_record(r, run, Outcome::Failure) {
                return caption(
                    if self.shown.is_owner() && self.members.rows(&self.shown).is_none() {
                        "尚未核实启动账号的有效写权，暂不能代记失败。"
                    } else {
                        "请由启动账号结束本次执行。"
                    },
                );
            }
            if run.started_by != me {
                return actions
                    .child(caption("启动账号已失去写权。库主核实后可登记失败或中止。"))
                    .child(self.team_button("记录失败", command(Outcome::Failure), false, cx))
                    .child(self.team_button("登记中止", command(Outcome::Stop), false, cx));
            }
            if matches!(run.executor, Performer::Agent(_)) {
                return actions
                    .child(self.team_button("记录失败", command(Outcome::Failure), false, cx))
                    .child(self.team_button("登记中止", command(Outcome::Stop), false, cx))
                    .child(caption("本机未跟踪。请先核实外部状态，登记不会停止程序。"));
            }
            let delegated = team::actor(&run.executor, Some(run.assigned_by), me) != Performer::Me;
            return actions
                .child(self.team_button(
                    if delegated {
                        "代记结束"
                    } else {
                        "结束执行"
                    },
                    command(Outcome::Success),
                    true,
                    cx,
                ))
                .child(self.team_button("失败", command(Outcome::Failure), false, cx));
        }
        // Closing a work doesn't hide a pending finish or review. Only a new
        // execution needs the item to remain active and dependency-ready.
        let Some(executor) = &e.assignment.executor else {
            return div();
        };
        if !r.ready {
            return caption(if r.item.status.is_active() {
                "前置未完成，尚不能开始。"
            } else {
                "工作已结束，保留执行记录。"
            });
        }
        if !responsible(Some(executor), e.assigned_by, me) {
            return caption(
                if matches!(executor, Performer::Agent(_) | Performer::Person(_)) {
                    "请由指派者发起或代记执行。"
                } else {
                    "等待执行账号开始。"
                },
            );
        }
        let title = match executor {
            Performer::Me | Performer::Member(_) => "开始执行",
            Performer::Person(_) => "代记开始",
            Performer::Agent(program) if builtin(program) => "运行 Agent",
            #[cfg(target_os = "linux")]
            Performer::Agent(_) if team::can_background(r, self) => "后台运行",
            #[cfg(target_os = "linux")]
            Performer::Agent(program) if program == "local" || !self.known_program(program) => {
                return caption("本机找不到这个 Agent。请检查程序配置或改派。");
            }
            #[cfg(not(target_os = "linux"))]
            Performer::Agent(_) => {
                return caption("外部 Agent 仅能在 Linux 运行。可保留分工或改派。");
            }
            #[cfg(target_os = "linux")]
            Performer::Agent(_) => {
                return column()
                    .gap_1()
                    .child(caption("在会话里附上工作，点「发送并计时」。"))
                    .child(
                        control("execution-chat")
                            .child("前往会话")
                            .text_color(rgb(colors().accent))
                            .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Chat, w, cx))),
                    );
            }
        };
        let mut actions = actions.child(self.team_button(title, Command::Start, true, cx));
        if let Performer::Agent(program) = executor {
            if builtin(program) {
                actions = actions.child(caption("本机运行"));
            } else if cfg!(target_os = "linux") {
                actions = actions.child(
                    control("execution-chat")
                        .child("前往会话")
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Chat, w, cx))),
                );
            }
        }
        if e.runs
            .last()
            .is_some_and(|run| run.status == RunStatus::Approved)
        {
            actions = actions.child(caption("可在标题旁标为完成。"));
        }
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn result_excerpt_counts_visible_characters_and_keeps_the_full_record_reachable() {
        let body = format!("**{}**", "字".repeat(76));
        assert_eq!(result_excerpt(&body), Some("字".repeat(76)));
        let longer = format!("[{}](https://example.invalid)", "字".repeat(79));
        assert_eq!(
            result_excerpt(&longer),
            Some(format!("{}…", "字".repeat(75)))
        );
        assert_eq!(result_excerpt("**一**\n`二`"), None);
        let code = format!("## 记录\n\n```sh\n**literal**\n```\n{}", "尾".repeat(80));
        assert!(
            result_excerpt(&code)
                .unwrap()
                .starts_with("记录 **literal** 尾")
        );
        assert_eq!(result_excerpt(&"字".repeat(78)), None);
    }

    #[test]
    fn execution_times_show_seconds_subsecond_duration_and_day_boundaries() {
        let t: DateTime<Utc> = "2026-12-21T15:59:59Z".parse().unwrap();
        let end = t + TimeDelta::seconds(2);
        let zone = chrono_tz::Asia::Shanghai;
        assert_eq!(
            interval(t, Some(end), zone, true),
            "12/21 23:59:59–12/22 00:00:01"
        );
        assert_eq!(
            interval(t, Some(end), zone, false),
            "12/21 23:59–12/22 00:00"
        );
        assert_eq!(duration(TimeDelta::milliseconds(42)), "42 毫秒");
        assert_eq!(
            interval(t, Some(t + TimeDelta::milliseconds(42)), zone, true),
            "12/21 23:59:59.000–23:59:59.042"
        );
    }
}
