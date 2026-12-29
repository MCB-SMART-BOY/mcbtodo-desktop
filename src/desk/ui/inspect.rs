//! The inspector follows selection, including navigation through dependencies.
use super::*;
use agenda::{scope_name, time_label, waiting};
use chrome::control;
use gpui_kit::prelude::FluentBuilder as _;

#[cfg(feature = "team")]
mod execution;
#[cfg(feature = "team")]
pub(in crate::desk) use execution::TeamPanel;

fn property(glyph: Icon, name: &'static str, value: impl Into<String>, color: u32) -> Div {
    row()
        .min_w_0()
        .flex_none()
        .gap(px(6.))
        .child(icon(glyph, colors().muted).flex_none())
        .child(
            pane::fact(name, value)
                .min_w_0()
                .flex_1()
                .text_color(rgb(color)),
        )
}

pub(super) fn work_status(status: mcbtodo_client::model::WorkItemStatus) -> &'static str {
    use mcbtodo_client::model::WorkItemStatus::*;
    match status {
        Todo => "待处理",
        InProgress => "进行中",
        WaitingReview => "待复核",
        Completed => "已完成",
        Cancelled => "已取消",
        Archived => "已归档",
    }
}

pub(super) fn status(r: &Row) -> (&'static str, u32) {
    use mcbtodo_client::model::WorkItemStatus::*;
    let status = r.item.status;
    match status {
        Todo if r.ready => ("可开始", colors().accent),
        Todo => ("等待前置", colors().amber),
        InProgress => (work_status(status), colors().info),
        WaitingReview => (work_status(status), colors().amber),
        Completed | Cancelled | Archived => (work_status(status), colors().muted),
    }
}

// Match Desk::propose_slot_block. Advance in elapsed time, including when
// the destination's civil clock repeats an hour or jumps forward.
fn slot_at(first: TimeBlock, index: usize) -> Option<TimeBlock> {
    let step = first.end - first.start;
    let start = first
        .start
        .checked_add_signed(step.checked_mul(index.try_into().ok()?)?)?;
    let end = start.checked_add_signed(step)?;
    (start < end).then_some(TimeBlock { start, end })
}

// A stable proposal, never applied without the user's choice. Hidden
// prerequisites stay constraints rather than turning into extra edits.
fn dependency_order(ids: &[Id], rows: &std::collections::HashMap<Id, &Row>) -> Option<Vec<Id>> {
    let mut left = ids.to_vec();
    let mut sorted = Vec::with_capacity(left.len());
    while !left.is_empty() {
        let next = left.iter().position(|id| {
            rows.get(id).is_some_and(|r| {
                r.requires
                    .iter()
                    .all(|dependency| !left.contains(dependency))
            })
        })?;
        sorted.push(left.remove(next));
    }
    Some(sorted)
}

pub(super) fn inspector_panel(
    label: impl Into<String>,
    width: f32,
    _cx: &mut Context<Workbench>,
) -> Div {
    pane::frame(pane::Role::Inspect, width).child(pane::header(label))
}

// Leave the selected time and title unobstructed. On a single-column day
// prefer the side with more vertical room when neither side can fit.
fn preview_position(
    at: gpui_kit::Bounds<gpui_kit::Pixels>,
    width: f32,
    height: f32,
    w: f32,
    h: f32,
) -> (f32, f32) {
    const GAP: f32 = 10.;
    let last_x = (width - w - GAP).max(GAP);
    let last_y = (height - h - GAP).max(GAP);
    let top = f32::from(at.origin.y);
    let bottom = f32::from(at.bottom());
    let x = f32::from(at.origin.x);
    let right = f32::from(at.right()) + GAP;
    let left = x - GAP - w;
    if right <= last_x || left >= GAP {
        return (
            if right <= last_x { right } else { left },
            top.clamp(GAP, last_y),
        );
    }
    let y = if bottom + GAP <= last_y || height - bottom > top {
        bottom + GAP
    } else {
        top - GAP - h
    };
    (x.clamp(GAP, last_x), y.clamp(GAP, last_y))
}

