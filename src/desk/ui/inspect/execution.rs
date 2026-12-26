//! Work execution stays on the selected item, regardless of which scope collected it.
//! Every write is dispatched through the same window request path as the schedule.
mod assign;
mod history;
use super::*;
use crate::desk::team;
use assign::Roles;
use chrono::Utc;
use gpui_kit::component::input::Textarea;
use mcbtodo_client::desk::{
    Assignment, Execution, Performer, Run, RunStatus, RunUpdate, environment::new_id,
};

#[derive(Default)]
pub(in crate::desk) struct TeamPanel {
    editor: Option<Editor>,
    pub(in crate::desk::ui) history: Option<Id>,
    pub(in crate::desk) reading: Option<(Id, Id)>,
    selected: Option<(Id, Id)>,
}

impl TeamPanel {
    pub(in crate::desk) fn select_run(&mut self, item: Id, run: Option<Id>) {
        self.selected = run.map(|id| (item, id));
        self.reading = None;
        self.history = None;
    }

    pub(in crate::desk) fn selected_run(&self, desk: &Desk) -> Option<Id> {
        self.selected
            .filter(|(item, _)| Some(*item) == desk.focus)
            .map(|(_, run)| run)
    }

    /// Presentation hint from the current assignment. The service checks roles
    /// again on the submitted revision. Names and old snapshots grant nothing.
    pub(in crate::desk::ui) fn reviewer(e: &Execution) -> Option<Id> {
        e.assigned_by.map(|issuer| match e.assignment.reviewer {
            Some(Performer::Member(id)) => id,
            _ => issuer,
        })
    }

    pub(in crate::desk::ui) fn my_review(row: &Row, user: Id, home: Id, write: bool) -> bool {
        let e = &row.item.execution;
        write
            && !row.item.inbox
            && row.item.home == home
            && e.runs
                .last()
                .is_some_and(|r| r.status == RunStatus::PendingReview)
            && Self::reviewer(e) == Some(user)
    }

    pub(in crate::desk) fn has_record_draft(&self, cx: &App) -> bool {
        self.editor.as_ref().is_some_and(|e| match &e.draft {
            Draft::Record(_, _, text) => {
                let state = text.read(cx);
                !state.value().is_empty() || state.is_composing()
            }
            Draft::Assign(_) => true,
        })
    }

    pub(in crate::desk::ui) fn review_update(
        item: Id,
        run: Id,
        approve: bool,
        value: &str,
    ) -> Result<RunUpdate, &'static str> {
        let outcome = if approve {
            Outcome::Approve
        } else {
            Outcome::Return
        };
        outcome.update(item, run, value)
    }

    pub(in crate::desk) fn editing(&self) -> bool {
        self.editor.is_some()
    }
    pub(in crate::desk) fn draft_scope(&self) -> Option<Id> {
        self.editor.as_ref().map(|edit| edit.scope)
    }
    pub(in crate::desk) fn clear_editor(&mut self) {
        self.editor = None;
    }
}

struct Editor {
    token: Id,
    scope: Id,
    item: Id,
    rev: u64,
    seen: Observation,
    draft: Draft,
    discarding: bool,
}

enum Draft {
    Assign(Box<Roles>),
    Record(Outcome, Id, Entity<TextareaState>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Deliver,
    Success,
    Failure,
    Stop,
    Approve,
    Return,
}

impl Outcome {
    fn review(self) -> bool {
        matches!(self, Self::Approve | Self::Return)
    }

    fn labels(self) -> (&'static str, &'static str) {
        match self {
            Self::Deliver => ("核对后的共享成果", "确认共享摘要"),
            Self::Success => ("执行结果", "结束并送审"),
            Self::Failure => ("失败原因", "记录失败"),
            Self::Stop => ("中止说明", "登记中止"),
            Self::Approve => ("复核意见（可选）", "确认通过"),
            Self::Return => ("退回原因", "确认退回"),
        }
    }

