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
    minutes(elapsed.num_minutes())
}

// Always use the immutable recorded plan, not the current calendar block.
fn interval(start: DateTime<Utc>, end: Option<DateTime<Utc>>, zone: Tz, actual: bool) -> String {
    let at = start.with_timezone(&zone);
    let clock = if !actual {
        "%R"
    } else if end.is_some_and(|t| t - start < TimeDelta::seconds(1)) {
        "%T%.3f"
    } else {
        "%T"
    };
    let Some(end) = end else {
        return format!("{} {} 起", at.format("%m/%d"), at.format(clock));
    };
    let until = end.with_timezone(&zone);
    let tail = if until.date_naive() == at.date_naive() {
        until.format(clock).to_string()
    } else {
        format!("{} {}", until.format("%m/%d"), until.format(clock))
    };
    format!("{} {}–{}", at.format("%m/%d"), at.format(clock), tail)
}

fn line(label: &'static str, value: impl Into<String>) -> Div {
    row()
        .flex_none()
        .items_start()
        .min_h(px(22.))
        .gap_1()
        .child(caption(label).flex_none().w(px(48.)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .text_size(px(13.))
                .child(value.into()),
        )
}

fn phase(status: RunStatus) -> Div {
    let tone = match status {
        RunStatus::Running | RunStatus::PendingReview => colors().blue,
        RunStatus::Approved => colors().mint,
        RunStatus::Stopped | RunStatus::Returned => colors().amber,
        RunStatus::Failed => colors().red,
    };
    chip(team::status(status), rgb(tone))
}

fn recorder(user: Id, app: &Workbench) -> String {
    let desk = &app.shown;
    if user == desk.user_id() {
        format!("我（{}）", desk.user_name())
    } else {
        app.members.label(desk, &Performer::Member(user))
    }
}

fn record(run: &Run, n: usize, app: &Workbench, cx: &mut Context<Workbench>) -> Div {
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
        card = card.child(line(
            if matches!(run.status, RunStatus::Stopped | RunStatus::Failed) {
                "原因"
            } else {
                "结果"
            },
            if run.result.chars().count() > 78 {
                format!(
                    "{}…",
                    run.result
                        .chars()
                        .take(75)
                        .collect::<String>()
                        .replace('\n', " ")
                )
            } else {
                run.result.clone()
            },
        ));
        if run.result.chars().count() > 78 {
            let id = run.id;
            card = card.child(
                control(format!("read-{id}"))
                    .text_color(rgb(colors().blue))
                    .child("阅读全文")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.team_panel.reading = Some(id);
                        w.focus(&app.focus, cx);
                        cx.notify();
                    })),
            );
        }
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
        card = card.child(line("意见", run.feedback.clone()));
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
        let editable = self.team_writable();
        let draft = self
            .team_panel
            .editor
            .as_ref()
            .filter(|edit| edit.item == item && edit.seen.same_scope(&self.shown));
        let mut heading = row().flex_none().min_h(px(30.)).child(
            caption("执行与复核")
                .font_weight(FontWeight::SEMIBOLD)
                .flex_1()
                .text_color(rgb(colors().text)),
        );
        let mut body = column()
            .flex_none()
            .mb_3()
            .px_3()
            .py_2()
            .rounded_xl()
            .border_1()
            .border_color(rgb(colors().rule))
            .bg(rgb(colors().bg))
            .gap_1();
        if editable && may_assign(r, &self.shown) && draft.is_none() {
            let name = if a.executor.is_none() {
                "指派"
            } else {
                "改派"
            };
            heading = heading.child(self.team_button(name, Command::Assign, false, cx));
        }
        body = body.child(heading);
        if let Some(edit) = draft.filter(|edit| matches!(edit.draft, Draft::Assign(_))) {
            return body.child(self.execution_editor(edit, r.item.rev, cx));
        }
        if a.executor.is_some() {
            body = body.child(self.role_line("执行者", a.executor.as_slice(), e.assigned_by));
        } else {
            body = body.child(line("执行者", "未指派"));
        }
        if a.reviewer.is_some() {
            body = body.child(self.role_line("复核人", a.reviewer.as_slice(), e.assigned_by));
        } else if a.executor.is_some() || current_run(e).is_some() {
            body = body.child(line("复核人", "由指派者核对"));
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
            body = body.child(caption("请从上方「归属」进入原范围，再指派、执行或复核。"));
        } else if !self.shown.can_write_work() {
            body = body.child(caption("当前范围只读。"));
        }
        // Keep the focused form and its confirmation together. A lengthy result
        // or expanded history should not push the confirmation below the fold.
        if let Some(edit) = draft {
            body = body.child(self.execution_editor(edit, r.item.rev, cx));
        }
        if let Some(run) = e.runs.last() {
            body = body.child(record(run, e.runs.len(), self, cx));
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
                        colors().blue,
                    ))
                    .child(
                        caption(if open {
                            "收起历史".to_string()
                        } else {
                            format!("更早的执行 · {} 次", e.runs.len() - 1)
                        })
                        .text_color(rgb(colors().blue)),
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
                    body = body.child(record(run, i + 1, self, cx));
                }
            }
        }
        body
    }

    fn execution_actions(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        let e = &r.item.execution;
        let actions = row().gap_1().flex_wrap().mt_1();
        let me = self.shown.user_id();
        if let Some(run) = current_run(e) {
            let command = |outcome| Command::Record(outcome, run.id);
            if run.status == RunStatus::PendingReview {
                if !self.may_record(e, run, Outcome::Approve) {
                    return caption(
                        if matches!(e.assignment.reviewer, Some(Performer::Member(_))) {
                            "等待指定账号复核。"
                        } else {
                            "等待指派者复核。"
                        },
                    );
                }
                let delegated = matches!(
                    e.assignment.reviewer,
                    Some(Performer::Person(_) | Performer::Agent(_))
                );
                return actions
                    .child(self.team_button(
                        if delegated { "登记通过" } else { "通过" },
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
            if !self.may_record(e, run, Outcome::Failure) {
                return caption("请由启动账号结束本次执行。");
            }
            if run.started_by != me {
                return actions
                    .child(caption("启动账号已失去权限，库主可登记中止。"))
                    .child(self.team_button("记录中止", command(Outcome::Failure), false, cx));
            }
            // A profile may disappear while its process is still running.
            // The recorded local run governs stop and recovery, never launch.
            #[cfg(target_os = "linux")]
            if matches!(&run.executor, Performer::Agent(program) if program != "local" && !builtin(program))
                && !self.background.untracked(run.id)
            {
                return self.background_controls(r.item.id, run.id, cx);
            }
            if matches!(run.executor, Performer::Agent(_)) {
                return actions
                    .child(self.team_button("记录中止", command(Outcome::Failure), false, cx))
                    .child(caption("仅在 Agent 已中断时使用。"));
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
            return div();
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
                            .text_color(rgb(colors().blue))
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
                        .text_color(rgb(colors().blue))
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
