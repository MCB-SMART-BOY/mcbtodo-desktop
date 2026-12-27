//! Compare only differences returned by the resident. Scope-local list
//! positions can move during refresh, so clicks bind to identities.
use super::*;
use crate::plan_feedback::{conflict_label, conflict_row, issue_index, issue_label};
use gpui_kit::prelude::FluentBuilder as _;
mod comparison;
use chrome::control;
use mcbtodo_client::model::planning::{DayPlan, PlanRow, PlanSummary};

// Only a previously applied plan reverses its diff.
fn review(status: PlanStatus, replay: Option<bool>) -> (&'static str, &'static str) {
    match (status, replay) {
        (PlanStatus::Applied, _) => ("撤回预览", "确认撤回"),
        (_, Some(true)) => ("重做预览", "确认重做"),
        (_, Some(false)) => ("撤销预览", "确认撤销"),
        _ => ("采纳预览", "确认采纳"),
    }
}

pub(super) fn review_labels(desk: &Desk) -> (&'static str, String) {
    let (heading, label) = review(
        desk.plan.as_ref().map_or(PlanStatus::Draft, |p| p.status),
        desk.pending_redo(),
    );
    (heading, label.to_owned())
}

fn value(label: &str, edit: &Edit) -> String {
    if let Edit::Dependency { .. } = edit
        && let Some(dep) = label.strip_prefix("requires ")
    {
        return format!("等待「{dep}」");
    }
    if label == "—" {
        match edit {
            Edit::Schedule { .. } | Edit::Unschedule { .. } => return "未安排".into(),
            Edit::Due { .. } => return "无截止日".into(),
            Edit::Dependency { .. } => return "无此依赖".into(),
            Edit::Create { .. } => return "尚未创建".into(),
            _ => {}
        }
    }
    label.to_owned()
}

fn operation(edit: &Edit, reverse: bool) -> &'static str {
    if reverse {
        match edit {
            Edit::Create { .. } => return "移除工作",
            Edit::Schedule { replace: None, .. } => return "取消时段",
            Edit::Unschedule { .. } => return "恢复时段",
            Edit::Dependency { add: true, .. } => return "解除前置",
            Edit::Dependency { add: false, .. } => return "添加前置",
            _ => {}
        }
    }
    action_label(edit)
}

fn review_values(row: &PlanRow, reverse: bool) -> (String, String) {
    let (before, after) = changes(row, reverse);
    let to = if reverse && row.selected && matches!(row.edit, Edit::Create { .. }) {
        "移除本批新建的工作".into()
    } else {
        value(after, &row.edit)
    };
    (value(before, &row.edit), to)
}

fn change_index(plan: &DayPlan, current: Option<(Id, usize, Id)>, confirm: bool) -> Option<usize> {
    if let Some((plan_id, i, work_id)) = current
        && plan.id == plan_id
        && plan
            .rows
            .get(i)
            .is_some_and(|r| r.id == work_id && (!confirm || r.selected))
    {
        return Some(i);
    }
    plan.rows
        .iter()
        .position(|r| r.selected)
        .or_else(|| (!confirm && !plan.rows.is_empty()).then_some(0))
}

fn editable_field(edit: &Edit) -> Option<&'static str> {
    match edit {
        Edit::Schedule { .. } => Some("时段"),
        Edit::Due { .. } => Some("截止日期"),
        Edit::Create { .. } | Edit::Rename { .. } => Some("标题"),
        _ => None,
    }
}

fn adjustment(desk: &Desk, edit: &Edit) -> Option<FormValue> {
    Some(match edit {
        Edit::Schedule { start, end, .. } => {
            let Ok(span) = parse_block(start, end, desk.zone) else {
                return Some(FormValue::Time(start.clone(), end.clone()));
            };
            FormValue::schedule(
                desk,
                Some(TimeBlock {
                    start: span.start_utc(),
                    end: span.end_utc(),
                }),
            )
        }
        Edit::Due { date, .. } => FormValue::Due(*date),
        Edit::Create { title, .. } | Edit::Rename { title, .. } => FormValue::Text(title.clone()),
        _ => return None,
    })
}

fn adjacent(plans: &[PlanSummary], id: Option<Id>, offset: isize) -> Option<Id> {
    let Some(id) = id else {
        return plans.first().map(|p| p.id);
    };
    let index = plans.iter().position(|p| p.id == id)?;
    plans.get(index.checked_add_signed(offset)?).map(|p| p.id)
}

fn origin(source: &str) -> String {
    match source {
        "CLI" | "cli" => "命令行".into(),
        "shell" => "会话".into(),
        _ => chat::plan_source(source),
    }
}

fn proposal_label(plan: &DayPlan) -> String {
    let source = origin(&plan.source);
    let mut lines = plan
        .rows
        .iter()
        .filter(|r| r.selected && !r.title.is_empty());
    let Some(first) = lines.next() else {
        return source;
    };
    let more = if lines.any(|r| r.id != first.id) {
        "等"
    } else {
        ""
    };
    format!("{source} · {}{more}", first.title)
}

// Skip the directory and second click only when the pending confirmation
// belongs to an editable schedule, never when replaying history.
fn amendable(p: &DayPlan, i: usize) -> bool {
    p.status == PlanStatus::Draft
        && p.rows
            .get(i)
            .is_some_and(|r| r.selected && matches!(r.edit, Edit::Schedule { .. }))
}

enum Intent {
    Issue(usize, bool),
    Toggle(usize),
    Edit(usize),
    Inspect(Id),
    Preview(usize),
    Submit(DeskAction),
}

fn plan_action(
    desk: &Arc<Desk>,
    label: &str,
    cmd: DeskAction,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    let observed = Observed::new(desk);
    action_button(cmd.label(), label, !matches!(cmd, DeskAction::Cancel)).on_click(
        cx.listener(move |app, _, w, cx| observed.apply(app, Intent::Submit(cmd.clone()), w, cx)),
    )
}

/// An old mouse event must not decide a newer revision or a new selection.
struct Observed {
    // Share the immutable frame across row callbacks. Never clone a whole
    // plan per row or use displayed labels as the approval key.
    seen: Arc<Desk>,
}

impl Observed {
    fn new(desk: &Arc<Desk>) -> Self {
        Self {
            seen: Arc::clone(desk),
        }
    }

