//! One row per work item, including work brought forward from a previous day.
mod actions;
#[cfg(feature = "inbox")]
mod inbox;
use super::*;
use actions::RowTarget;
use chrome::{control, minutes};
#[cfg(feature = "inbox")]
pub(super) use inbox::inbox_indices;
#[cfg(feature = "inbox")]
pub(in crate::desk) use inbox::{MailState, Origin};
// The SDK does not re-export the domain's MAX_PLAN_ROWS.
// This is a local preflight. The service still validates the whole draft.
pub(super) const MAX_PLAN_ROWS: usize = 24;
use gpui_kit::prelude::FluentBuilder as _;
use navigation::{ItemSort, scheduled};

// A mounted inspector owns the count, including when it replaces the list
// in a narrow window. Hidden work must still be disclosed next to the actions.
fn selection_caption(total: usize, hidden: usize, inspector: bool) -> Option<String> {
    match (inspector, hidden) {
        (true, 0) => None,
        (true, _) => Some(format!("隐藏 {hidden} 项")),
        (false, 0) => Some(format!("已选 {total} 项")),
        (false, _) => Some(format!("已选 {total} 项 · 隐藏 {hidden} 项")),
    }
}

fn selection_path(from: usize, to: usize) -> impl Iterator<Item = usize> {
    (0..=from.abs_diff(to)).map(move |offset| {
        if from <= to {
            from + offset
        } else {
            from - offset
        }
    })
}

fn batch_error(desk: &Desk, ids: &[Id]) -> Option<String> {
    if ids.len() > MAX_PLAN_ROWS {
        return Some(format!(
            "一次排期最多 {MAX_PLAN_ROWS} 项，已选 {} 项。请减少选区后重试。",
            ids.len()
        ));
    }
    let mut seen = std::collections::HashSet::new();
    if ids.iter().any(|&id| {
        !seen.insert(id)
            || !desk
                .view
                .rows
                .iter()
                .any(|r| r.item.id == id && r.item.status.is_active() && !r.item.inbox)
    }) {
        return Some("所选工作已变化，请核对选区后重新排期。".into());
    }
    None
}

pub(super) fn waiting(r: &Row) -> usize {
    r.blocked_by.len() + r.outside_blockers.unwrap_or_default()
}
pub(super) fn scope_name(desk: &Desk, id: Id) -> String {
    desk.scopes
        .iter()
        .find(|s| s.id == id)
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "关联范围".into())
}
pub(super) fn state(r: &Row) -> Div {
    use mcbtodo_client::model::WorkItemStatus::*;
    progress_mark(match r.item.status {
        Todo if r.ready => ProgressMark::Open,
        Todo => ProgressMark::Blocked,
        InProgress => ProgressMark::Started,
        WaitingReview => ProgressMark::Review,
        Completed => ProgressMark::Completed,
        Cancelled => ProgressMark::Cancelled,
        Archived => ProgressMark::Archived,
    })
}

// A display hint only. Time-ordered IDs often share their entire prefix.
// All actions and tooltips retain the complete identifier.
pub(super) fn short_code(id: Id) -> String {
    format!("#{:04x}", id.as_u128() & 0xffff)
}

// Either endpoint can land in a repeated hour without the interval
// crossing a transition. Preserve the offset even for those short blocks.
pub(super) fn ambiguous(block: TimeBlock, zone: chrono_tz::Tz) -> bool {
    use chrono::TimeZone as _;
    [block.start, block.end].into_iter().any(|instant| {
        matches!(
            zone.from_local_datetime(&instant.with_timezone(&zone).naive_local()),
            chrono::LocalResult::Ambiguous(..)
        )
    })
}

pub(super) fn time_label(desk: &Desk, b: TimeBlock) -> String {
    let start = b.start.with_timezone(&desk.zone);
    let end = b.end.with_timezone(&desk.zone);
    use chrono::Offset as _;
    let span = (end.date_naive() - start.date_naive()).num_days();
    if start.offset().fix() != end.offset().fix() {
        return format!(
            "{}–{} · 实长 {} 分",
            start.format("%R %:z"),
            end.format(if span == 0 { "%R %:z" } else { "%m/%d %R %:z" }),
            (b.end - b.start).num_minutes()
        );
    }
    format!(
        "{}–{}{}{}",
        start.format("%R"),
        end.format("%R"),
        if span == 0 {
            String::new()
        } else {
            format!("+{span}")
        },
        if ambiguous(b, desk.zone) {
            start.format(" %:z").to_string()
        } else {
            String::new()
        }
    )
}