impl Workbench {
    // Re-resolve the selected item on every render. A popover holds no
    // title, time or other material that could outlive its authorization.
    pub(super) fn work_peek(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Option<Div> {
        let (id, at) = self.panels.peek?;
        let r = self
            .agenda_rows()
            .iter()
            .find(|r| r.item.id == id && !r.item.inbox && self.week_matches(r))?;
        // A refresh can remove this occurrence while keeping the work itself.
        // Never present its other interval as the one whose card was clicked.
        let target = self
            .panels
            .segment_focus
            .filter(|(owner, _)| *owner == id)
            .map(|(_, slot)| slot);
        let stale = target.is_some_and(|slot| !r.item.blocks().any(|b| b == slot));
        let target = target.filter(|_| !stale);
        let c = colors();
        let tone = self.scope_tone(r.item.home);
        let w = (width - 24.).clamp(164., 312.);
        let h = (height - 24.).clamp(96., 206.);
        let (left, top) = preview_position(at, width, height, w, h);
        let cancel =
            |app: &mut Self, _: &gpui_kit::ClickEvent, w: &mut Window, cx: &mut Context<Self>| {
                cx.stop_propagation();
                app.panels.peek = None;
                w.focus(&app.focus, cx);
                cx.notify();
            };
        let mut summary = pane::scroll("appointment-summary")
            .gap_1p5()
            .min_h_0()
            .child(
                crate::components::title_inline(&r.item.title)
                    .whitespace_normal()
                    .line_height(px(23.))
                    .text_size(px(17.)),
            )
            .child(
                caption(scope_caption(&self.shown, r.item.home))
                    .whitespace_normal()
                    .text_color(rgb(tone.ink)),
            );
        if stale {
            summary = summary.child(caption("原时段已变更，请重新选择。"));
        } else if let Some(block) = target {
            let date = block
                .start
                .with_timezone(&self.shown.zone)
                .format("%m月%d日");
            let label = format!("{date}  {}", time_label(&self.shown, block));
            summary = summary.child(
                row()
                    .child(icon(Icon::Clock, c.muted))
                    .child(caption(label)),
            );
        }
        if let Some(due) = r.item.due {
            summary = summary.child(caption(format!("{due} 截止")).text_color(rgb(c.amber)));
        }
        let panel = column()
            .id("work-peek")
            .absolute()
            .left(px(left))
            .top(px(top.max(4.)))
            .w(px(w))
            .max_h(px(h))
            .gap_1()
            .occlude()
            .p_3()
            .rounded(px(12.))
            .border_1()
            .border_color(rgb(c.border))
            .bg(rgb(c.panel))
            .shadow(flyout_shadow())
            .child(
                row()
                    .flex_none()
                    .child(div().size(px(9.)).rounded_full().bg(rgb(tone.line)))
                    .child(caption(status(r).0))
                    .child(div().flex_1())
                    .children(
                        target
                            .filter(|_| r.item.status.is_active() && !self.nav.preview(id))
                            .map(|slot| self.segment_reminder_button(id, slot, cx)),
                    )
                    .child(
                        control("close-peek")
                            .aria_label("关闭预览")
                            .px_1()
                            .child(icon(Icon::Close, c.muted))
                            .on_click(cx.listener(cancel)),
                    ),
            )
            .child(summary)
            .child(
                row()
                    .flex_none()
                    .justify_end()
                    .when(
                        !self
                            .panels
                            .needs_sheet(self.viewport_width(), self.nav.mode),
                        |b| b.child(self.pin_button(cx)),
                    )
                    .child(
                        button("view-full-details", "完整详情").on_click(cx.listener(
                            move |a, _, w, cx| {
                                if a.shown.focus == Some(id)
                                    && a.panels.peek.is_some_and(|p| p.0 == id)
                                {
                                    a.request_details(w);
                                    w.focus(&a.focus, cx);
                                    cx.notify();
                                }
                            },
                        )),
                    ),
            );
        Some(
            pane::overlay()
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .id("dismiss-peek")
                        .on_click(cx.listener(cancel)),
                )
                .child(pane::appear("peek-entry", panel)),
        )
    }

    pub(super) fn inspector_footer(&self, cx: &mut Context<Self>) -> Div {
        pane::footer()
            .justify_end()
            .child(self.details_toggle(true, cx))
    }

    pub(super) fn edit_segment(
        &mut self,
        previous: Option<TimeBlock>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.enabled(Task::Schedule)
            || !self.shown.can_write_work()
            || self.shown.confirm
            || self.nav.multi
            || self.selected().is_none_or(|r| r.item.inbox)
        {
            return;
        }
        if self.shown.drafting()
            && previous.is_none()
            && self.selected().is_some_and(|r| r.item.block.is_some())
        {
            self.error = Some("草拟时请点选要移动的原时段。若要添加时段，请先退出草拟。".into());
            cx.notify();
            return;
        }
        self.request_details(w);
        let value = if let Some(old) = previous {
            FormValue::schedule(&self.shown, Some(old))
        } else {
            self.default_time(self.shown.view.date, 1)
        };
        self.edit(
            if previous.is_some() {
                "调整此时段"
            } else {
                "添加时段"
            },
            FormKind::Segment(previous),
            &value,
            w,
            cx,
        );
    }

    fn work_footer(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        if self.shown.confirm || self.nav.multi || r.item.inbox {
            return self.inspector_footer(cx);
        }
        let mut footer = pane::footer().justify_end();
        let done_hint = if r.item.execution.runs.is_empty() {
            "标记工作完成    X"
        } else {
            "仅完成工作，不会通过执行复核"
        };
        for (task, key, label, hint) in [
            (
                Task::Schedule,
                "schedule-work",
                if r.item.block.is_some() {
                    "编辑排期"
                } else {
                    "安排时间"
                },
                "调整选中时段或安排时间",
            ),
            (Task::Done, "complete-work", "标为完成", done_hint),
        ] {
            if !self.enabled(task) {
                // Blocked work is distinct from a missing write grant.
                if task == Task::Done && waiting(r) > 0 && self.enabled(Task::Rename) {
                    footer = footer.child(caption("待前置完成").flex_1().text_center());
                }
                continue;
            }
            let id = r.item.id;
            let seen = Observation::capture(&self.shown);
            let segment = self.selected_segment(r);
            footer = footer.child(
                action_button(key, label, task == Task::Done)
                    .flex_1()
                    .min_w_0()
                    .px_1()
                    .tooltip(move |w, cx| calendar::hover_note(hint).build(w, cx))
                    .on_click(
                        cx.listener(move |app, event: &gpui_kit::ClickEvent, w, cx| {
                            if event.click_count() > 1 {
                                return;
                            }
                            if app.shown.focus == Some(id)
                                && seen == Observation::capture(&app.shown)
                                && !app.shown.confirm
                                && !app.nav.multi
                                && app.enabled(task)
                                && (task != Task::Schedule
                                    || app
                                        .selected()
                                        .is_some_and(|r| app.selected_segment(r) == segment))
                            {
                                app.perform(task, w, cx);
                            } else {
                                app.notice = Some("工作已变化，请重新选择。".into());
                                cx.notify();
                            }
                        }),
                    ),
            );
        }
        footer.child(self.details_toggle(true, cx).ml_1())
    }

    pub(super) fn inspect_visible_work(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || self.offline.is_some()
            || self.shown.confirm
            || !self.shown.view.rows.iter().any(|r| r.item.id == id)
        {
            return;
        }
        self.remember();
        self.nav.clear_marks();
        self.reveal_work_home(id);
        if self.page == Page::Review {
            self.activate(Page::Board, w, cx);
        }
        self.nav.query.clear();
        self.nav.filter = Filter::All;
        self.select(id, cx);
        self.set_mode(Mode::Items, w, cx);
        self.request_details(w);
    }