    fn update(self, item: Id, run: Id, value: &str) -> Result<RunUpdate, &'static str> {
        let text = value.trim();
        if text.contains('\0') {
            return Err("请移除空字符。");
        }
        if self.review() {
            if self == Self::Return && text.is_empty() {
                return Err("请填写退回原因。");
            }
            if text.len() > 4096 {
                return Err("复核意见最多 4096 字节。");
            }
            Ok(RunUpdate::Review {
                item,
                run,
                approve: self == Self::Approve,
                feedback: text.into(),
            })
        } else {
            if text.is_empty() || text.len() > 8192 {
                return Err("请填写结果或失败原因，最多 8192 字节。");
            }
            if self == Self::Deliver {
                return Ok(RunUpdate::Deliver {
                    item,
                    run,
                    result: text.into(),
                });
            }
            if self == Self::Stop {
                return Ok(RunUpdate::Stop {
                    item,
                    run,
                    at: Utc::now(),
                    reason: text.into(),
                });
            }
            Ok(RunUpdate::Finish {
                item,
                run,
                at: Utc::now(),
                success: self == Self::Success,
                result: text.into(),
            })
        }
    }
}

#[derive(Clone, Copy)]
enum Command {
    Assign,
    Start,
    Record(Outcome, Id),
    Save(Id),
    Recheck(Id),
    Cancel(Id),
}

fn responsible(actor: Option<&Performer>, by: Option<Id>, user: Id) -> bool {
    by.is_some_and(|by| match actor {
        Some(Performer::Member(id)) => *id == user,
        _ => by == user,
    })
}

fn may_assign(r: &Row, desk: &Desk) -> bool {
    let execution = &r.item.execution;
    let pending = current_run(execution);
    (desk.is_owner() || execution.assigned_by.is_none_or(|id| id == desk.user_id()))
        && pending.is_none_or(|run| run.status != RunStatus::Running)
        && (r.item.status.is_active() || pending.is_some())
}

fn current_run(execution: &Execution) -> Option<&Run> {
    execution
        .runs
        .last()
        .filter(|r| matches!(r.status, RunStatus::Running | RunStatus::PendingReview))
}

fn builtin(name: &str) -> bool {
    name == team::DEPENDENCIES || name == team::SCHEDULE
}

fn start(item: Id, execution: &Execution, user: Id) -> Result<Source, &'static str> {
    if current_run(execution).is_some() {
        return Err("请先结束或复核上一次执行。");
    }
    let executor = execution
        .assignment
        .executor
        .as_ref()
        .ok_or("请先指派执行者。")?;
    if !responsible(Some(executor), execution.assigned_by, user) {
        return Err("请由执行账号或相应的指派者开始。");
    }
    match executor {
        Performer::Agent(name) if builtin(name) => Ok(Source::Agents(vec![item])),
        Performer::Agent(_) => Err("请在会话中附上这项工作，再点「发送并计时」。"),
        _ => Ok(Source::Runs(vec![RunUpdate::Start {
            item,
            run: new_id(),
            executor: executor.clone(),
            at: Utc::now(),
        }])),
    }
}

fn owner_may_end(
    owner: bool,
    starter: Id,
    members: Option<&[mcbtodo_client::desk::ScopeMember]>,
    outcome: Outcome,
) -> bool {
    owner
        && matches!(outcome, Outcome::Failure | Outcome::Stop)
        && members.is_some_and(|rows| !rows.iter().any(|m| m.id == starter && m.can_execute))
}