impl Navigation {
    pub(in crate::desk) fn item_group(&self, r: &Row) -> u8 {
        if !r.item.status.is_active() {
            3
        } else if r.item.inbox {
            0
        } else if navigation::unscheduled(r) {
            1
        } else {
            2
        }
    }

    pub(in crate::desk) fn item_section(&self, r: &Row) -> (Id, &'static str) {
        // The daily review also flags jobs left over from an earlier date.
        // The calendar tray and the unscheduled filter only include work
        // that has no block, so don't label historical times as unassigned.
        let group = match self.item_group(r) {
            0 => "收件箱",
            1 => "待安排",
            2 if r.unscheduled => "已过时段",
            2 => "已有时间",
            _ => inspect::status(r).0,
        };
        (r.item.home, group)
    }
}

// One field owns its display and action. A deadline stays a deadline
// regardless of how the list was sorted or whether a block is also present.
fn slot_field(r: &Row, desk: &Desk, sort: ItemSort) -> (String, u32, Task) {
    let today = desk.view.date;
    let short = |d: chrono::NaiveDate| {
        d.format(if d.year() == today.year() {
            "%-m 月 %-d 日"
        } else {
            "%F"
        })
        .to_string()
    };
    if sort == ItemSort::Deadline {
        let label = r
            .item
            .due
            .map_or_else(|| "无截止日".into(), |d| format!("{d} 截止"));
        return (
            label,
            if r.overdue {
                colors().red
            } else {
                colors().muted
            },
            Task::Due,
        );
    }
    if !r.item.status.is_active() {
        return (
            navigation::day_block(r, desk)
                .or(r.item.block)
                .map(|b| short(b.start.with_timezone(&desk.zone).date_naive()))
                .unwrap_or_else(|| "未排期".into()),
            colors().muted,
            Task::Schedule,
        );
    }
    if let Some(due) = r.item.due {
        if r.overdue {
            return (
                format!("已逾期 {} 天", (today - due).num_days()),
                colors().red,
                Task::Due,
            );
        }
        if r.item.block.is_none() || (today == due && !scheduled(r, desk)) {
            return (
                if due == today {
                    "当日截止".into()
                } else {
                    format!("{}截止", short(due))
                },
                colors().amber,
                Task::Due,
            );
        }
    }
    let Some(b) = navigation::day_block(r, desk).or(r.item.block) else {
        return ("未排期".into(), colors().muted, Task::Schedule);
    };
    let local = b.start.with_timezone(&desk.zone);
    let label = if !r.unscheduled && scheduled(r, desk) && local.date_naive() == today {
        time_label(desk, b)
    } else {
        format!("{}  {}", short(local.date_naive()), local.format("%R"))
    };
    (
        label,
        if r.unscheduled {
            colors().amber
        } else {
            colors().muted
        },
        Task::Schedule,
    )
}

impl Workbench {
    pub(in crate::desk) fn inbox_selected(&self, id: Id) -> bool {
        #[cfg(feature = "inbox")]
        {
            self.has_inbox_panel() && self.inbox_selection().is_some_and(|item| item.id == id)
        }
        #[cfg(not(feature = "inbox"))]
        {
            let _ = id;
            false
        }
    }

    pub(in crate::desk::ui) fn validate_schedule_selection(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.can_write()
            || !self.shown.can_write_work()
            || self.offline.is_some()
            || self.lost_access()
            || self.shown.confirm
            || self.form.is_some()
            || self.page != Page::Board
            || self.nav.marked.is_empty()
        {
            return false;
        }
        if let Some(error) = batch_error(&self.shown, &self.nav.marked) {
            self.error = Some(error);
            cx.notify();
            return false;
        }
        true
    }