    pub(super) fn locate_work(
        &mut self,
        id: Id,
        block: Option<TimeBlock>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some()
            || self.sending
            || self.shown.confirm
            || self.offline.is_some()
            || self.nav.shift.is_some()
            || self.room.editing()
            || !self.shown.view.rows.iter().any(|r| {
                r.item.id == id
                    && match block {
                        Some(slot) => r.item.blocks().any(|b| b == slot),
                        None => r.item.block.is_none(),
                    }
            })
        {
            return;
        }
        let Some(block) = block.filter(|_| {
            self.shown
                .view
                .rows
                .iter()
                .any(|r| r.item.id == id && overview::on_calendar(r))
        }) else {
            self.inspect_visible_work(id, w, cx);
            return;
        };
        let start = block.start.with_timezone(&self.shown.zone);
        self.remember();
        self.reveal_work_home(id);
        if self.page == Page::Review {
            self.activate(Page::Board, w, cx);
        }
        self.set_mode(Mode::Week, w, cx);
        if self.page != Page::Board || self.nav.mode != Mode::Week {
            return;
        }
        self.nav.retain_selection = true;
        self.select(id, cx);
        self.panels.segment_focus = Some((id, block));
        self.nav.compact_details = false;
        self.reveal_week_time(start, w.viewport_size().height.to_f64() as f32);
        self.set_date(start.date_naive(), w, cx);
    }