impl Workbench {
    fn may_record(&self, row: &Row, run: &Run, outcome: Outcome) -> bool {
        let user = self.shown.user_id();
        if row
            .item
            .execution
            .runs
            .last()
            .is_none_or(|last| last.id != run.id)
        {
            return false;
        }
        if outcome == Outcome::Deliver {
            return row.item.home == self.shown.scope
                && !row.item.inbox
                && self.shown.can_write_work()
                && run.can_deliver(user);
        }
        match run.status {
            RunStatus::PendingReview => {
                outcome.review()
                    && TeamPanel::my_review(
                        row,
                        user,
                        self.shown.scope,
                        self.shown.can_write_work(),
                    )
            }
            RunStatus::Running if !outcome.review() && run.started_by == user => {
                #[cfg(target_os = "linux")]
                if matches!(&run.executor,Performer::Agent(p) if p!="local" && !builtin(p)) {
                    return matches!(outcome, Outcome::Failure | Outcome::Stop)
                        && self.background.untracked(&self.shown, row.item.id, run.id);
                }
                matches!(outcome, Outcome::Failure | Outcome::Stop)
                    || !matches!(run.executor, Performer::Agent(_))
            }
            RunStatus::Running => owner_may_end(
                self.shown.is_owner(),
                run.started_by,
                self.members.rows(&self.shown),
                outcome,
            ),
            _ => false,
        }
    }

    pub(in crate::desk::ui) fn team_writable(&self) -> bool {
        self.can_write()
            && self
                .selected()
                .is_some_and(|r| r.item.home == self.shown.scope && !r.item.inbox)
            && self.shown.can_write_work()
            && !self.shown.confirm
            && !self.read_denied
            && self.offline.is_none()
            && self.form.is_none()
            && !self.nav.multi
            && self.nav.shift.is_none()
            && !self.room.editing()
            && (self.page == Page::Board || self.page == Page::Scopes && self.room.is_journal())
    }

    fn team_button(
        &self,
        title: &'static str,
        command: Command,
        accent: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let seen = Observation::capture(&self.shown);
        let id = self.shown.focus;
        let b = if accent {
            primary_button(format!("execution-{title}"), title)
        } else {
            control(format!("execution-{title}"))
                .child(title)
                .text_color(rgb(colors().accent))
        };
        b.text_size(px(13.)).h(px(30.)).on_click(cx.listener(
            move |app, event: &gpui_kit::ClickEvent, w, cx| {
                if event.click_count() > 1 || id != app.shown.focus {
                    return;
                }
                if seen != Observation::capture(&app.shown) {
                    app.error = Some("工作区已更新，请核对后再操作。".into());
                } else if let Err(message) = app.team_command(command, w, cx) {
                    app.error = Some(message.into());
                }
                cx.notify();
            },
        ))
    }

    pub(in crate::desk::ui) fn open_delivery(
        &mut self,
        item: Id,
        run: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown.focus == Some(item)
            && self.team_panel.selected_run(&self.shown) == Some(run)
            && !self.team_panel.editing()
            && let Err(message) = self.team_command(Command::Record(Outcome::Deliver, run), w, cx)
        {
            self.error = Some(message.into());
        }
        cx.notify();
    }