    pub(super) fn mark_all(&mut self, cx: &mut Context<Self>) {
        if !self.enabled(Task::Multi) {
            return;
        }
        let visible = self.nav.indices(&self.shown);
        let mut selected = self
            .nav
            .marked
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        let mut first = None;
        for &i in &visible {
            let item = &self.shown.view.rows[i].item;
            if item.status.is_active() && !item.inbox {
                first.get_or_insert(item.id);
                if selected.insert(item.id) {
                    self.nav.marked.push(item.id);
                }
            }
        }
        self.nav.repeat = 0;
        self.nav.multi = !self.nav.marked.is_empty();
        if !self.shown.focus.is_some_and(|id| selected.contains(&id))
            && let Some(id) = first
        {
            self.select(id, cx);
        }
        self.nav.reveal_cursor(&self.shown);
        cx.notify();
    }
    pub(super) fn shift_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.validate_schedule_selection(cx) {
            return;
        }
        if self.nav.marked.len() < 2 && !self.marked_has_segments() {
            self.schedule_selection(w, cx);
            return;
        }
        if let Some(from) = self.marked_start() {
            self.nav.shift = from.succ_opt().map(|to| (from, to));
            self.error = None;
            self.nav.repeat = 0;
        } else {
            self.error = Some("未定时的工作请先安排时间。".into());
        }
        cx.notify()
    }
    pub(super) fn schedule_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.validate_schedule_selection(cx) {
            return;
        }
        if self.nav.marked.len() == 1 && self.marked_has_segments() {
            self.shift_selection(w, cx);
            return;
        }
        if self.nav.marked.len() > 1 && self.marked_has_segments() {
            self.error = Some("选区含多段排期。请按 M 整体改期，或单独调整时段。".into());
            cx.notify();
            return;
        }
        match self.nav.marked.as_slice() {
            [] => {}
            [one] => {
                self.select(*one, cx);
                self.nav.clear_marks();
                self.start_schedule(w, cx);
            }
            _ => self.edit(
                "连续排期",
                FormKind::Slots,
                &FormValue::schedule(&self.shown, None),
                w,
                cx,
            ),
        }
    }
    fn agenda_row(
        &self,
        r: &Row,
        n: usize,
        width: f32,
        #[cfg(feature = "team")] people: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = r.item.id;
        let target = RowTarget::new(self, id);
        let controls = self.row_controls();
        let focused = Some(id) == self.shown.focus;
        let active = r.item.status.is_active();
        let checked = self.nav.marked.iter().position(|&i| i == id);
        let compact = width < 510.;

        // Centre a 13px mark in a 32px target at the same inset as a
        // non-interactive Markdown row. Selection never changes row geometry.
        let line = work_line(format!("work-{id}"), focused)
            .pl(px(if compact { 2. } else { 8. }))
            .pr(px(if compact { 6. } else { 12. }))
            .relative()
            .gap_0()
            .when(checked.is_some(), |s| s.bg(rgb(colors().selected_tint)))
            .when(focused && self.nav.multi, |s| {
                s.border_1().border_color(rgb(colors().focus))
            })
            .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                if app.form.is_some() || app.sending {
                    return;
                }
                if app.page == Page::Review {
                    app.select(id, cx);
                    return;
                }
                if active
                    && app.shown.can_write_work()
                    && (e.modifiers().control || e.modifiers().shift)
                {
                    if e.modifiers().shift {
                        let visible = app.nav.indices(&app.shown);
                        let pos = |needle| {
                            visible
                                .iter()
                                .position(|&i| Some(app.shown.view.rows[i].item.id) == needle)
                        };
                        if let (Some(from), Some(to)) = (pos(app.shown.focus), pos(Some(id))) {
                            app.nav.multi = true;
                            for position in selection_path(from, to) {
                                let item = &app.shown.view.rows[visible[position]].item;
                                if item.status.is_active()
                                    && !item.inbox
                                    && !app.nav.marked.contains(&item.id)
                                {
                                    app.nav.marked.push(item.id);
                                }
                            }
                            app.select(id, cx);
                            app.nav.scroll_to(to);
                            return;
                        }
                    }
                    if !app.nav.multi && app.shown.focus != Some(id) {
                        app.toggle_selection(cx);
                    }
                    app.nav.multi = true;
                    app.mark(id, cx);
                    app.nav.reveal_cursor(&app.shown);
                    return;
                }
                if app.nav.multi {
                    if active {
                        app.mark(id, cx);
                    }
                    return;
                }
                app.remember();
                app.select(id, cx);
                if e.click_count() > 1 && app.enabled(Task::Rename) {
                    app.perform(Task::Rename, w, cx)
                } else {
                    app.perform(Task::Details, w, cx)
                }
            }));
        #[cfg(target_os = "android")]
        let line = line
            .role(gpui_kit::accesskit::Role::ListItem)
            .aria_label(r.item.title.clone())
            .aria_selected(focused);
        let mut inside = row()
            .h_full()
            .flex_1()
            .min_w_0()
            .gap(px(if compact { 4. } else { 8. }));
        if self.nav.multi {
            let tick = row()
                .justify_center()
                .flex_none()
                .h(px(20.))
                .min_w(px(20.))
                .px_1()
                .text_size(px(11.))
                .border_1()
                .border_color(rgb(if checked.is_some() {
                    colors().ink
                } else {
                    colors().muted
                }))
                .bg(rgb(if checked.is_some() {
                    colors().ink
                } else {
                    colors().panel
                }))
                .rounded(px(4.))
                .text_color(rgb(colors().inverse))
                .child(checked.map_or_else(String::new, |i| (i + 1).to_string()));
            inside = inside.child(row().justify_center().flex_none().w(px(32.)).child(
                if active && !r.item.inbox {
                    tick
                } else {
                    state(r)
                },
            ));
        } else {
            let check = row()
                .justify_center()
                .size(px(32.))
                .flex_none()
                .rounded_full()
                .child(state(r));
            inside = if controls && self.enabled_for(Task::Done, Some(r)) {
                inside.child(self.row_shortcut(check, &target, Task::Done, cx))
            } else if let Some(&first) = r.blocked_by.first()
                && active
                && controls
            {
                inside.child(
                    check
                        .id(ElementId::named_usize("locked", n))
                        .cursor_pointer()
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("查看未完成的前置工作")
                                .build(w, cx)
                        })
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            cx.stop_propagation();
                            app.follow(first, w, cx);
                        })),
                )
            } else {
                inside.child(check)
            };
        }
        let (home, group) = self.nav.item_section(r);
        let scope = scope_name(&self.shown, home);
        let dates = self.shown.project_dates(home);
        let full_title = format!(
            "{}\n{}  ·  {}  ·  {}  {}\n#{id}",
            r.item.title,
            scope,
            group,
            inspect::status(r).0,
            dates
        );
        inside = inside
            .child(
                mono(short_code(id))
                    .w(px(36.))
                    .id(format!("item-code-{id}"))
                    .text_size(px(11.))
                    .flex_none()
                    .text_color(rgb(colors().muted))
                    .tooltip(move |w, cx| calendar::hover_note(&id.to_string()).build(w, cx)),
            )
            .child(
                div()
                    .id(ElementId::named_usize("work-title", n))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.))
                    .line_height(px(18.6))
                    .when(!active, |b| b.text_color(rgb(colors().muted)))
                    .child(r.item.title.clone())
                    .tooltip(move |w, cx| calendar::hover_note(&full_title).build(w, cx)),
            );
        #[cfg(feature = "team")]
        if width >= 530.
            && let Some(run) = r.item.execution.runs.last()
        {
            inside = inside.child(
                caption(team::status(run.status))
                    .text_size(px(11.))
                    .flex_none()
                    .text_color(rgb(run_ink(run.status))),
            );
        }
        if width >= 510. && active && !r.ready {
            inside = inside.child(caption("等前置").text_size(px(11.)).flex_none());
        }
        if width >= 585. {
            inside = inside.child(
                caption(scope)
                    .w(px(82.))
                    .text_right()
                    .text_size(px(11.))
                    .truncate()
                    .flex_none(),
            );
        }
        let (label, ink, field_task) = slot_field(r, &self.shown, self.nav.item_sort);
        let zone = self.shown.zone;
        let transition = navigation::day_block(r, &self.shown)
            .or(r.item.block)
            .filter(|block| {
                use chrono::Offset as _;
                active
                    && field_task == Task::Schedule
                    && (ambiguous(*block, zone)
                        || block.start.with_timezone(&zone).offset().fix()
                            != block.end.with_timezone(&zone).offset().fix())
            });
        let clock = row()
            .h(px(if transition.is_some() { 38. } else { 28. }))
            .w(px(if compact { 94. } else { 114. }))
            .justify_end()
            .flex_none()
            .text_size(px(11.))
            .text_color(rgb(ink));
        let clock = if let Some(b) = transition {
            let start = b.start.with_timezone(&zone);
            let end = b.end.with_timezone(&zone);
            let local = start.date_naive() == self.shown.view.date
                && end.date_naive() == self.shown.view.date;
            let first = if local {
                start.format("%R %:z").to_string()
            } else {
                start.format("%m/%d %R").to_string()
            };
            let last = if local {
                end.format("%R %:z").to_string()
            } else {
                start.format("%:z").to_string()
            };
            clock.child(
                column()
                    .gap_0()
                    .line_height(px(16.))
                    .child(first)
                    .child(last),
            )
        } else {
            clock.child(div().truncate().child(label))
        };
        inside = if controls && self.enabled_for(field_task, Some(r)) {
            inside.child(self.row_shortcut(clock, &target, field_task, cx))
        } else {
            inside.child(clock)
        };
        #[cfg(feature = "team")]
        if people {
            let name = r.item.execution.assignment.executor.as_ref().map(|person| {
                let who = team::actor(person, r.item.execution.assigned_by, self.shown.user_id());
                self.members.label(&self.shown, &who)
            });
            inside = inside.child(
                caption(name.unwrap_or_default())
                    .text_color(rgb(colors().text))
                    .text_size(px(11.))
                    .text_right()
                    .w(px(70.))
                    .truncate()
                    .flex_none(),
            );
        }
        self.row_menu(line.child(inside), target, cx)
    }

    fn selection_summary(
        &self,
        indices: &[usize],
        width: f32,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let rows = &self.shown.view.rows;
        let mut summary = row()
            .flex_none()
            .h(px(PAGE_BAR))
            .gap_2()
            .px_4()
            .border_b_1()
            .border_color(rgb(colors().border));
        let marked = self
            .nav
            .marked
            .iter()
            .copied()
            .collect::<std::collections::HashSet<_>>();
        let n = marked.len();
        let outside = n.saturating_sub(
            indices
                .iter()
                .filter(|&&i| marked.contains(&rows[i].item.id))
                .count(),
        );
        let selection = selection_caption(n, outside, inspector_visible).map(|label| {
            caption(label).flex_none().text_color(rgb(if outside > 0 {
                colors().amber
            } else {
                colors().text
            }))
        });
        if self.form.is_some() {
            return summary
                .child(title("工作项").text_size(px(15.)))
                .children(selection)
                .child(div().flex_1())
                .child(caption("按序号安排时段"));
        }
        summary = summary
            .child(
                control("multi")
                    .child("取消多选")
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_selection(cx))),
            )
            .child(
                control("mark-all")
                    .child("全选")
                    .on_click(cx.listener(|app, _, _, cx| app.mark_all(cx))),
            )
            .children(selection)
            .when(!self.nav.finding && !self.nav.query.is_empty(), |bar| {
                bar.child(
                    control("clear-batch-query")
                        .px_1()
                        .child(icon(Icon::Close, colors().muted))
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("清除筛选，保留选区")
                                .build(w, cx)
                        })
                        .on_click(cx.listener(|app, _, w, cx| app.clear_search(w, cx))),
                )
            })
            .child(div().flex_1());
        let scheduled: Vec<_> = rows
            .iter()
            .filter(|r| marked.contains(&r.item.id))
            .flat_map(|r| r.item.blocks())
            .collect();
        if self.nav.repeat > 0 {
            summary = summary
                .child(mono(format!("扩选 {}", self.nav.repeat)).text_color(rgb(colors().info)));
        } else if width >= 690. && !scheduled.is_empty() {
            let duration = scheduled
                .iter()
                .map(|b| (b.end - b.start).num_minutes())
                .sum();
            summary = summary.child(caption(format!("已排 {}", minutes(duration))));
        }
        let mut actions = row()
            .id("selection-actions")
            .min_w_0()
            .overflow_x_scroll()
            .gap_2();
        if self.page == Page::Board && n > 0 && !self.marked_has_segments() {
            actions = actions.child(
                primary_button("slots", if n > 1 { "连续排期" } else { "排期" })
                    .on_click(cx.listener(|app, _, w, cx| app.schedule_selection(w, cx))),
            );
        }
        if self.page == Page::Board && scheduled.len() > 1 && self.marked_start().is_some() {
            actions = actions.child(
                button("tomorrow", "整体改期")
                    .on_click(cx.listener(|app, _, w, cx| app.shift_selection(w, cx))),
            );
        }
        #[cfg(feature = "team")]
        if self.shown.can_write_work()
            && self.can_write()
            && !self.shown.confirm
            && n > 0
            && n <= team::LIMIT
            && outside == 0
            && self.nav.marked.iter().all(|id| {
                rows.iter().any(|r| {
                    r.item.id == *id
                        && r.item.home == self.shown.scope
                        && r.item.execution.assigned_by == Some(self.shown.user_id())
                        && team::can_run(r)
                })
            })
        {
            let seen = Observation::capture(&self.shown);
            let targets = self.nav.marked.clone();
            actions = actions.child(
                button(
                    "parallel-agents",
                    if n > 1 {
                        "并行运行"
                    } else {
                        "运行 Agent"
                    },
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    if Observation::capture(&app.shown) == seen && app.nav.marked == targets {
                        app.submit(Source::Agents(targets.clone()), w, cx);
                    } else {
                        app.error = Some("所选工作已变化，请核对后再运行。".into());
                        cx.notify();
                    }
                })),
            );
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.can_write()
            && self.shown.can_write_work()
            && !self.shown.confirm
            && (1..=8).contains(&n)
            && outside == 0
            && self.nav.marked.iter().all(|id| {
                rows.iter()
                    .any(|r| r.item.id == *id && team::can_background(r, self))
            })
        {
            let targets = self.nav.marked.clone();
            actions = actions.child(
                button(
                    "parallel-background",
                    if n > 1 {
                        "后台并行…"
                    } else {
                        "后台运行…"
                    },
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.nav.marked == targets {
                        app.request_background(targets.clone(), w, cx);
                    }
                })),
            );
        }
        summary.child(actions)
    }

    pub(super) fn work_filter(&self, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        const OPTIONS: &[(Filter, &str)] = &[
            (Filter::All, "全部"),
            (Filter::Active, "未完成"),
            #[cfg(feature = "inbox")]
            (Filter::Inbox, "收件箱"),
            (Filter::Review, "待处理"),
            (Filter::Unscheduled, "待安排"),
            (Filter::Ready, "可执行"),
            (Filter::Waiting, "等待"),
            (Filter::Completed, "已完成"),
            #[cfg(feature = "team")]
            (Filter::Agents, "Agent"),
            #[cfg(feature = "team")]
            (Filter::Running, "执行中"),
            #[cfg(feature = "team")]
            (Filter::PendingReview, "待复核"),
        ];
        let filter = self.nav.filter;
        let sort = self.nav.item_sort;
        let show_keys = !self.nav.hide_item_keys;
        let selected = OPTIONS.iter().find(|(v, _)| *v == filter).unwrap().1;
        let selected = match sort {
            ItemSort::Group => selected.to_owned(),
            ItemSort::Deadline => format!("{selected} · 截止"),
            ItemSort::Start => format!("{selected} · 开始"),
            ItemSort::Title => format!("{selected} · 标题"),
        };
        let view = cx.weak_entity();
        let can_select = self.shown.can_write_work() && !self.shown.view.rows.is_empty();
        div().flex_none().child(
            Button::new("work-filter")
                .label(selected)
                .dropdown_caret(true)
                .small()
                .ghost()
                .tab_stop(false)
                .tooltip("筛选与排序工作项 · J / K 选择    V 多选    F4 详情")
                .dropdown_menu(move |mut menu, _, _| {
                    for &(value, label) in OPTIONS {
                        let view = view.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(value == filter).on_click(
                                move |_, w, cx| {
                                    let _ = view.update(cx, |app, cx| {
                                        #[cfg(feature = "inbox")]
                                        if value == Filter::Inbox {
                                            app.open_inbox(None, w, cx);
                                            return;
                                        }
                                        #[cfg(not(feature = "inbox"))]
                                        let _ = w;

                                        if app.form.is_some()
                                            || app.sending
                                            || app.nav.multi
                                            || app.nav.mode != Mode::Items
                                            || app.nav.filter == value
                                        {
                                            return;
                                        }
                                        app.remember();
                                        app.nav.filter = value;
                                        app.nav.reset_focus(Arc::make_mut(&mut app.shown));
                                        cx.notify();
                                    });
                                },
                            ));
                    }
                    menu = menu.separator();
                    for (value, name) in [
                        (ItemSort::Group, "按归属与状态"),
                        (ItemSort::Deadline, "按截止日期"),
                        (ItemSort::Start, "按开始时间"),
                        (ItemSort::Title, "按工作标题"),
                    ] {
                        let owner = view.clone();
                        menu = menu.item(PopupMenuItem::new(name).checked(sort == value).on_click(
                            move |_, _, cx| {
                                let _ = owner.update(cx, |app, cx| {
                                    if app.page != Page::Board
                                        || app.nav.mode != Mode::Items
                                        || app.form.is_some()
                                        || app.sending
                                        || app.nav.multi
                                        || app.nav.item_sort == value
                                    {
                                        return;
                                    }
                                    app.remember();
                                    app.nav.item_sort = value;
                                    app.nav.list.scroll_to_item(0, ScrollStrategy::Top);
                                    cx.notify();
                                });
                            },
                        ));
                    }
                    let owner = view.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new("显示列表快捷键")
                            .checked(show_keys)
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |app, cx| {
                                    app.nav.hide_item_keys = show_keys;
                                    cx.notify();
                                });
                            }),
                    );
                    if can_select {
                        let owner = view.clone();
                        menu =
                            menu.separator()
                                .item(PopupMenuItem::new("多选工作项    V").on_click(
                                    move |_, _, cx| {
                                        let _ = owner.update(cx, |app, cx| {
                                            if app.page == Page::Board
                                                && app.nav.mode == Mode::Items
                                                && !app.nav.multi
                                            {
                                                app.toggle_selection(cx);
                                            }
                                        });
                                    },
                                ));
                    }
                    menu
                }),
        )
    }

    pub(super) fn agenda(
        &self,
        indices: Vec<usize>,
        width: f32,
        height: f32,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut pane = column().flex_1();
        #[cfg(feature = "team")]
        if !self.nav.multi
            && self.nav.mode == Mode::Items
            && matches!(
                self.nav.filter,
                Filter::Running | Filter::PendingReview | Filter::Agents
            )
            && let Some(status) = self.activity_strip(width, cx)
        {
            pane = pane.child(status);
        }
        if self.page == Page::Board && self.nav.multi && !self.nav.in_inbox() {
            pane = pane.child(self.selection_summary(&indices, width, inspector_visible, cx));
        } else if !self.nav.query.is_empty() && !self.nav.finding {
            pane = pane.child(
                row().flex_none().px_4().child(
                    control("clear-filter")
                        .child(caption(self.nav.query.clone()).max_w(px(140.)).truncate())
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| {
                            if !app.sending && app.form.is_none() {
                                app.clear_search(w, cx);
                            }
                        })),
                ),
            );
        }
        #[cfg(feature = "inbox")]
        if self.has_inbox_panel() {
            let (inbox, matches) = self.inbox_panel(width, height, cx);
            pane = pane.child(inbox);
            if !matches && self.room.visible_env(&self.shown).is_some() {
                let text = if self.nav.query.is_empty() {
                    "收件箱已清空"
                } else {
                    "没有匹配的收件"
                };
                pane = pane.child(
                    column()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .child(title(text)),
                );
            }
            return pane;
        }
        if indices.is_empty() {
            let mut empty = column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(title(if self.shown.view.rows.is_empty() {
                    "还没有工作"
                } else {
                    "没有匹配的工作"
                }));
            if self.nav.mode == Mode::Items
                && (!self.nav.query.is_empty() || self.nav.filter != Filter::All)
            {
                empty = empty.child(
                    control("reset-filter")
                        .text_color(rgb(colors().accent))
                        .child("查看全部工作")
                        .on_click(cx.listener(|app, _, w, cx| {
                            if !app.sending && app.form.is_none() {
                                app.nav.filter = Filter::All;
                                app.nav.search_origin = None;
                                app.clear_search(w, cx);
                            }
                        })),
                );
            } else if self.enabled(Task::Add) {
                empty = empty.child(caption("点击「新建工作」记下第一件事。"));
            }
            return pane.child(empty);
        }
        let count = chrome::item_count(indices.len(), self.shown.view.rows.len());
        // Reserve a single executor column only when this result has assignees.
        #[cfg(feature = "team")]
        let people = width >= 720.
            && indices.iter().any(|&i| {
                self.shown.view.rows[i]
                    .item
                    .execution
                    .assignment
                    .executor
                    .is_some()
            });
        let table = column().flex_1().child(
            uniform_list(
                "work-list",
                indices.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|index| {
                            let r = app.shown.view.rows.get(*indices.get(index)?)?;
                            Some(app.agenda_row(
                                r,
                                index,
                                width,
                                #[cfg(feature = "team")]
                                people,
                                cx,
                            ))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.nav.list)
            .flex_1()
            .w_full(),
        );
        if inspector_visible
            && self.panels.sidebar
            && !self.nav.multi
            && self.nav.filter == Filter::All
            && self.nav.query.is_empty()
        {
            return pane.child(table);
        }
        // Keep the scroll viewport clear of both floating corner controls.
        // Otherwise the selected row's number or menu can be hidden at 480×380.
        let hint = if self.form.is_some() {
            "编辑中    Esc 取消编辑"
        } else if self.page == Page::Review {
            "点击工作查看，返回计划对照继续审阅"
        } else if self.nav.multi {
            "J / K 扩选    空格增减    Esc 退出多选"
        } else {
            "J / K 选择    V 多选    F4 详情"
        };
        let footer = row()
            .h(px(if height < 350. {
                42.
            } else {
                shell::CORNER_INSET
            }))
            .flex_none()
            .pl(px(if width < 560. { 36. } else { 26. }))
            .pr(px(44.))
            .child(
                caption(
                    if self.nav.hide_item_keys
                        && !self.nav.multi
                        && self.form.is_none()
                        && self.page == Page::Board
                    {
                        ""
                    } else {
                        hint
                    },
                )
                .text_size(px(11.))
                .flex_1()
                .truncate(),
            )
            .child(caption(count).text_size(px(11.)));
        pane.child(table.child(footer))
    }
}