    fn current(&self, desk: &Desk, plan: &DayPlan) -> bool {
        let Some(old) = &self.seen.plan else {
            return false;
        };
        Observation::capture(desk) == Observation::capture(&self.seen)
            && desk.confirm == self.seen.confirm
            && desk.pending_redo() == self.seen.pending_redo()
            && old.id == plan.id
            && old.proof == plan.proof
            && old.status == plan.status
            && old.source == plan.source
            && old.basis == plan.basis
            && old.issues == plan.issues
            && old.rows.len() == plan.rows.len()
            && old.rows.iter().zip(&plan.rows).all(|(before, now)| {
                before.id == now.id && before.selected == now.selected && before.edit == now.edit
            })
    }

    fn apply(
        &self,
        app: &mut Workbench,
        intent: Intent,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        if !app.plan_ready() || app.review_picker || app.page != Page::Review {
            return;
        }
        let Some(plan) = app.shown.plan.as_ref() else {
            return;
        };
        if !self.current(&app.shown, plan) || app.shown.plan_needs_recheck(plan.id) {
            app.error = Some("计划已变化，请重新核对。".into());
            cx.notify();
            return;
        }
        match intent {
            Intent::Submit(DeskAction::Confirm) if !app.shown.can_confirm() => {}
            Intent::Submit(DeskAction::Redo)
                if plan.status != PlanStatus::Undone
                    || self.seen.confirm
                    || !app.shown.can_redo()
                    || !next_redo(&app.shown.history(), plan.id) => {}
            Intent::Submit(cmd) if cmd == DeskAction::Cancel || app.shown.can_decide() => {
                app.submit(Source::Button(cmd), w, cx)
            }
            Intent::Issue(index, heading) => {
                if !self.seen.confirm
                    && plan
                        .issues
                        .iter()
                        .any(|issue| issue_index(issue, plan, false) == Some(index))
                {
                    app.review_scroll
                        .scroll_to_item(index + usize::from(heading));
                    cx.notify();
                }
            }
            Intent::Preview(index) => {
                if let Some(row) = plan
                    .rows
                    .get(index)
                    .filter(|r| !self.seen.confirm || r.selected)
                {
                    app.nav.inspected_change = Some((plan.id, index, row.id));
                    app.review_scroll
                        .set_offset(gpui_kit::point(px(0.), px(0.)));
                    cx.notify();
                }
            }
            Intent::Inspect(id) => {
                if app.shown.confirm && app.panes(f32::from(w.viewport_size().width)).center <= 0. {
                    app.notice = Some("请先按 Esc 退出提交确认，再查看工作。".into());
                    cx.notify();
                } else if app.shown.view.rows.iter().any(|r| r.item.id == id) {
                    app.remember();
                    app.select(id, cx);
                    app.set_mode(Mode::Items, w, cx);
                }
            }
            Intent::Edit(i)
                if self.seen.confirm
                    && self.seen.pending_redo().is_none()
                    && app.shown.can_decide()
                    && amendable(plan, i) =>
            {
                app.submit(
                    Source::Readjust {
                        plan: plan.id,
                        proof: plan.proof.clone(),
                        row: i,
                    },
                    w,
                    cx,
                );
            }
            _ if self.seen.confirm
                || plan.status != PlanStatus::Draft
                || !app.shown.can_decide() => {}
            Intent::Toggle(i) if i < plan.rows.len() => {
                app.submit(Source::Button(DeskAction::Toggle(i)), w, cx)
            }
            Intent::Edit(i) => {
                let Some(row) = plan.rows.get(i) else {
                    return;
                };
                let Some(v) = adjustment(&app.shown, &row.edit) else {
                    return;
                };
                let name = editable_field(&row.edit).unwrap_or("改动");
                // Editing stays in the current comparison. Only an explicit
                // request to inspect the underlying work opens the board.
                if app.shown.view.rows.iter().any(|r| r.item.id == row.id) {
                    app.select(row.id, cx);
                }
                app.edit(
                    &format!("调整第 {} 项的{name}", i + 1),
                    match &v {
                        FormValue::Text(_) => FormKind::SetTitle(i),
                        FormValue::Due(_) => FormKind::SetDue(i),
                        FormValue::Time(..) => FormKind::SetSchedule(i),
                    },
                    &v,
                    w,
                    cx,
                )
            }
            _ => {}
        }
    }
}

impl Workbench {
    pub(in crate::desk) fn resume_adjustment(
        &mut self,
        id: Id,
        proof: &str,
        index: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Review || self.review_picker {
            return;
        }
        if let Some(p) = self.shown.plan.as_ref()
            && p.id == id
            && p.proof == proof
            && !self.shown.confirm
            && self.shown.pending_redo().is_none()
            && self.shown.can_decide()
            && amendable(p, index)
        {
            Observed::new(&self.shown).apply(self, Intent::Edit(index), w, cx);
        } else {
            self.error = Some("计划已变化，未打开旧时段。请核对最新草案。".into());
        }
    }

    fn plan_ready(&self) -> bool {
        self.form.is_none() && !self.sending && self.offline.is_none()
    }

    fn plan_available(&self) -> bool {
        self.page == Page::Review && self.plan_ready()
    }

    fn select_plan(&mut self, scope: Id, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.plan_available()
            && self.shown.scope == scope
            && !self.shown.confirm
            && self.shown.plans.iter().any(|p| p.id == id)
        {
            self.review_picker = false;
            if self.shown.plan.as_ref().is_some_and(|p| p.id == id)
                && !self.shown.plan_needs_recheck(id)
            {
                cx.notify();
            } else {
                self.open_plan(id, w, cx)
            }
        }
    }