    fn team_command(
        &mut self,
        command: Command,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        let row = self.selected().ok_or("请先选择工作。")?;
        let item = row.item.id;
        let rev = row.item.rev;
        let execution = &row.item.execution;
        let ready = row.ready;
        let seen = Observation::capture(&self.shown);
        let editor = self
            .team_panel
            .editor
            .as_ref()
            .filter(|edit| edit.item == item && edit.seen.same_scope(&self.shown));
        if let Command::Cancel(token) = command {
            if !self.sending && editor.is_some_and(|edit| edit.token == token) {
                self.team_panel.clear_editor();
                self.error = None;
                w.focus(&self.focus, cx);
            }
            return Ok(());
        }
        // The editor belongs to its original item even when the user has
        // highlighted another row. Stale controls must never replace it.
        if self.team_panel.editing() && !matches!(command, Command::Save(_) | Command::Recheck(_)) {
            return Err("请先返回原工作，保存或取消执行编辑。");
        }
        if let Some(id) = self.team_panel.selected_run(&self.shown)
            && execution.runs.last().is_none_or(|r| r.id != id)
        {
            return Err("这是历史执行，请先返回最新执行。");
        }
        if !self.team_writable() {
            return Err("当前无法写入，请核对权限和连接。");
        }
        let draft = match command {
            Command::Cancel(_) => unreachable!(),
            Command::Save(token) | Command::Recheck(token) => {
                let edit = editor
                    .filter(|edit| edit.token == token)
                    .ok_or("请重新打开执行记录。")?;
                if edit.rev != rev {
                    return Err("此工作已变化，请复制输入后重新打开。");
                }
                if matches!(command, Command::Recheck(_)) {
                    if let Some(edit) = self.team_panel.editor.as_mut() {
                        edit.seen = seen;
                    }
                    self.error = None;
                    return Ok(());
                }
                if edit.seen != seen
                    && matches!(
                        edit.draft,
                        Draft::Assign(_) | Draft::Record(Outcome::Deliver, ..)
                    )
                {
                    return Err("工作区已更新，请先重新核对。");
                }
                let source = match &edit.draft {
                    Draft::Assign(roles) => {
                        if !may_assign(row, &self.shown) {
                            return Err("当前无法改派，请重新核对执行状态和指派权限。");
                        }
                        Source::Assign(item, roles.value(&execution.assignment, self, cx)?)
                    }
                    Draft::Record(action, run, field) => {
                        if field.read(cx).is_composing() {
                            return Err("请先完成输入，再提交记录。");
                        }
                        if !current_run(execution)
                            .is_some_and(|r| r.id == *run && self.may_record(row, r, *action))
                        {
                            return Err("不能代替其他账号记录，请核对执行状态和权限。");
                        }
                        let value = field.read(cx).value();
                        Source::Runs(vec![action.update(item, *run, &value)?])
                    }
                };
                w.focus(&self.focus, cx);
                self.submit(source, w, cx);
                return Ok(());
            }
            Command::Start => {
                if !ready {
                    return Err("请先完成前置工作。");
                }
                #[cfg(target_os = "linux")]
                if team::can_background(row, self) {
                    self.request_background(vec![item], w, cx);
                    return Ok(());
                }
                let source = start(item, execution, self.shown.user_id())?;
                self.submit(source, w, cx);
                return Ok(());
            }
            Command::Assign if may_assign(row, &self.shown) => {
                Draft::Assign(Box::new(Roles::new(execution, &self.shown, w, cx)))
            }
            Command::Assign => return Err("请由指派者或库主在执行结束后修改分工。"),
            Command::Record(action, id) => {
                let run = current_run(execution)
                    .filter(|r| {
                        r.id == id
                            && (r.status == RunStatus::PendingReview)
                                == (action.review() || action == Outcome::Deliver)
                    })
                    .ok_or("执行状态已变化，请重新核对。")?;
                if !self.may_record(row, run, action) {
                    return Err("不能代替其他账号记录，请核对执行状态和权限。");
                }
                let field = cx.new(|cx| {
                    TextareaState::new(w, cx)
                        .rows(3)
                        .placeholder(if action.review() {
                            "填写复核意见或退回原因"
                        } else {
                            action.labels().0
                        })
                });
                cx.observe(&field, |_, _, cx| cx.notify()).detach();
                field.update(cx, |s, cx| s.focus(w, cx));
                Draft::Record(action, id, field)
            }
        };
        self.error = None;
        self.team_panel.editor = Some(Editor {
            token: new_id(),
            discarding: false,
            scope: self.shown.scope,
            item,
            rev,
            seen,
            draft,
        });
        Ok(())
    }

    fn detached_edit(&self) -> Option<&Editor> {
        let edit = self.team_panel.editor.as_ref()?;
        (!self.sending
            && !self.lost_access()
            && edit.seen.same_scope(&self.shown)
            && !self.shown.view.rows.iter().any(|r| r.item.id == edit.item))
        .then_some(edit)
    }