#[cfg(test)]
mod batch_tests {
    use super::*;

    #[test]
    fn time_shortcut_always_edits_the_displayed_field() {
        let desk = crate::desk::tests::desk();
        let day = desk.view.date;
        let start = day.and_hms_opt(8, 0, 0).unwrap().and_utc();
        let mut row = graph::tests::fixture(1, &[]).remove(0);
        for sort in [ItemSort::Group, ItemSort::Title, ItemSort::Start] {
            row.item.block = None;
            row.item.due = None;
            row.overdue = false;
            assert_eq!(slot_field(&row, &desk, sort).2, Task::Schedule);
            assert_eq!(slot_field(&row, &desk, ItemSort::Deadline).2, Task::Due);
            row.item.due = Some(day);
            let (text, _, action) = slot_field(&row, &desk, sort);
            assert_eq!((text.as_str(), action), ("当日截止", Task::Due));
            row.item.block = Some(TimeBlock {
                start,
                end: start + chrono::TimeDelta::hours(1),
            });
            assert_eq!(slot_field(&row, &desk, sort).2, Task::Schedule);
            assert_eq!(slot_field(&row, &desk, ItemSort::Deadline).2, Task::Due);
            row.item.due = day.pred_opt();
            row.overdue = true;
            let (text, _, action) = slot_field(&row, &desk, sort);
            assert_eq!((text.as_str(), action), ("已逾期 1 天", Task::Due));
        }
    }