    pub(super) fn plan_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if !self.plan_available() || self.review_picker || self.shown.confirm {
            return;
        }
        let desk = &self.shown;
        if matches!(key, "[" | "]") {
            if let Some(id) = adjacent(
                &desk.plans,
                desk.plan.as_ref().map(|p| p.id),
                if key == "[" { -1 } else { 1 },
            ) {
                self.select_plan(desk.scope, id, w, cx);
            }
        } else if let Ok(n @ 1..=9) = key.parse::<usize>()
            && desk.plan.is_some()
        {
            Observed::new(desk).apply(self, Intent::Toggle(n - 1), w, cx)
        }
    }

    fn review_heading(&self, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let mut head = row().h(px(PAGE_BAR)).px_4().flex_none().child(
            title(if self.review_picker {
                "共享计划"
            } else if self.form.is_some() {
                "调整草案"
            } else if desk.confirm {
                review_labels(desk).0
            } else {
                "计划概览"
            })
            .text_size(px(15.))
            .min_w_0()
            .flex_1(),
        );
        if !desk.confirm
            && desk.plan.is_some()
            && (desk.plans.len() > 1 || self.review_picker)
            && self.form.is_none()
        {
            let switching = self.review_picker;
            let label = if switching {
                "返回审阅".into()
            } else {
                format!("切换计划 · {}", desk.plans.len())
            };
            head = head.child(
                control("choose-plan")
                    .text_size(px(13.))
                    .text_color(rgb(colors().info))
                    .child(label)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !app.sending && !app.shown.confirm && app.form.is_none() {
                            app.review_picker = !switching;
                            cx.notify();
                        }
                    })),
            );
        }
        head.child(
            control("close-review")
                .child(icon(Icon::Close, colors().muted))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("关闭审阅，保留已保存的草案")
                        .build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| app.close_review(w, cx))),
        )
    }

    fn review_directory(&self, split: bool, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let scope = desk.scope;
        let mut body = column()
            .flex_1()
            .id(format!("plans-{scope}"))
            .overflow_y_scroll()
            .gap_1()
            .p_3();
        if desk.plans.is_empty() {
            body = body
                .justify_center()
                .items_center()
                .gap_3()
                .child(title("还没有共享计划").text_size(px(17.)))
                .child(caption(if desk.can_draft() {
                    "在日程中多选工作，或在会话中起草改动。"
                } else {
                    "当前范围中的共享计划会在这里显示。"
                }));
        }
        for (i, p) in desk.plans.iter().enumerate() {
            let id = p.id;
            let current = desk.plan.as_ref().is_some_and(|p| p.id == id);
            let source = origin(&p.source);
            let hint = p.first_selected.as_ref().filter(|h| !h.title.is_empty());
            let name = hint.map_or_else(|| source.clone(), |h| h.title.clone());
            let detail = match hint {
                Some(h) => match h.due {
                    Some(day) => format!("{day} 截止 · {source}"),
                    None => source,
                },
                None => format!("第 {} 份", i + 1),
            };
            let mut entry = column()
                .id(format!("plan-{id}"))
                .flex_none()
                .rounded_md()
                .p_3()
                .gap_2()
                .child(
                    row()
                        .child(title(name).min_w_0().flex_1().text_size(px(15.)))
                        .child(caption(plan_status(p.status, false))),
                )
                .child(
                    row()
                        .child(caption(detail).min_w_0().flex_1().truncate())
                        .child(caption(format!("已选 {} / {} 项", p.selected, p.total))),
                );
            entry = entry.child(
                caption(format!("{} · #{:.8}", desk.scope_label(), id.to_string())).truncate(),
            );
            if current {
                entry = entry.bg(rgb(colors().select));
            }
            if self.plan_available() && !desk.confirm {
                entry = entry
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .on_click(cx.listener(move |app, _, w, cx| app.select_plan(scope, id, w, cx)));
            }
            body = body.child(entry);
        }
        let mut panel = column().flex_1().child(body);
        if self.plan_available() && !desk.confirm && desk.can_draft() {
            panel = panel.child(
                column()
                    .p_3()
                    .when(!split, |s| s.pl(px(shell::CORNER_INSET)))
                    .flex_none()
                    .child(
                        command("在会话中起草", DeskAction::NewPlan, cx)
                            .child(icon(Icon::Plus, colors().info)),
                    ),
            );
        }
        panel
    }

    fn plan_head(&self, p: &DayPlan, split: bool, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let summary = p.summary();
        let mut line = row()
            .min_w_0()
            .child(
                title(proposal_label(p))
                    .min_w_0()
                    .flex_1()
                    .text_size(px(16.)),
            )
            .child(caption(match (p.status, desk.pending_redo()) {
                (PlanStatus::Draft, Some(true)) => "待重做",
                (PlanStatus::Draft, Some(false)) => "待撤销",
                _ => plan_status(p.status, desk.confirm),
            }));
        if self.plan_available() && !desk.confirm && desk.plans.len() > 1 && !split {
            for (step, symbol, tip) in [
                (-1, Icon::Left, "上一份计划  ["),
                (1, Icon::Right, "下一份计划  ]"),
            ] {
                let mut jump = control(format!("jump-{step}")).px_1();
                if let Some(id) = adjacent(&desk.plans, Some(p.id), step) {
                    let scope = desk.scope;
                    jump = jump
                        .child(icon(symbol, colors().info))
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip).build(w, cx)
                        })
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.select_plan(scope, id, w, cx)),
                        );
                } else {
                    jump = jump.child(icon(symbol, colors().border)).cursor_default();
                }
                line = line.child(jump);
            }
        }
        let label = match (p.status, desk.confirm) {
            (PlanStatus::Draft, false) if !desk.can_decide() => "草案只读",
            (PlanStatus::Draft, false) => "选择和调整会同步到共享草案",
            (PlanStatus::Draft, true) => "确认后整批生效",
            (PlanStatus::Applied, false) => "已采纳的改动",
            (PlanStatus::Applied, true) => "确认后整批恢复原值",
            (PlanStatus::Undone, _) => "已撤回的改动",
        };
        if split {
            let mut summary_row = row().flex_none().child(
                caption(format!("已选 {} / {} 项", summary.selected, summary.total)).flex_1(),
            );
            if !p.issues.is_empty() {
                summary_row = summary_row.child(chip(
                    format!("需要处理 {}", p.issues.len()),
                    rgb(colors().red),
                ));
            }
            return column()
                .px_5()
                .pt_2()
                .pb_3()
                .gap_1()
                .flex_none()
                .border_b_1()
                .border_color(rgb(colors().border))
                .child(summary_row)
                .child(caption(label).text_size(px(11.)));
        }
        column()
            .flex_none()
            .gap_1()
            .px_4()
            .pt_1()
            .pb_3()
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(line)
            .child(
                caption(format!(
                    "{} · #{:.8} · {}",
                    desk.scope_label(),
                    p.id.to_string(),
                    desk.zone
                ))
                .truncate(),
            )
            .child(
                row()
                    .child(caption(label).min_w_0().flex_1())
                    .child(caption(format!(
                        "已选 {} / {} 项",
                        summary.selected, summary.total
                    ))),
            )
    }

    fn difference(
        &self,
        p: &DayPlan,
        i: usize,
        r: &PlanRow,
        width: f32,
        central: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let editable = p.status == PlanStatus::Draft
            && !desk.plan_needs_recheck(p.id)
            && desk.can_decide()
            && !desk.confirm
            && self.plan_available()
            && !self.review_picker;
        let reverse = desk.confirm && p.status == PlanStatus::Applied;
        let (before, after) = review_values(r, reverse);
        let (a, b) = match (reverse, desk.pending_redo()) {
            (true, _) => ("当前", "撤回后"),
            (_, Some(true)) => ("当前", "重做后"),
            (_, Some(false)) => ("当前", "撤销后"),
            _ if r.selected && p.status == PlanStatus::Undone => ("原值", "曾改为"),
            _ => ("原值", if r.selected { "改为" } else { "已跳过" }),
        };
        let overlaps = p
            .conflicts
            .iter()
            .any(|msg| conflict_row(msg, p) == Some(i));
        let hours = self.preference_layers.hours();
        let outside = r.selected
            && (p.status == PlanStatus::Draft || reverse)
            && editor::proposed_time(&r.edit, reverse, desk.zone)
                .is_some_and(|slot| !hours.contains(slot, desk.zone));
        let ink = if !r.selected {
            colors().muted
        } else if overlaps && (p.status == PlanStatus::Draft || reverse) {
            colors().info
        } else {
            colors().text
        };
        let mut head = row().flex_none().gap_1p5();
        let grouped = matches!(r.edit, Edit::Schedule { .. } | Edit::Unschedule { .. })
            && p.rows.iter().enumerate().any(|(j, sibling)| {
                j != i
                    && sibling.id == r.id
                    && matches!(
                        sibling.edit,
                        Edit::Schedule { .. } | Edit::Unschedule { .. }
                    )
            });
        if editable || p.status == PlanStatus::Draft && !desk.confirm {
            let observed = Observed::new(desk);
            let mut box_ = row()
                .size(px(18.))
                .justify_center()
                .rounded_sm()
                .border_1()
                .border_color(rgb(colors().muted));
            if r.selected {
                box_ = box_
                    .bg(rgb(colors().ink))
                    .border_color(rgb(colors().ink))
                    .child(icon(Icon::Check, colors().inverse));
            }
            let mut toggle = control(format!("choose-{i}"))
                .px_1()
                .child(box_)
                .child(mono((i + 1).to_string()).text_color(rgb(colors().muted)));
            if editable {
                toggle = toggle
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(if grouped {
                            "一起切换同一工作的所有时段".into()
                        } else {
                            format!("切换第 {} 项的选用状态", i + 1)
                        })
                        .build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        observed.apply(app, Intent::Toggle(i), w, cx)
                    }));
            } else {
                toggle = toggle.cursor_default();
            }
            head = head.child(toggle);
        } else {
            head = head.child(mono(format!("{:02}", i + 1)).text_color(rgb(colors().muted)));
        }
        let work = desk.view.rows.iter().find(|w| w.item.id == r.id);
        let retained = if !grouped
            && r.selected
            && (p.status == PlanStatus::Draft || reverse)
            && matches!(r.edit, Edit::Schedule { .. } | Edit::Unschedule { .. })
            && let Some(work) = work
        {
            editor::unchanged_segments(
                desk,
                work.item.blocks(),
                editor::proposed_time(&r.edit, !reverse, desk.zone),
            )
        } else {
            None
        };
        let mut name = row()
            .id(format!("reveal-plan-item-{i}"))
            .min_w_0()
            .flex_1()
            .rounded_md()
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(if r.selected {
                colors().text
            } else {
                colors().muted
            }))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .child(r.title.clone()),
            );
        if self.plan_available() && !self.review_picker {
            let observed = Observed::new(desk);
            let id = r.id;
            if central {
                name = name
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(colors().accent)))
                    .aria_label(format!("查看第 {} 项影响", i + 1))
                    .child(
                        caption("查看")
                            .text_size(px(11.))
                            .text_color(rgb(colors().accent)),
                    )
                    .tooltip(|w, cx| {
                        calendar::hover_note("右栏查看影响，不改变勾选状态").build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        observed.apply(app, Intent::Preview(i), w, cx)
                    }));
            } else if work.is_some() && !desk.confirm {
                name = name
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(colors().accent)))
                    .child(icon(Icon::Right, colors().muted))
                    .tooltip(|w, cx| calendar::hover_note("在工作台定位").build(w, cx))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        observed.apply(app, Intent::Inspect(id), w, cx)
                    }));
            }
        }
        head = head.child(name).child(caption(operation(&r.edit, reverse)));
        let quick = self.plan_available()
            && !self.review_picker
            && desk.confirm
            && desk.can_decide()
            && desk.pending_redo().is_none()
            && amendable(p, i);
        if quick || editable && editable_field(&r.edit).is_some() {
            let observed = Observed::new(desk);
            let mut edit = control(format!("adjust-{i}"))
                .px_1()
                .child(icon(Icon::Edit, colors().accent))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("调整这项改动").build(w, cx)
                });
            if quick || width >= 400. {
                edit = edit.child(
                    caption(if quick { "改期" } else { "调整" }).text_color(rgb(colors().accent)),
                );
            }
            head = head.child(edit.on_click(
                cx.listener(move |app, _, w, cx| observed.apply(app, Intent::Edit(i), w, cx)),
            ));
        }
        let field = |label: &str, v: String, color| {
            row()
                .items_start()
                .min_w_0()
                .child(caption(label).flex_none().w(px(44.)))
                .child(div().min_w_0().flex_1().text_color(rgb(color)).child(v))
        };
        let delta = if central {
            column()
                .gap_1()
                .child(
                    row()
                        .gap_2()
                        .flex_wrap()
                        .text_size(px(12.))
                        .child(div().text_color(rgb(colors().muted)).child(before))
                        .child(icon(Icon::Right, colors().muted))
                        .child(div().text_color(rgb(ink)).child(after)),
                )
                .child(
                    caption(format!(
                        "{} · 来源 {}{}",
                        work.map_or_else(
                            || desk.scope_label().to_owned(),
                            |r| agenda::scope_name(desk, r.item.home)
                        ),
                        origin(&p.source),
                        if !r.selected { " · 已跳过" } else { "" }
                    ))
                    .text_size(px(11.)),
                )
        } else if width >= 684. {
            row()
                .gap_3()
                .items_start()
                .child(field(a, before, colors().muted).flex_1())
                .child(icon(Icon::Right, colors().muted))
                .child(field(b, after, ink).flex_1())
        } else {
            column()
                .gap_1()
                .child(field(a, before, colors().muted))
                .child(field(b, after, ink))
        };
        column()
            .flex_none()
            .gap_1()
            .py(px(15.))
            .px(px(if central { 0. } else { 16. }))
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(head)
            .children(
                (editable && grouped).then(|| caption("同一工作的时段将一起勾选或跳过。").pl_5()),
            )
            .child(delta.pl(px(
                if central && p.status == PlanStatus::Draft && !desk.confirm {
                    49.
                } else {
                    20.
                },
            )))
            .children(retained.map(|label| caption(label).pl_5().whitespace_normal()))
            .children(
                p.issues
                    .iter()
                    .filter(|msg| issue_index(msg, p, desk.confirm) == Some(i))
                    .map(|msg| {
                        caption(issue_label(msg, p, desk.confirm))
                            .pl_5()
                            .text_color(rgb(colors().red))
                            .line_height(px(19.))
                    }),
            )
            .children(
                p.conflicts
                    .iter()
                    .filter(|msg| conflict_row(msg, p) == Some(i))
                    .map(|msg| {
                        caption(conflict_label(msg, p))
                            .pl_5()
                            .text_color(rgb(colors().amber))
                            .line_height(px(19.))
                    }),
            )
            .children(outside.then(|| {
                caption(format!("在偏好时段 {} 之外。", hours.label()))
                    .text_color(rgb(colors().subtle))
            }))
    }

    fn impact(&self, p: &DayPlan) -> Option<Div> {
        let edges = mcbtodo_client::creation_graph(p);
        let unresolved = p
            .issues
            .iter()
            .filter(|msg| issue_index(msg, p, self.shown.confirm).is_none())
            .collect::<Vec<_>>();
        let blocked_undo = !p.issues.is_empty() && p.status == PlanStatus::Applied;
        if unresolved.is_empty() && !blocked_undo && p.conflicts.is_empty() && edges.is_empty() {
            return None;
        }
        let mut panel = column().flex_none().px_4().py_3().gap_2();
        if !unresolved.is_empty() || blocked_undo {
            panel = panel.child(
                row().child(icon(Icon::Lock, colors().red)).child(
                    title("需要处理")
                        .text_color(rgb(colors().red))
                        .text_size(px(15.)),
                ),
            );
            if p.status == PlanStatus::Applied {
                panel = panel.child(caption("这批工作在采纳后发生过变化，无法直接撤回。"));
            }
            for msg in unresolved {
                panel = panel.child(div().flex_none().child(issue_label(
                    msg,
                    p,
                    self.shown.confirm,
                )));
            }
        }
        if !p.conflicts.is_empty() {
            let label = if p.status == PlanStatus::Applied {
                "撤回后的并行安排"
            } else {
                "并行安排"
            };
            let mut conflict = column().flex_none().gap_2().child(
                row().child(icon(Icon::Clock, colors().amber)).child(
                    title(format!("{label}  ·  {} 处", p.conflicts.len()))
                        .text_color(rgb(colors().subtle))
                        .text_size(px(15.)),
                ),
            );
            conflict = conflict.child(caption(if p.conflicts.len() >= 64 {
                "已达 64 条展示上限，可能仍有并行时段。"
            } else {
                "仅提示并行时段，不阻止采纳或撤回。"
            }));
            for msg in p
                .conflicts
                .iter()
                .filter(|msg| conflict_row(msg, p).is_none())
            {
                conflict = conflict.child(div().flex_none().child(conflict_label(msg, p)));
            }
            panel = panel.child(conflict);
        }

        if !edges.is_empty() {
            panel = panel.child(
                row()
                    .child(icon(Icon::Graph, colors().info))
                    .child(title("本批前置").text_size(px(15.))),
            );
            for link in edges {
                panel = panel.child(div().flex_none().child(link));
            }
        }

        Some(panel)
    }
    fn decision_bar(
        &self,
        p: &DayPlan,
        inline_heading: bool,
        split: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let undo = p.status == PlanStatus::Applied;
        let mut bar = row()
            .flex_none()
            .flex_wrap()
            .min_h(px(57.))
            .py_2()
            .px_3()
            .when(!split, |s| s.pl(px(shell::CORNER_INSET)))
            .border_t_1()
            .border_color(rgb(colors().border));
        if !self.plan_available() {
            return bar.child(caption(if self.offline.is_some() {
                "连接已断开"
            } else {
                "正在同步…"
            }));
        }
        if desk.plan_needs_recheck(p.id) {
            let (id, scope) = (p.id, desk.scope);
            return bar
                .child(caption("计划变更结果未知，请先核对原计划，勿重复提交。"))
                .child(button("recheck-plan", "重新读取计划").on_click(cx.listener(
                    move |app, _, w, cx| {
                        if !app.read_denied
                            && app.plan_available()
                            && app.shown.scope == scope
                            && app.shown.plan.as_ref().is_some_and(|p| p.id == id)
                            && app.shown.plan_needs_recheck(id)
                        {
                            app.open_plan(id, w, cx)
                        }
                    },
                )));
        }
        if desk.confirm {
            let back = match (undo, desk.pending_redo()) {
                (true, _) => "取消撤回",
                (_, Some(true)) => "取消重做",
                (_, Some(false)) => "取消撤销",
                _ => "返回草案",
            };
            let label = review_labels(desk).1;
            let mut slots = (0..p.rows.len()).filter(|&i| amendable(p, i));
            if let Some(row) = slots.next()
                && slots.next().is_none()
                && desk.can_decide()
                && desk.pending_redo().is_none()
                && !p.conflicts.is_empty()
            {
                let seen = Observed::new(desk);
                bar = bar.child(
                    button("readjust-slot", "修改时段")
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            seen.apply(app, Intent::Edit(row), w, cx)
                        })),
                );
            } else {
                bar = bar.child(plan_action(desk, back, DeskAction::Cancel, cx));
            }
            bar = bar.child(div().flex_1());
            if desk.can_decide() && desk.can_confirm() {
                return bar.child(plan_action(desk, &label, DeskAction::Confirm, cx).tooltip(
                    |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("确认本批改动    Ctrl Enter")
                            .build(w, cx)
                    },
                ));
            }
            return bar.child(caption("计划或权限变化，请重新核对。"));
        }
        if desk.can_draft() {
            bar = bar.child(command("在会话中起草", DeskAction::NewPlan, cx));
        }
        bar = bar.child(div().flex_1());
        if p.status == PlanStatus::Undone {
            if desk.can_redo() && next_redo(&desk.history(), p.id) {
                return bar.child(plan_action(desk, "预览重做", DeskAction::Redo, cx));
            }
            return bar.child(caption("已保留撤回记录"));
        }
        if !desk.can_decide() {
            return bar.child(caption("需有决策权限的用户确认"));
        }
        if !p.issues.is_empty() {
            if let Some(index) = p.issues.iter().find_map(|msg| issue_index(msg, p, false)) {
                let observed = Observed::new(desk);
                return bar.child(
                    primary_button("first-issue", format!("核对第 {} 项", index + 1)).on_click(
                        cx.listener(move |app, _, w, cx| {
                            observed.apply(app, Intent::Issue(index, inline_heading), w, cx)
                        }),
                    ),
                );
            }
            return bar.child(
                caption(if undo {
                    "暂时无法撤回"
                } else {
                    "请处理上方问题"
                })
                .text_color(rgb(colors().amber)),
            );
        }
        let label = if undo { "预览撤回" } else { "核对差异" };
        bar.child(
            plan_action(desk, label, DeskAction::Review, cx).tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new("查看整批改动    Enter").build(w, cx)
            }),
        )
    }

    pub(in crate::desk) fn review_panel(
        &self,
        width: f32,
        height: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let split = self.panes(f32::from(w.viewport_size().width)).center > 0.;
        let mut panel = column()
            .flex_none()
            .w(px(width))
            .overflow_hidden()
            .border_l_1()
            .border_color(rgb(colors().border))
            .bg(rgb(colors().panel))
            .child(self.review_heading(cx));
        let desk = &self.shown;
        if let Some(form) = &self.form
            && form.page == Page::Review
            && let Some(index) = form.kind.plan_row()
        {
            let mut editor = column()
                .id("edit-plan")
                .overflow_y_scroll()
                .flex_1()
                .gap_2()
                .p_3();
            // A refresh may have reordered or replaced the rows. Don't pair
            // an unsaved editor with a different work item's current title.
            let unconfirmed = form.context.awaiting_plan(desk);
            if unconfirmed || form.context != DraftContext::new(desk) {
                let field = self.field.read(cx).value();
                let content = if form.kind.schedule() {
                    format!("{field} – {}", self.end.read(cx).value())
                } else {
                    field.to_string()
                };
                let back = primary_button("return-review", "返回审阅")
                    .on_click(cx.listener(|app, _, w, cx| app.cancel_form(w, cx)));
                let preview = div().flex_none().child(content.clone());
                let context = form.context.clone();
                let copy = button("copy-edit", "复制并返回").on_click(cx.listener(
                    move |app, _, w, cx| {
                        if app.read_denied
                            || !app.form.as_ref().is_some_and(|f| f.context == context)
                        {
                            return;
                        }
                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(content.clone()));
                        app.cancel_form(w, cx);
                    },
                ));
                return panel.child(
                    editor
                        .child(
                            title(if unconfirmed {
                                "计划变更结果未知"
                            } else {
                                "工作区已变化"
                            })
                            .text_size(px(16.))
                            .text_color(rgb(colors().amber)),
                        )
                        .child(caption(if unconfirmed {
                            "本次修改可能已保存。请先保留输入，返回审阅后重新读取计划，勿重复提交。"
                        } else {
                            "请返回审阅，核对最新内容后再调整。"
                        }))
                        .child(caption(form.caption.clone()).mt_2())
                        .child(preview)
                        .child(row().mt_2().child(copy).child(back)),
                );
            }
            if let Some(r) = desk.plan.as_ref().and_then(|p| p.rows.get(index)) {
                editor = editor.child(title(r.title.clone()).text_size(px(16.)).flex_none());
            }
            return panel
                .child(editor.child(self.edit_form(form, width - 24., cx)))
                .child(self.edit_footer(form, cx))
                .children(self.feedback());
        }
        let Some(p) = desk.plan.as_ref().filter(|_| !self.review_picker) else {
            return panel
                .child(self.review_directory(split, cx))
                .children(self.feedback());
        };
        let mut rows = column()
            .id(format!("differences-{}-{}", p.id, desk.confirm))
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(&self.review_scroll);
        if let Some(basis) = &p.basis {
            let omitted = basis.omitted_count();
            let included = basis.notes.iter().filter(|n| n.included).count();
            let mut material = column().flex_none().px_4().py_2().gap_1().child(
                caption(format!(
                    "起草依据 · 范围说明 {included} 份正文 · 省略 {omitted} 份"
                ))
                .text_color(rgb(if omitted == 0 {
                    colors().muted
                } else {
                    colors().amber
                })),
            );
            for note in &basis.notes {
                material = material.child(
                    caption(format!(
                        "#{} · 修订 {} · {}",
                        &note.resource.to_string()[..8],
                        &note.revision.to_string()[..8],
                        if note.included {
                            "已读"
                        } else {
                            "正文超限，未读"
                        }
                    ))
                    .text_size(px(11.))
                    .whitespace_normal(),
                );
            }
            if basis.omitted > 0 {
                material = material.child(
                    caption(format!("另有 {} 份未列入本次阅读", basis.omitted))
                        .text_color(rgb(colors().amber)),
                );
            }
            if p.status == PlanStatus::Draft && !p.issues.is_empty() && !desk.confirm {
                material = material.child(
                    caption("资料变化后，请在会话中用 /notes 重读，再用 /new 重新起草。")
                        .whitespace_normal(),
                );
            }
            rows = rows.child(material);
        }
        let heading = self.plan_head(p, split, cx);
        if height >= 470. {
            panel = panel.child(heading);
        } else {
            rows = rows.child(heading);
        }

        // Keep a single interactive copy. The sidebar takes over only for
        // full-width reviews, the optional timeline or a board inspection.
        if !split || self.nav.review_board || self.comparison_timeline(p) {
            for (index, r) in p.rows.iter().enumerate() {
                if !desk.confirm || r.selected {
                    rows = rows.child(self.difference(p, index, r, width, false, cx));
                }
            }
        } else if let Some(index) = change_index(p, self.nav.inspected_change, desk.confirm) {
            let line = &p.rows[index];
            let reverse = desk.confirm && p.status == PlanStatus::Applied;
            let (before, after) = review_values(line, reverse);
            let mut detail = column()
                .flex_none()
                .p_4()
                .gap_2()
                .child(caption(format!(
                    "查看第 {} 项 · {}",
                    index + 1,
                    operation(&line.edit, reverse)
                )))
                .child(
                    title(line.title.clone())
                        .text_size(px(15.))
                        .whitespace_normal(),
                )
                .child(caption(if line.selected {
                    "已选用"
                } else {
                    "未选用"
                }))
                .child(caption(if reverse { "当前" } else { "原值" }).mt_1())
                .child(div().text_size(px(13.)).child(before))
                .child(caption(if reverse {
                    "撤回后"
                } else if p.status == PlanStatus::Draft {
                    "拟改为"
                } else {
                    "变更值"
                }))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(colors().accent))
                        .child(after),
                );
            if let Some(work) = desk.view.rows.iter().find(|r| r.item.id == line.id) {
                detail = detail.child(
                    caption(format!(
                        "当前前置 {} 项 · 后续 {} 项",
                        work.requires.len(),
                        work.dependents.len()
                    ))
                    .mt_2(),
                );
                if let Some(due) = work.item.due {
                    detail = detail.child(caption(format!("当前截止 {due}")));
                }
                if !desk.confirm && self.plan_available() {
                    let observed = Observed::new(desk);
                    let id = work.item.id;
                    detail = detail.child(
                        control("plan-open-work")
                            .justify_start()
                            .px_0()
                            .child(caption("在工作台定位").text_color(rgb(colors().accent)))
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                observed.apply(app, Intent::Inspect(id), w, cx)
                            })),
                    );
                }
            }
            rows = rows.child(
                detail.child(
                    caption(if desk.confirm {
                        "整批确认会同时应用所有选中项。"
                    } else if desk.can_decide() && p.status == PlanStatus::Draft {
                        "查看不改变选用状态。勾选和调整将同步到共享草案。"
                    } else {
                        "点击左侧工作标题查看对应的变更。"
                    })
                    .whitespace_normal()
                    .mt_2(),
                ),
            );
        }
        rows = rows.children(self.impact(p));
        if split {
            rows = rows.child(
                column()
                    .px_4()
                    .py_3()
                    .gap_1()
                    .flex_none()
                    .child(caption("来源与版本").font_weight(FontWeight::MEDIUM))
                    .child(
                        caption(format!(
                            "{} · {} · #{:.8}",
                            origin(&p.source),
                            desk.zone,
                            p.id.to_string()
                        ))
                        .text_size(px(12.)),
                    ),
            );
        }
        panel
            .child(rows)
            .children(self.feedback())
            .child(self.decision_bar(p, height < 470., split, cx))
    }
}