    /// Keep a way out even if the edited item was the last work in the scope.
    pub(in crate::desk::ui) fn detached_editor_actions(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let edit = self.detached_edit()?;
        let token = edit.token;
        let discarding = edit.discarding;
        let mut actions = row()
            .flex_none()
            .min_h(px(46.))
            .px(px(49.))
            .border_t_1()
            .border_color(rgb(colors().border))
            .child(
                caption(if discarding {
                    "放弃后无法恢复"
                } else {
                    "原工作已移出，执行编辑未保存"
                })
                .text_color(rgb(colors().amber))
                .flex_1()
                .min_w_0()
                .whitespace_normal(),
            );
        if discarding {
            actions = actions.child(button("keep-detached", "保留").on_click(cx.listener(
                move |app, _, _, cx| {
                    if let Some(edit) = app.team_panel.editor.as_mut().filter(|e| e.token == token)
                    {
                        edit.discarding = false;
                        cx.notify();
                    }
                },
            )));
        } else {
            actions = actions.child(button("copy-detached", "复制输入").on_click(cx.listener(
                move |app, _, _, cx| {
                    let Some(edit) = app.detached_edit().filter(|e| e.token == token) else {
                        return;
                    };
                    let text = match &edit.draft {
                        Draft::Record(_, _, entry) => entry.read(cx).value().to_string(),
                        Draft::Assign(roles) => roles.unsent_text(cx),
                    };
                    if text.is_empty() {
                        app.notice = Some("没有新输入的文字。".into());
                    } else {
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                        app.notice = Some("已复制输入的文字。".into());
                    }
                    cx.notify();
                },
            )));
        }
        Some(
            actions.child(
                button(
                    "discard-detached",
                    if discarding {
                        "确认放弃"
                    } else {
                        "放弃编辑"
                    },
                )
                .text_color(rgb(colors().red))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app
                        .detached_edit()
                        .is_some_and(|e| e.token == token && e.discarding == discarding)
                    {
                        if discarding {
                            app.team_panel.clear_editor();
                            w.focus(&app.focus, cx);
                        } else if let Some(edit) = app.team_panel.editor.as_mut() {
                            edit.discarding = true;
                        }
                        cx.notify();
                    }
                })),
            ),
        )
    }

    fn execution_editor(&self, edit: &Editor, rev: u64, cx: &mut Context<Self>) -> Div {
        let (mut body, save) = match &edit.draft {
            Draft::Assign(roles) if roles.picking() => {
                return self.roles_editor(roles, edit.token, cx);
            }
            Draft::Assign(roles) => (
                self.roles_editor(roles, edit.token, cx),
                if roles.unassign {
                    "确认取消指派"
                } else {
                    "保存指派"
                },
            ),
            Draft::Record(action, _, field) => {
                let (title, save) = action.labels();
                let mut text = column().gap_1();
                if action.review() {
                    let token = edit.token;
                    let mut modes = row().gap_1();
                    for (target, label) in [(Outcome::Approve, "通过"), (Outcome::Return, "退回")]
                    {
                        modes = modes.child(
                            control(format!("review-{label}"))
                                .flex_1()
                                .h(px(28.))
                                .bg(rgb(if *action == target {
                                    colors().select
                                } else {
                                    colors().card
                                }))
                                .text_color(rgb(if *action == target {
                                    colors().accent
                                } else {
                                    colors().subtle
                                }))
                                .child(label)
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if !app.sending
                                        && let Some(edit) = &mut app.team_panel.editor
                                        && edit.token == token
                                        && let Draft::Record(previous, _, _) = &mut edit.draft
                                        && previous.review()
                                    {
                                        *previous = target;
                                        app.error = None;
                                        cx.notify();
                                    }
                                })),
                        );
                    }
                    if let Some(r) = self.shown.view.rows.iter().find(|r| r.item.id == edit.item) {
                        if *action == Outcome::Return {
                            text = text.child(
                                caption(crate::desk::ui::weekly::consequences(
                                    &self.shown.view.rows,
                                    r,
                                    true,
                                ))
                                .line_height(px(20.))
                                .text_color(rgb(colors().amber)),
                            );
                        } else if r.item.execution.runs.last().is_some_and(|run| {
                            run.agent_delivery
                                == Some(mcbtodo_client::desk::AgentDelivery::ReceiptOnly)
                        }) {
                            text = text.child(
                                caption("仅有收件回执，尚未共享成果。通过后将不能补交。")
                                    .text_color(rgb(colors().amber)),
                            );
                        }
                    }
                    text = text.child(modes);
                }
                let limit = if action.review() { 4096 } else { 8192 };
                let used = field.read(cx).value().trim().len();
                let text = text
                    .child(row().justify_between().child(caption(title)).child(
                        caption(format!("{used} / {limit} 字节")).text_color(rgb(
                            if used > limit {
                                colors().red
                            } else {
                                colors().muted
                            },
                        )),
                    ))
                    .child(
                        Textarea::new(field)
                            .bg(gpui_kit::rgb(crate::appearance::colors().field))
                            .aria_label(title)
                            .h(px(88.))
                            .disabled(self.sending),
                    );
                let hint = if action.review() {
                    "仅复核本次执行，工作完成状态保持不变。"
                } else if *action == Outcome::Deliver {
                    "只共享上框文字，所有能读此工作的成员可见。请核对并移除隐私。提交一次后不可改写，保留原计时，仍需复核。"
                } else if *action == Outcome::Stop {
                    "仅在已核实中止或未派发时登记。以确认时刻为结束，不会停止外部程序。"
                } else if *action == Outcome::Failure {
                    "登记失败会结束这次执行，不能停止正在运行的程序。"
                } else {
                    "提交时记录实际结束时间。成功后仍需复核。"
                };
                (text.child(caption(hint)), save)
            }
        };
        let mut buttons = row().justify_end().gap_1().child(self.team_button(
            "取消",
            Command::Cancel(edit.token),
            false,
            cx,
        ));
        if edit.rev != rev {
            body = body.child(
                caption("工作已变化，请复制输入后重新打开。").text_color(rgb(colors().amber)),
            );
        } else if self.team_writable() {
            // A record edit is still tied to this item revision, run, actor
            // and scope. Do not interrupt typing for unrelated writes.
            let (title, action) = if matches!(edit.draft, Draft::Record(outcome, ..) if outcome != Outcome::Deliver)
                || edit.seen == Observation::capture(&self.shown)
            {
                (save, Command::Save(edit.token))
            } else {
                body = body.child(caption("工作区已更新，输入已保留。"));
                ("重新核对", Command::Recheck(edit.token))
            };
            buttons = buttons.child(self.team_button(title, action, true, cx));
        }
        body.child(buttons.mt_2())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_verified_loss_of_effective_write_can_enable_owner_intervention() {
        let starter = Id::new_v4();
        let mut member = mcbtodo_client::desk::ScopeMember {
            id: starter,
            name: "同名账号".into(),
            owner: false,
            can_execute: true,
            can_review: true,
        };
        for action in [Outcome::Failure, Outcome::Stop] {
            assert!(!owner_may_end(true, starter, None, action));
            assert!(!owner_may_end(false, starter, Some(&[]), action));
            assert!(!owner_may_end(
                true,
                starter,
                Some(std::slice::from_ref(&member)),
                action
            ));
            assert!(owner_may_end(true, starter, Some(&[]), action));
        }
        member.can_execute = false;
        assert!(owner_may_end(true, starter, Some(&[member]), Outcome::Stop));
        assert!(!owner_may_end(true, starter, Some(&[]), Outcome::Success));
    }

    #[test]
    fn a_members_self_assignment_does_not_switch_to_the_viewer() {
        let work = Id::from_u128(1);
        let member = Id::from_u128(2);
        let viewer = Id::from_u128(3);
        let mut execution = Execution::default();
        assert!(start(work, &execution, member).is_err());
        execution.assignment.executor = Some(Performer::Me);
        execution.assigned_by = Some(member);
        assert!(start(work, &execution, viewer).is_err());
        assert_eq!(
            team::actor(&Performer::Me, Some(member), viewer),
            Performer::Member(member)
        );
        assert!(matches!(
            start(work, &execution, member),
            Ok(Source::Runs(_))
        ));
        let other = Performer::Person("林清".into());
        execution.assignment.executor = Some(other.clone());
        assert!(start(work, &execution, viewer).is_err());
        let Ok(Source::Runs(updates)) = start(work, &execution, member) else {
            panic!("expected manual start")
        };
        assert!(
            matches!(updates.as_slice(), [RunUpdate::Start{ item, executor, .. }] if *item == work && executor == &other)
        );
    }

    #[test]
    fn only_the_named_account_can_act_and_labels_stay_with_the_issuer() {
        let owner = Id::from_u128(1);
        let member = Id::from_u128(2);
        let actor = Performer::Member(member);
        let mut e = Execution {
            assigned_by: Some(owner),
            ..Execution::default()
        };
        e.assignment.executor = Some(actor.clone());
        let item = Id::from_u128(5);
        assert!(start(item, &e, owner).is_err());
        assert!(
            matches!(start(item,&e,member),Ok(Source::Runs(updates)) if matches!(updates.as_slice(),[RunUpdate::Start{executor,..}] if *executor==actor))
        );
        assert_eq!(team::actor(&actor, Some(owner), member), Performer::Me);
        for role in [
            None,
            Some(Performer::Me),
            Some(Performer::Person("林清".into())),
            Some(Performer::Agent("codex".into())),
        ] {
            assert!(!responsible(role.as_ref(), Some(owner), member));
            assert!(responsible(role.as_ref(), Some(owner), owner));
        }
    }

    #[test]
    fn only_builtin_assignments_start_without_a_chat_send() {
        let work = Id::from_u128(7);
        let user = Id::from_u128(11);
        let mut execution = Execution {
            assigned_by: Some(user),
            ..Execution::default()
        };
        for name in [team::DEPENDENCIES, team::SCHEDULE] {
            execution.assignment.executor = Some(Performer::Agent(name.into()));
            assert!(
                matches!(start(work,&execution,user), Ok(Source::Agents(items)) if items == [work])
            );
        }
        for name in ["local", "codex", "opencode", "another provider"] {
            execution.assignment.executor = Some(Performer::Agent(name.into()));
            assert!(start(work, &execution, user).is_err());
        }
    }

    #[test]
    fn finish_and_review_validate_text_and_keep_the_selected_run() {
        let item = Id::from_u128(91);
        let run = Id::from_u128(92);
        for status in [Outcome::Success, Outcome::Failure] {
            assert!(status.update(item, run, "   ").is_err());
            assert!(status.update(item, run, &"字".repeat(2731)).is_err());
            assert!(
                matches!(status.update(item,run," 核对时段 "),Ok(RunUpdate::Finish{item:i,run:r,success, result,..})
                if item == i && run == r && success == (status==Outcome::Success) && result == "核对时段")
            );
        }
        assert!(Outcome::Deliver.update(item, run, "  ").is_err());
        assert!(
            Outcome::Deliver
                .update(item, run, &"x".repeat(8193))
                .is_err()
        );
        assert!(matches!(Outcome::Deliver.update(item, run," 核对的摘要 "),
            Ok(RunUpdate::Deliver {item:i,run:r,result})
                if (i,r) == (item,run) && result == "核对的摘要"));
        assert!(Outcome::Stop.update(item, run, "  ").is_err());
        assert!(
            matches!(Outcome::Stop.update(item,run,"确认未派发"),Ok(RunUpdate::Stop {item:i,run:r,reason,..}) if i==item&&r==run&&reason=="确认未派发")
        );
        assert!(Outcome::Return.update(item, run, " ").is_err());
        assert!(
            Outcome::Approve
                .update(item, run, &"a".repeat(4097))
                .is_err()
        );
        assert!(matches!(
            Outcome::Approve.update(item, run, ""),
            Ok(RunUpdate::Review { approve: true, .. })
        ));
        assert!(
            matches!(Outcome::Return.update(item,run,"请补充依据"),Ok(RunUpdate::Review{item:i,run:r,approve:false,feedback}) if i==item && r==run && feedback=="请补充依据")
        );
    }
}