    #[test]
    fn a_mounted_inspector_owns_the_total_without_hiding_filtered_work() {
        assert_eq!(selection_caption(3, 0, true), None);
        assert_eq!(selection_caption(3, 1, true).as_deref(), Some("隐藏 1 项"));
        assert_eq!(selection_caption(3, 0, false).as_deref(), Some("已选 3 项"));
        assert_eq!(
            selection_caption(3, 1, false).as_deref(),
            Some("已选 3 项 · 隐藏 1 项")
        );
    }

    #[test]
    fn work_codes_use_the_varying_end_of_sequential_ids() {
        assert_eq!(short_code(Id::from_u128(1)), "#0001");
        assert_eq!(short_code(Id::from_u128(0x12345678)), "#5678");
    }

    #[test]
    fn mouse_ranges_are_numbered_in_the_direction_of_travel() {
        assert_eq!(selection_path(3, 1).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!(selection_path(0, 2).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(selection_path(0, 0).collect::<Vec<_>>(), [0]);
    }

    #[test]
    fn local_time_labels_disambiguate_spring_gap_and_repeated_autumn_hour() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::America::New_York;
        for (start, end, label) in [
            (
                "2026-03-08T06:30:00Z",
                "2026-03-08T07:30:00Z",
                "01:30 -05:00–03:30 -04:00 · 实长 60 分",
            ),
            (
                "2026-11-01T05:30:00Z",
                "2026-11-01T06:30:00Z",
                "01:30 -04:00–01:30 -05:00 · 实长 60 分",
            ),
            (
                "2026-11-02T04:30:00Z",
                "2026-11-02T05:30:00Z",
                "23:30–00:30+1",
            ),
        ] {
            let block = TimeBlock {
                start: start.parse().unwrap(),
                end: end.parse().unwrap(),
            };
            assert_eq!(time_label(&desk, block), label);
        }
    }

    #[test]
    fn over_limit_or_missing_rows_require_review_without_deleting_or_splitting_selection() {
        let desk = crate::desk::tests::desk();
        let ids: Vec<_> = (1..=MAX_PLAN_ROWS + 1)
            .map(|n| Id::from_u128(n as u128))
            .collect();
        assert!(
            batch_error(&desk, &ids)
                .unwrap()
                .contains(&MAX_PLAN_ROWS.to_string())
        );
        assert!(batch_error(&desk, &ids[..1]).unwrap().contains("核对"));
        assert_eq!(ids.len(), MAX_PLAN_ROWS + 1);
    }
}