// Desk lists the redo stack first. Only its top can be replayed.
fn next_redo(history: &[mcbtodo_client::desk::HistoryEntry], id: Id) -> bool {
    history
        .iter()
        .take_while(|entry| entry.undone)
        .last()
        .is_some_and(|entry| entry.plan == Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::{PlanConflict, PlanIssueReason};
    #[test]
    fn segment_conflicts_match_the_exact_selected_row_or_stay_in_the_summary() {
        let id = Id::from_u128(2);
        let entry = PlanRow {
            id,
            title: "前后两段".into(),
            before: String::new(),
            after: String::new(),
            edit: Edit::Schedule {
                target: id.to_string(),
                revision: None,
                start: "09:00".into(),
                end: "10:00".into(),
                replace: None,
                preview: false,
            },
            selected: true,
        };
        let mut plan = DayPlan {
            basis: None,
            id: Id::from_u128(1),
            source: "CLI".into(),
            status: PlanStatus::Draft,
            proof: String::new(),
            rows: vec![entry.clone(), entry],
            conflicts: vec![],
            issues: vec![],
        };
        let notice = |row| PlanConflict {
            work: Some(id),
            row,
            hidden: false,
            detail: "第 1 行 · private · 2: unchanged".into(),
        };
        let mut second = notice(Some(2));
        assert_eq!(conflict_row(&second, &plan), Some(1));
        second.detail.clear();
        assert_eq!(conflict_row(&second, &plan), Some(1));
        for n in [None, Some(0), Some(3), Some(usize::MAX)] {
            assert_eq!(conflict_row(&notice(n), &plan), None);
        }
        assert!(
            !conflict_label(
                &PlanConflict {
                    hidden: true,
                    ..notice(Some(2))
                },
                &plan
            )
            .contains("private")
        );
        plan.rows[1].selected = false;
        assert_eq!(conflict_row(&second, &plan), None);
        plan.rows[1].selected = true;
        plan.rows[1].id = Id::from_u128(3);
        assert_eq!(conflict_row(&second, &plan), None);
        assert_eq!(conflict_row(&notice(None), &plan), Some(0));
    }

    #[test]
    fn withdrawing_a_creation_previews_removal() {
        let row = PlanRow {
            id: Id::from_u128(1),
            edit: Edit::Create {
                key: "check".into(),
                title: "复核".into(),
                requires: vec![],
            },
            selected: true,
            title: "@check · 复核".into(),
            before: "—".into(),
            after: "新建 · 就绪".into(),
        };
        assert_eq!(review_values(&row, false).0, "尚未创建");
        assert_eq!(review_values(&row, true).1, "移除本批新建的工作");
        assert_eq!(operation(&row.edit, true), "移除工作");
    }

    #[test]
    fn heading_matches_only_adopted_work_even_with_multiple_changes_to_it() {
        let row = |n, title: &str, selected| PlanRow {
            id: Id::from_u128(n),
            title: title.into(),
            before: String::new(),
            after: String::new(),
            edit: Edit::Rename {
                title: title.into(),
                target: String::new(),
                revision: None,
            },
            selected,
        };
        let mut plan = DayPlan {
            basis: None,
            id: Id::from_u128(1),
            source: "CLI".into(),
            status: PlanStatus::Draft,
            proof: String::new(),
            rows: vec![
                row(2, "跳过", false),
                row(3, "工作", true),
                row(3, "工作", true),
            ],
            conflicts: vec![],
            issues: vec![],
        };
        // A preview may examine an unchecked row without selecting it.
        let mut desk = crate::desk::tests::desk();
        desk.plan = Some(plan.clone());
        let desk = std::sync::Arc::new(desk);
        let seen = Observed::new(&desk);
        let mut next = plan.clone();
        next.rows[0].title = "仅翻译".into();
        next.rows[0].before.clear();
        next.conflicts.push(PlanConflict {
            row: None,
            work: None,
            hidden: true,
            detail: String::new(),
        });
        assert!(seen.current(&desk, &next));
        next.rows[0].selected = true;
        assert!(
            !seen.current(&desk, &next),
            "same proof with different selection"
        );
        next = plan.clone();
        next.issues.push(PlanIssueReason::NoChange.at(2));
        assert!(!seen.current(&desk, &next), "same proof with new blocker");
        next = plan.clone();
        next.rows.swap(0, 1);
        assert!(
            !seen.current(&desk, &next),
            "same proof with reordered edits"
        );
        // Confirmation and changed identities must discard that preview.
        let skipped = Some((plan.id, 0, plan.rows[0].id));
        assert_eq!(change_index(&plan, skipped, false), Some(0));
        assert!(!plan.rows[0].selected);
        assert_eq!(change_index(&plan, skipped, true), Some(1));
        assert_eq!(
            change_index(&plan, Some((plan.id, 0, plan.rows[1].id)), false),
            Some(1)
        );
        assert_eq!(
            change_index(&plan, Some((Id::nil(), 0, plan.rows[0].id)), false),
            Some(1)
        );
        assert_eq!(proposal_label(&plan), "命令行 · 工作");
        let issue = PlanIssueReason::NoChange;
        assert_eq!(issue_index(&issue.at(1), &plan, false), Some(0));
        assert_eq!(issue_index(&issue.at(1), &plan, true), None);
        assert_eq!(issue_index(&issue.at(2), &plan, true), Some(1));
        assert_eq!(
            issue_label(&issue.at(3), &plan, true),
            "第 3 项 · 与原值相同，请调整或跳过。"
        );
        for issue in [issue.at(0), issue.at(4), issue.at(usize::MAX), issue.into()] {
            assert_eq!(issue_index(&issue, &plan, false), None);
            assert!(!issue_label(&issue, &plan, false).contains('第'));
        }
        let unknown = serde_json::from_str(r#"{"row":2,"reason":"private · no change"}"#).unwrap();
        assert_eq!(issue_index(&unknown, &plan, true), Some(1));
        assert_eq!(
            issue_label(&unknown, &plan, true),
            "第 2 项 · 暂时无法识别此问题，请重新核对计划。"
        );
        plan.rows[0].selected = true;
        assert_eq!(proposal_label(&plan), "命令行 · 跳过等");
        plan.rows.iter_mut().for_each(|r| r.selected = false);
        assert_eq!(proposal_label(&plan), "命令行");
        assert!(!amendable(&plan, 1));
        plan.rows[1].edit = Edit::Schedule {
            target: "工作".into(),
            revision: None,
            start: "09:00".into(),
            end: "10:00".into(),
            replace: None,
            preview: false,
        };
        assert!(!amendable(&plan, 1));
        plan.rows[1].selected = true;
        assert!(amendable(&plan, 1));
        assert!(!amendable(&plan, 3));
        plan.status = PlanStatus::Applied;
        assert!(!amendable(&plan, 1));
    }

    #[test]
    fn replay_direction_is_independent_of_plan_origin() {
        assert_eq!(review(PlanStatus::Draft, Some(true)).1, "确认重做");
        assert_eq!(review(PlanStatus::Draft, Some(false)).1, "确认撤销");
        assert_eq!(review(PlanStatus::Draft, None).1, "确认采纳");
        assert_eq!(review(PlanStatus::Applied, Some(false)).1, "确认撤回");
    }
    #[test]
    fn plan_paging_survives_reorder_and_missing_entries() {
        let entry = |n| PlanSummary {
            id: Id::from_u128(n),
            source: "排期".into(),
            status: PlanStatus::Draft,
            selected: 1,
            total: 2,
            first_selected: None,
        };
        let mut plans = vec![entry(2), entry(1)];
        let anchor = Some(plans[0].id);
        assert_eq!(adjacent(&plans, anchor, -1), None);
        plans.insert(0, entry(3));
        assert_eq!(adjacent(&plans, anchor, -1), Some(plans[0].id));
        assert_eq!(adjacent(&plans, anchor, 1), Some(plans[2].id));
        plans.remove(1);
        assert_eq!(adjacent(&plans, anchor, 1), None);
    }

    #[test]
    fn redo_offer_belongs_to_the_next_plan_in_history() {
        use mcbtodo_client::desk::HistoryEntry;
        let a = Id::from_u128(4);
        let b = Id::from_u128(5);
        let step = |seq, plan, undone| HistoryEntry {
            label: "排期".into(),
            seq,
            plan,
            item: None,
            undone,
        };
        let stack = [
            step(3, Some(a), true),
            step(2, Some(b), true),
            step(1, Some(a), false),
        ];
        assert!(next_redo(&stack, b));
        assert!(!next_redo(&stack, a));
        assert!(!next_redo(
            &[step(1, Some(a), true), step(2, None, true)],
            a
        ));
        assert!(!next_redo(&[], b));
    }

    #[test]
    fn preserve_literal_titles() {
        let title = Edit::Rename {
            target: "".into(),
            title: "—".into(),
            revision: None,
        };
        assert_eq!(value("—", &title), "—");
    }
}