    pub(super) fn jump_related(&mut self, up: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.multi || self.nav.calendar_details != navigation::CalendarDetails::Work {
            return;
        }
        let Some(r) = self.selected() else { return };
        let id = if up {
            r.blocked_by.first().or_else(|| r.requires.first())
        } else {
            r.dependents.first()
        };
        if let Some(&id) = id
            && self.shown.view.rows.iter().any(|r| r.item.id == id)
        {
            self.follow(id, w, cx);
        } else {
            self.notice = Some(
                if up {
                    "没有可见的前置工作"
                } else {
                    "没有可见的后续工作"
                }
                .into(),
            );
            cx.notify();
        }
    }
    pub(super) fn follow(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || !self.shown.view.rows.iter().any(|r| r.item.id == id)
        {
            return;
        }
        self.remember();
        self.reveal_work_home(id);
        self.select(id, cx);
        if self.page == Page::Scopes && self.room.is_journal() {
            self.panels.journal_work = Some(id);
            return;
        }
        if self.nav.mode != Mode::Graph {
            let indices = self.nav.indices(&self.shown);
            if let Some(n) = indices
                .iter()
                .position(|&i| self.agenda_rows()[i].item.id == id)
            {
                self.nav.scroll_to(n);
            } else {
                self.nav.filter = Filter::All;
                self.nav.query.clear();
                self.set_mode(Mode::Items, w, cx);
            }
        }
    }
    fn related(&self, r: &Row, kind: &'static str, cx: &mut Context<Self>) -> Div {
        let id = r.item.id;
        let hint = format!("{} · {}\n#{id}", r.item.title, status(r).0);
        row().flex_none().child(
            pane::entry_inline(
                format!("{kind}{id}"),
                Icon::Calendar,
                &r.item.title,
                None,
                false,
            )
            .aria_label(hint.clone())
            .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
            .child(icon(Icon::Right, colors().muted))
            .on_click(cx.listener(move |app, _, w, cx| app.follow(id, w, cx))),
        )
    }
    pub(super) fn selection_overview(
        &self,
        ids: &[Id],
        first: Option<TimeBlock>,
        preview: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = column().flex_none().gap_1().child(caption(if preview {
            "原时段 → 拟排时段"
        } else {
            "按选择顺序排列"
        }));
        if ids.len() > agenda::MAX_PLAN_ROWS {
            body = body.child(
                caption(format!(
                    "预览前 {} 项，排期前请缩小选区。",
                    agenda::MAX_PLAN_ROWS
                ))
                .text_color(rgb(colors().amber)),
            );
        }
        let desk = &self.shown;
        let stamp = |b: TimeBlock| {
            format!(
                "{}  {}",
                b.start.with_timezone(&desk.zone).format("%m/%d"),
                time_label(desk, b)
            )
        };
        let rows: std::collections::HashMap<_, _> =
            desk.view.rows.iter().map(|r| (r.item.id, r)).collect();
        if preview
            && let Some(sorted) = dependency_order(ids, &rows)
            && sorted != ids
        {
            let expected = ids.to_vec();
            let order = sorted
                .iter()
                .filter_map(|id| ids.iter().position(|other| other == id))
                .map(|i| (i + 1).to_string())
                .collect::<Vec<_>>()
                .join(" → ");
            body = body
                .child(caption(format!("前置优先 · {order}")).whitespace_normal())
                .child(
                    control("dependency-order")
                        .text_color(rgb(colors().accent))
                        .child("使用此顺序")
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if let Some(form) = &mut app.form
                                && !app.sending
                                && form.kind == FormKind::Slots
                                && form.slots == expected
                                && form.context == DraftContext::new(&app.shown)
                            {
                                form.slots.clone_from(&sorted);
                                app.nav.confirmed_slot = None;
                                cx.notify();
                            }
                        })),
                );
        }
        for (index, id) in ids.iter().take(agenda::MAX_PLAN_ROWS).enumerate() {
            let row_data = rows.get(id);
            let name = row_data.map_or("工作已变化", |r| &r.item.title);
            let old = row_data
                .and_then(|r| r.item.block)
                .map_or_else(|| "未排期".to_string(), stamp);
            let mut heading = row()
                .child(
                    mono((index + 1).to_string())
                        .text_size(px(11.))
                        .w(px(16.))
                        .text_color(rgb(colors().accent)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(px(12.))
                        .child(crate::reading::inline(name)),
                );
            if preview {
                for (glyph, to) in [
                    ("↑", index.checked_sub(1)),
                    ("↓", (index + 1 < ids.len()).then_some(index + 1)),
                ] {
                    let Some(to) = to else { continue };
                    let key = *id;
                    heading = heading.child(
                        control(format!("order-{index}-{to}"))
                            .px_1()
                            .h(px(24.))
                            .aria_label(format!("移到第 {} 项", to + 1))
                            .child(glyph)
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if let Some(form) = &mut app.form
                                    && !app.sending
                                    && form.kind == FormKind::Slots
                                    && form.slots.get(index) == Some(&key)
                                    && to < form.slots.len()
                                    && form.context == DraftContext::new(&app.shown)
                                {
                                    form.slots.swap(index, to);
                                    app.nav.confirmed_slot = None;
                                    cx.notify();
                                }
                            })),
                    );
                }
            }
            let mut item = column()
                .flex_none()
                .py_2()
                .border_b_1()
                .border_color(rgb(colors().rule))
                .child(heading)
                .child(caption(old).pl(px(28.)).text_size(px(11.)));
            if preview {
                if let (Some(new), Some(old)) = (first, row_data.and_then(|r| r.item.block))
                    && old.end - old.start != new.end - new.start
                {
                    item = item.child(
                        caption(format!(
                            "时长 {} → {}",
                            chrome::minutes((old.end - old.start).num_minutes()),
                            chrome::minutes((new.end - new.start).num_minutes())
                        ))
                        .pl(px(24.))
                        .text_color(rgb(colors().amber)),
                    );
                }
                let proposed = first
                    .and_then(|b| slot_at(b, index))
                    .map_or_else(|| "请检查起止时间".to_owned(), stamp);
                item = item.child(
                    caption(format!("→  {proposed}"))
                        .pl(px(8.))
                        .text_size(px(12.))
                        .text_color(rgb(colors().accent)),
                );
            }
            body = body.child(item);
        }
        body
    }

    pub(super) fn inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
        if self.page == Page::Board
            && self.form.is_none()
            && self.nav.mode == Mode::Graph
            && self.nav.canvas.overview()
        {
            return self.overview_inspector(width, cx);
        }
        #[cfg(feature = "inbox")]
        if self.page == Page::Board && self.form.is_none() && self.nav.in_inbox() {
            return self.inbox_inspector(width, cx);
        }
        if self.page == Page::Board
            && self.form.is_none()
            && self.nav.calendar_details == navigation::CalendarDetails::Work
            && let Some(id) = self.shown.focus
            && self.nav.preview(id)
            && let Some(work) = self.agenda_rows().iter().find(|r| r.item.id == id)
        {
            let item = &work.item;
            let home = item.home;
            let mut detail = pane::scroll("range-preview")
                .p_4()
                .gap_3()
                .child(
                    div()
                        .text_size(px(19.))
                        .child(crate::reading::inline(&item.title)),
                )
                .child(pane::fact("工作范围", scope_caption(&self.shown, home)))
                .child(pane::fact("状态", work_status(item.status)))
                .child(pane::fact("编号", agenda::short_code(id)));
            #[cfg(feature = "team")]
            if let Some(executor) = &item.execution.assignment.executor {
                let person =
                    team::actor(executor, item.execution.assigned_by, self.shown.user_id());
                detail = detail.child(pane::fact(
                    "执行者",
                    self.members.label(&self.shown, &person),
                ));
            }
            if let Some(d) = item.due {
                detail = detail.child(pane::fact("截止", d.to_string()));
            }
            for b in item.blocks() {
                detail = detail.child(pane::fact(
                    b.start
                        .with_timezone(&self.shown.zone)
                        .format("%-m 月 %-d 日")
                        .to_string(),
                    agenda::time_label(&self.shown, b),
                ));
            }
            return inspector_panel("工作详情", width, cx)
                .child(
                    detail
                        .child(caption(
                            "跨范围只读预览。要修改这项工作，请先进入它的归属范围。",
                        ))
                        .child(
                            button("open-work-home", "进入归属范围").on_click(cx.listener(
                                move |a, _, w, cx| {
                                    if a.nav.preview(id)
                                        && a.agenda_rows()
                                            .iter()
                                            .any(|r| r.item.id == id && r.item.home == home)
                                    {
                                        a.follow_work(home, id, w, cx)
                                    }
                                },
                            )),
                        ),
                )
                .child(self.inspector_footer(cx));
        }
        if self.page == Page::Board
            && self.form.is_none()
            && let Some(panel) = self.calendar_inspector(width, cx)
        {
            return panel;
        }
        if self.page == Page::Board
            && self.nav.mode == Mode::Items
            && self.nav.multi
            && self.form.is_none()
        {
            return inspector_panel(format!("已选 {} 项", self.nav.marked.len()), width, cx)
                .child(
                    pane::scroll("marked-preview")
                        .px(px(17.))
                        .pt(px(14.))
                        .pb(px(16.))
                        .child(self.selection_overview(&self.nav.marked, None, false, cx)),
                )
                .child(self.inspector_footer(cx));
        }
        let panel = match self.form.as_ref() {
            Some(form) if form.kind == FormKind::Slots => {
                inspector_panel(format!("已选 {} 项", form.slots.len()), width, cx)
            }
            Some(form) if form.kind.inbox_target().is_some() => {
                inspector_panel("整理收件", width, cx)
            }
            _ => inspector_panel("工作详情", width, cx),
        };
        if let Some(form) = self.form.as_ref().filter(|f| !f.kind.adding()) {
            let mut editor = pane::scroll("editor").px_5().pt_2().pb(px(16.)).gap_3();
            #[cfg(feature = "inbox")]
            if let Some(id) = form.kind.inbox_target() {
                editor = editor.child(self.inbox_editor_heading(form, id, cx));
            }
            if form.kind.inbox_target().is_none()
                && form.kind != FormKind::Slots
                && form.kind != FormKind::Rename
                && let Some(r) = self
                    .shown
                    .view
                    .rows
                    .iter()
                    .find(|r| Some(r.item.id) == form.context.focus)
            {
                editor = editor
                    .child(caption(scope_name(&self.shown, r.item.home)).truncate())
                    .child(
                        div()
                            .text_size(px(18.))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::reading::inline(&r.item.title)),
                    );
            }
            editor = editor.child(self.edit_form(form, width, cx));
            if let FormKind::Segment(Some(previous)) = form.kind
                && let Some(id) = form.context.focus
            {
                let context = form.context.clone();
                editor = editor.child(
                    control("remove-segment")
                        .text_color(rgb(colors().red))
                        .child(if form.context.drafting {
                            "拟移除此时段"
                        } else {
                            "移除此时段"
                        })
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.sending {
                                return;
                            }
                            app.submit(
                                Source::Segment(segments::Edit {
                                    context: Box::new(context.clone()),
                                    item: id,
                                    from: Some(previous),
                                    to: None,
                                }),
                                w,
                                cx,
                            );
                        })),
                );
            }
            let remove = self.selected().and_then(|r| match form.kind {
                FormKind::Schedule if r.item.block.is_some() && r.item.extra_blocks.is_empty() => {
                    Some((
                        if form.context.drafting {
                            "拟取消排期"
                        } else {
                            "取消排期"
                        },
                        DeskAction::Unschedule,
                    ))
                }
                FormKind::Due if r.item.due.is_some() => Some((
                    if form.context.drafting {
                        "拟清除截止日期"
                    } else {
                        "清除截止日期"
                    },
                    DeskAction::Due(None),
                )),
                _ => None,
            });
            if let Some((label, cmd)) = remove {
                editor = editor.child(
                    control("clear-value")
                        .text_color(rgb(colors().red))
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.sending {
                                return;
                            }
                            if app
                                .form
                                .as_ref()
                                .is_none_or(|f| f.context != DraftContext::new(&app.shown))
                            {
                                app.error = Some("工作已变化，请重新选择。".into());
                                cx.notify();
                                return;
                            }
                            app.cancel_form(w, cx);
                            app.submit(Source::Button(cmd.clone()), w, cx);
                        })),
                );
            }
            return panel.child(editor).child(self.edit_footer(form, cx));
        }
        // The canvas may use an unselected root to draw the first component.
        // It is not an editable selection until the user picks that work.
        if self.page == Page::Board
            && self.nav.mode == Mode::Graph
            && self.selected().is_none_or(|r| r.item.inbox)
        {
            let mut hint = pane::scroll("graph-inspector-hint")
                .p_4()
                .gap_2()
                .child(title("工作依赖").text_size(px(15.)))
                .child(caption("箭头由前置工作指向后续工作。").whitespace_normal());
            if let Some(root) = self.graph_base() {
                let id = root.item.id;
                hint = hint
                    .child(caption("单击节点查看工作状态、前置和后续。").whitespace_normal())
                    .child(caption("当前视图起点").mt_2())
                    .child(
                        control("inspect-graph-root")
                            .justify_start()
                            .px_0()
                            .child(agenda::state(root))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .child(crate::reading::inline(&root.item.title)),
                            )
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if app.nav.mode == Mode::Graph
                                    && app.graph_base().is_some_and(|r| r.item.id == id)
                                {
                                    app.follow(id, w, cx);
                                }
                            })),
                    );
            }
            return panel.child(hint).child(self.inspector_footer(cx));
        }
        let Some(r) = self.selected() else {
            let date = self.shown.view.date;
            let pending = self
                .agenda_rows()
                .iter()
                .filter(|r| navigation::unscheduled(r) && self.week_matches(r))
                .count();
            let mut empty = pane::scroll("work-inspector-empty")
                .p_5()
                .gap_3()
                .child(title(date.format("%Y 年 %-m 月 %-d 日").to_string()).text_size(px(15.)))
                .child(caption(format!("当前范围 · {pending} 项待安排")))
                .child(caption("选择工作，查看时间和前后依赖。"));
            if self.enabled(Task::Add) {
                empty = empty.child(
                    button("empty-add", "新建工作")
                        .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Add, w, cx))),
                );
            }
            if self.page == Page::Board
                && matches!(self.nav.mode, Mode::Week | Mode::Month)
                && self.enabled(Task::Add)
                && let Some(slot) = self.opening_for_day(None)
            {
                let hint = format!("空档 {} · 新建", time_label(&self.shown, slot));
                empty = empty.child(
                    control("empty-slot")
                        .text_color(rgb(colors().accent))
                        .child(hint)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.enabled(Task::Add)
                                && app.shown.view.date == date
                                && app.opening_for_day(None) == Some(slot)
                            {
                                app.edit(
                                    "新工作",
                                    FormKind::AddAt(slot),
                                    &FormValue::Text(String::new()),
                                    w,
                                    cx,
                                );
                            }
                        })),
                );
            }
            if pending > 0 && self.page == Page::Board && !self.nav.multi {
                empty = empty.child(control("empty-list").child("查看待安排").on_click(
                    cx.listener(|app, _, w, cx| {
                        app.remember();
                        app.nav.query.clear();
                        app.nav.filter = Filter::Unscheduled;
                        app.set_mode(Mode::Items, w, cx);
                    }),
                ));
            }
            return panel.child(empty).child(self.inspector_footer(cx));
        };
        let item = &r.item;
        let writable = self.enabled(Task::Rename);
        let home = item.home;
        let followed = item.id;
        let heading = div()
            .min_w_0()
            .flex_1()
            .text_size(px(15.))
            .line_height(px(22.))
            .font_weight(FontWeight::SEMIBOLD);
        #[cfg(target_os = "android")]
        let heading = heading
            .id("android-work-title")
            .role(gpui_kit::accesskit::Role::Heading)
            .aria_label(item.title.clone());
        let mut name = row()
            .flex_none()
            .items_start()
            .child(icon(Icon::Calendar, colors().accent).mt_1().flex_none())
            .child(heading.child(crate::reading::inline(&item.title)));
        if writable {
            name = name.child(
                control("rename")
                    .px_1()
                    .aria_label("编辑标题 E")
                    .child(icon(Icon::Edit, colors().muted))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("编辑标题").build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Rename, w, cx))),
            );
        }
        let mut content = column()
            .id(format!("inspector-{}", item.id))
            .overflow_y_scroll()
            .flex_1()
            .px(px(17.))
            .pt(px(13.))
            .pb(px(16.))
            .child(name)
            .child(
                caption(format!(
                    "{}  ·  版本 {}",
                    agenda::short_code(followed),
                    item.rev
                ))
                .id("inspect-id")
                .text_size(px(11.))
                .min_h(px(21.))
                .tooltip(move |w, cx| calendar::hover_note(&followed.to_string()).build(w, cx)),
            )
            .child(pane::rule());
        if !self.shown.can_write_work() {
            content = content.child(caption("只读 · 当前范围没有工作写入权限").mt_2());
        }
        let mut properties = column().flex_none().child(property(
            Icon::Activity,
            "工作状态",
            status(r).0,
            status(r).1,
        ));
        if waiting(r) > 0 {
            properties = properties.child(
                caption(format!("还需完成 {} 项前置工作", waiting(r)))
                    .text_color(rgb(colors().amber)),
            );
        }
        if r.yesterday {
            properties = properties
                .child(caption("原排期早于当前日期，可在下方调整").text_color(rgb(colors().amber)));
        }
        if let Some(due) = item.due.filter(|_| r.overdue) {
            properties = properties.child(
                caption(format!(
                    "已逾期 {} 天",
                    (self.shown.view.date - due).num_days()
                ))
                .text_color(rgb(colors().red)),
            );
        }
        #[cfg(feature = "team")]
        if let Some(run) = item.execution.runs.last().filter(|_| !item.inbox) {
            let pending = run.status == mcbtodo_client::desk::RunStatus::PendingReview;
            properties = properties.child(property(
                Icon::History,
                "执行记录",
                format!(
                    "第 {} 次 · {}",
                    item.execution.runs.len(),
                    team::status(run.status)
                ),
                run_ink(run.status),
            ));
            if pending {
                properties = properties.child(
                    caption("复核只影响本次执行，工作状态另行更新。")
                        .whitespace_normal()
                        .mb_1(),
                );
                if !self.team_panel.editing()
                    && !self.nav.detail_expanded
                    && self.team_panel.selected_run(&self.shown).is_none()
                    && self.team_writable()
                    && home == self.shown.scope
                {
                    properties = properties.child(self.execution_actions(r, cx));
                }
            }
        }
        let mut attribution = column().flex_none().child(
            row()
                .id("inspect-scope")
                .rounded_md()
                .cursor_pointer()
                .hover(|s| s.bg(rgb(colors().hover)))
                .tooltip({
                    let path = self.shown.scope_path(home);
                    move |w, cx| calendar::hover_note(&path).build(w, cx)
                })
                .child(
                    property(
                        Icon::Folder,
                        "归属",
                        scope_name(&self.shown, home),
                        colors().text,
                    )
                    .flex_1(),
                )
                .child(icon(Icon::Right, colors().muted))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.page == Page::Board && app.shown.scope != home {
                        app.follow_work(home, followed, w, cx);
                    } else {
                        app.room.home();
                        app.choose_scope(home, Page::Scopes, w, cx);
                    }
                })),
        );
        if let Some(info) = self.root_link(item.id, home, cx) {
            attribution = attribution.child(info);
        }
        let slot = item.block.map(|b| {
            let start = b.start.with_timezone(&self.shown.zone);
            start
                .format(if start.year() == self.shown.view.date.year() {
                    "%-m 月 %-d 日"
                } else {
                    "%F"
                })
                .to_string()
        });
        for (task, name, value, empty) in [
            (Task::Schedule, "排期", slot, "未排期"),
            (
                Task::Due,
                "截止",
                item.due.map(|date| date.to_string()),
                "未设置",
            ),
        ] {
            let color = if task == Task::Due && r.overdue {
                colors().red
            } else if value.is_some() {
                colors().text
            } else {
                colors().muted
            };
            let mut field = column().flex_none().child(property(
                if task == Task::Due {
                    Icon::Bell
                } else {
                    Icon::Calendar
                },
                name,
                value.unwrap_or_else(|| empty.into()),
                color,
            ));
            if task == Task::Schedule
                && let Some(block) = item.block
            {
                field = field.child(property(
                    Icon::Clock,
                    if self.has_reminder(item.id, block) {
                        "时段 · 已设提醒"
                    } else {
                        "时段"
                    },
                    format!(
                        "{} · {}",
                        time_label(&self.shown, block),
                        chrome::minutes((block.end - block.start).num_minutes())
                    ),
                    colors().text,
                ));
            }
            let first = item.block;
            // The footer already edits the focused segment. A separate pencil is
            // useful only when the first segment really is a different target.
            if self.enabled(task) && (task != Task::Schedule || first != self.selected_segment(r)) {
                let seen = Observation::capture(&self.shown);
                properties = properties.child(
                    row()
                        .flex_none()
                        .child(field.flex_1())
                        .child(icon(Icon::Edit, colors().muted))
                        .id(name)
                        .aria_label(format!("修改{name}"))
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .tooltip(move |w, cx| {
                            calendar::hover_note(&format!("修改{name}")).build(w, cx)
                        })
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.shown.focus == Some(followed)
                                && Observation::capture(&app.shown) == seen
                            {
                                if task == Task::Schedule {
                                    app.panels.segment_focus = first.map(|block| (followed, block));
                                }
                                app.perform(task, w, cx)
                            }
                        })),
                );
            } else {
                properties = properties.child(field);
            }
        }
        #[cfg(feature = "team")]
        if !item.inbox {
            let execution = &item.execution;
            let actor = execution
                .assignment
                .executor
                .as_ref()
                .map(|person| team::actor(person, execution.assigned_by, self.shown.user_id()));
            let name = actor
                .as_ref()
                .map(|actor| self.members.label(&self.shown, actor));
            let color = if name.is_some() {
                colors().text
            } else {
                colors().muted
            };
            let expanded = self.nav.detail_expanded
                || self.team_panel.selected_run(&self.shown).is_some()
                || self.team_panel.editing();
            let hint = actor.map_or_else(
                || "分配与执行 · 查看复核记录".into(),
                |a| {
                    format!(
                        "{} · 查看复核记录",
                        self.members.full_label(&self.shown, &a)
                    )
                },
            );
            let mut executor = row().id("expand-work-actions").rounded_md().child(
                property(
                    Icon::Plan,
                    "执行者",
                    name.unwrap_or_else(|| "未分配".into()),
                    color,
                )
                .flex_1(),
            );
            if !self.team_panel.editing() && self.team_panel.selected_run(&self.shown).is_none() {
                executor = executor
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .child(
                        caption(if expanded { "收起" } else { "分工" })
                            .text_color(rgb(colors().accent)),
                    )
                    .child(icon(Icon::Down, colors().muted))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.shown.focus == Some(followed) {
                            app.nav.detail_expanded = !expanded;
                            cx.notify();
                        }
                    }));
            }
            properties = properties.child(executor);
            if expanded {
                properties = properties.child(self.execution_panel(r, cx));
            } else if item.home != self.shown.scope {
                let home_name = scope_name(&self.shown, home);
                properties =
                    properties.child(
                        control("open-home-execution")
                            .px_0()
                            .justify_start()
                            .text_size(px(12.))
                            .text_color(rgb(colors().accent))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .child(format!("去{home_name}查看分工")),
                            )
                            .child(icon(Icon::Right, colors().accent))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.follow_work(home, followed, w, cx)
                            })),
                    );
            }
        }
        if !item.extra_blocks.is_empty() {
            for (i, block) in item.extra_blocks.iter().copied().enumerate() {
                let date = block.start.with_timezone(&self.shown.zone);
                let label = format!("{}   {}", date.format("%F"), time_label(&self.shown, block));
                let field = property(Icon::Clock, "时段", label, colors().text);
                if writable && self.shown.can_write_work() {
                    let seen = Observation::capture(&self.shown);
                    properties = properties.child(
                        row()
                            .id(("edit-segment", i))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .child(field.flex_1())
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if app.shown.focus == Some(followed)
                                    && Observation::capture(&app.shown) == seen
                                {
                                    app.edit_segment(Some(block), w, cx);
                                }
                            })),
                    );
                } else {
                    properties = properties.child(field);
                }
            }
        }
        if writable
            && !item.inbox
            && item.block.is_some()
            && self.shown.can_write_work()
            && !self.shown.drafting()
        {
            properties = properties.child(
                control("add-segment")
                    .text_color(rgb(colors().accent))
                    .child("＋ 添加时段   Shift T")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.shown.focus == Some(followed) {
                            app.edit_segment(None, w, cx);
                        }
                    })),
            );
        }
        content = content.child(properties);
        let has_edges = !r.requires.is_empty() || !r.dependents.is_empty() || waiting(r) > 0;
        let mut links = row().flex_none().justify_between();
        let mut show_links = has_edges && self.nav.mode != Mode::Graph;
        if let Some(b) = self.selected_segment(r).or(item.block)
            && overview::on_calendar(r)
            && !self.week_slot_visible(b)
        {
            let id = item.id;
            show_links = true;
            links = links.child(
                outline("locate")
                    .justify_start()
                    .text_size(px(12.))
                    .child(icon(Icon::Calendar, colors().subtle))
                    .child("在日程中定位")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.shown.focus == Some(id) {
                            app.locate_work(id, Some(b), w, cx);
                        }
                    })),
            );
        }
        if has_edges && self.nav.mode != Mode::Graph {
            links = links.child(
                control("show-graph")
                    .px_0()
                    .child(icon(Icon::Graph, colors().accent))
                    .child(caption("关系图").text_color(rgb(colors().accent)))
                    .on_click(cx.listener(|app, _, w, cx| app.set_mode(Mode::Graph, w, cx))),
            );
        }
        if show_links {
            content = content.child(pane::rule()).child(links);
        }
        let lookup: std::collections::HashMap<_, _> = if has_edges {
            self.shown
                .view
                .rows
                .iter()
                .map(|r| (r.item.id, r))
                .collect()
        } else {
            Default::default()
        };
        if !has_edges {
            content = content.child(caption("无直接前置或后续").my_3());
        }
        for (side, (heading, edges, outside)) in [
            ("前置工作", &r.requires, r.outside_blockers.unwrap_or(0)),
            ("后续工作", &r.dependents, 0),
        ]
        .into_iter()
        .enumerate()
        {
            if edges.is_empty() && outside == 0 {
                continue;
            }
            let mut group = column()
                .flex_none()
                .child(pane::rule())
                .child(pane::group(format!("{heading}   {}", edges.len())).px_0());
            let expanded = self.nav.expanded_links[side] == Some(followed);
            let mut ordered = edges.clone();
            if side == 0 {
                let blocked: std::collections::HashSet<_> = r.blocked_by.iter().copied().collect();
                ordered.sort_by_key(|id| !blocked.contains(id));
            }
            for dep in ordered
                .iter()
                .take(if expanded { ordered.len() } else { 4 })
            {
                group = group.child(match lookup.get(dep) {
                    Some(other) => self.related(other, heading, cx),
                    None => caption("当前列表之外").my_1(),
                });
            }
            if outside > 0 {
                group = group.child(caption(format!("另有 {outside} 项范围外前置未完成")));
            }
            if edges.len() > 4 {
                group = group.child(
                    control(format!("more-{side}"))
                        .justify_start()
                        .text_color(rgb(colors().accent))
                        .child(if expanded {
                            "收起".into()
                        } else {
                            format!("展开其余 {} 项", edges.len() - 4)
                        })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app.shown.focus == Some(followed) {
                                app.nav.expanded_links[side] = (!expanded).then_some(followed);
                                cx.notify();
                            }
                        })),
                );
            }
            content = content.child(group);
        }
        content = content
            .child(pane::rule())
            .child(attribution)
            .child(self.work_resource_links(item.id, cx));
        if let Some(project) = self
            .shown
            .scopes
            .iter()
            .find(|s| s.id == home)
            .and_then(|s| s.project)
        {
            let mut dates = column().flex_none().gap_1().mb_3();
            let year = self.shown.view.date.year();
            let brief = |date: chrono::NaiveDate| {
                date.format(if date.year() == year {
                    "%-m 月 %-d 日"
                } else {
                    "%F"
                })
                .to_string()
            };
            if let Some(span) = project.active {
                dates = dates.child(caption(format!(
                    "项目周期    {} 至 {}",
                    brief(span.start()),
                    brief(span.through())
                )));
            }
            if let Some(due) = project.due {
                dates = dates.child(caption(format!("项目截止    {}", brief(due))));
            }
            content = content.child(dates);
        }
        panel.child(content).child(self.work_footer(r, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appointment_preview_avoids_the_card_even_at_a_week_boundary() {
        use gpui_kit::{Bounds, point, size};
        let position = |viewport, x, y, width| {
            let at = Bounds::new(point(px(x), px(y)), size(px(width), px(52.)));
            preview_position(at, viewport, 700., 312., 206.)
        };
        assert_eq!(position(1440., 640., 220., 120.), (770., 220.));
        assert_eq!(position(1440., 1320., 620., 110.), (998., 484.));
        assert_eq!(position(390., 50., 110., 330.), (50., 172.));
        assert_eq!(position(390., 50., 560., 330.), (50., 344.));
    }

    #[test]
    fn batch_dependency_preview_is_stable_and_never_adds_unselected_work() {
        let mut work = graph::tests::fixture(5, &[(0, 1), (1, 2), (3, 2)]);
        let ids = [4, 3, 5, 2].map(Id::from_u128);
        let rows = work.iter().map(|r| (r.item.id, r)).collect();
        assert_eq!(
            dependency_order(&ids, &rows),
            Some([4, 5, 2, 3].map(Id::from_u128).to_vec())
        );
        work[1].requires.push(Id::from_u128(3));
        let rows = work.iter().map(|r| (r.item.id, r)).collect();
        assert!(dependency_order(&ids, &rows).is_none());
    }

    #[test]
    fn mixed_schedule_only_flags_existing_duration_changes() {
        let mut desk = crate::desk::tests::desk();
        let first = TimeBlock {
            start: "2026-12-19T09:00:00Z".parse().unwrap(),
            end: "2026-12-19T10:00:00Z".parse().unwrap(),
        };
        let mut rows = graph::tests::fixture(4, &[]);
        rows[1].item.block = Some(first);
        rows[2].item.block = Some(TimeBlock {
            start: first.start,
            end: first.end + chrono::TimeDelta::hours(1),
        });
        rows[3].item.block = rows[2].item.block;
        Arc::make_mut(&mut desk.view).rows = rows;
        let form = Form {
            page: Page::Board,
            slots: [1, 2, 3].map(Id::from_u128).to_vec(),
            caption: String::new(),
            kind: FormKind::Slots,
            context: DraftContext::new(&desk),
            day: desk.view.date,
        };
        assert_eq!(form.changed_durations(&desk, first), 1);
        assert_eq!(
            form.changed_durations(
                &desk,
                TimeBlock {
                    start: first.start,
                    end: first.end + chrono::TimeDelta::minutes(30)
                }
            ),
            2
        );
    }

    #[test]
    fn each_terminal_status_has_its_own_label() {
        use mcbtodo_client::model::WorkItemStatus::*;
        let mut work = graph::tests::fixture(1, &[]).remove(0);
        for (value, label) in [
            (InProgress, "进行中"),
            (WaitingReview, "待复核"),
            (Completed, "已完成"),
            (Cancelled, "已取消"),
            (Archived, "已归档"),
        ] {
            work.item.status = value;
            assert_eq!(status(&work).0, label);
            if !value.is_active() {
                assert_eq!(Navigation::default().item_section(&work).1, label);
            }
        }
    }

    #[test]
    fn consecutive_preview_matches_elapsed_time_across_clock_change() {
        let block = TimeBlock {
            start: "2026-11-01T05:30:00Z".parse().unwrap(),
            end: "2026-11-01T06:00:00Z".parse().unwrap(),
        };
        assert_eq!(slot_at(block, 0), Some(block));
        let second = slot_at(block, 1).unwrap();
        let third = slot_at(block, 2).unwrap();
        assert_eq!(second.start, block.end);
        assert_eq!(second.end, third.start);
        let zone = chrono_tz::America::New_York;
        assert_eq!(
            block
                .start
                .with_timezone(&zone)
                .format("%R %:z")
                .to_string(),
            "01:30 -04:00"
        );
        assert_eq!(
            third
                .start
                .with_timezone(&zone)
                .format("%R %:z")
                .to_string(),
            "01:30 -05:00"
        );
        assert!(slot_at(block, usize::MAX).is_none());
    }
}
