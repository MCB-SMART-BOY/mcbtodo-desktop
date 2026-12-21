//! One row per work item, including work brought forward from a previous day.
mod actions;
#[cfg(feature = "inbox")]
mod inbox;
use super::*;
use actions::RowTarget;
use chrome::{control, minutes};
#[cfg(feature = "inbox")]
pub(super) use inbox::inbox_indices;
use navigation::scheduled;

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
    if !r.item.status.is_active() {
        row()
            .size(px(18.))
            .justify_center()
            .rounded_full()
            .bg(rgb(colors().muted))
            .child(icon(Icon::Check, colors().bg))
    } else if !r.ready {
        icon(Icon::Lock, colors().amber)
    } else {
        div()
            .size(px(18.))
            .rounded_full()
            .border_1()
            .border_color(rgb(colors().muted))
            .flex_none()
    }
}
pub(super) fn time_label(desk: &Desk, b: TimeBlock) -> String {
    let start = b.start.with_timezone(&desk.zone);
    let end = b.end.with_timezone(&desk.zone);
    let span = (end.date_naive() - start.date_naive()).num_days();
    format!(
        "{}–{}{}",
        start.format("%R"),
        end.format("%R"),
        if span == 0 {
            String::new()
        } else {
            format!("+{span}")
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
            _ => "已完成",
        };
        (r.item.home, group)
    }
}

fn slot_label(r: &Row, desk: &Desk) -> (String, u32) {
    let short_date = |d: chrono::NaiveDate| {
        d.format(if d.year() == desk.view.date.year() {
            "%-m 月 %-d 日"
        } else {
            "%F"
        })
        .to_string()
    };
    if !r.item.status.is_active() {
        return (
            r.item
                .block
                .map(|b| short_date(b.start.with_timezone(&desk.zone).date_naive()))
                .unwrap_or_default(),
            colors().muted,
        );
    }
    if let Some(due) = r.item.due {
        if r.overdue {
            return (
                format!("已逾期 {} 天", (desk.view.date - due).num_days()),
                colors().red,
            );
        }
        if r.item.block.is_none() || (desk.view.date == due && !scheduled(r, desk)) {
            return (
                if due == desk.view.date {
                    "当日截止".into()
                } else {
                    format!("{}截止", short_date(due))
                },
                colors().amber,
            );
        }
    }
    let Some(b) = r.item.block else {
        return ("安排时间".into(), colors().blue);
    };
    let local = b.start.with_timezone(&desk.zone);
    if r.unscheduled {
        return (
            format!("{}  {}", short_date(local.date_naive()), local.format("%R")),
            colors().amber,
        );
    }
    if scheduled(r, desk) && local.date_naive() == desk.view.date {
        (time_label(desk, b), colors().muted)
    } else {
        (
            format!("{}  {}", short_date(local.date_naive()), local.format("%R")),
            colors().muted,
        )
    }
}

impl Workbench {
    pub(super) fn mark_all(&mut self, cx: &mut Context<Self>) {
        if !self.enabled(Task::Multi) {
            return;
        }
        let visible = self.nav.indices(&self.shown);
        self.nav.clear_marks();
        self.nav.marked = visible
            .into_iter()
            .filter_map(|i| {
                let item = &self.shown.view.rows[i].item;
                item.status.is_active().then_some(item.id)
            })
            .collect();
        self.nav.multi = !self.nav.marked.is_empty();
        if !self
            .shown
            .focus
            .is_some_and(|id| self.nav.marked.contains(&id))
            && let Some(&id) = self.nav.marked.first()
        {
            self.select(id, cx);
        }
        cx.notify();
    }
    pub(super) fn shift_selection(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.marked.len() < 2 {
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
        h: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = r.item.id;
        let target = RowTarget::new(self, id);
        let controls = self.row_controls();
        let focused = Some(id) == self.shown.focus;
        let active = r.item.status.is_active();
        let checked = self.nav.marked.iter().position(|&i| i == id);
        let compact = width < 510.;

        let line = row()
            .id(format!("work-{id}"))
            .h(px(h))
            .w_full()
            .pl(px(if self.panels.sidebar && width >= 760. {
                20.
            } else {
                46.
            }))
            .pr(px(46.))
            .gap_0()
            .cursor_pointer()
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
                            for &i in &visible[from.min(to)..=from.max(to)] {
                                let item = &app.shown.view.rows[i].item;
                                if item.status.is_active() && !app.nav.marked.contains(&item.id) {
                                    app.nav.marked.push(item.id);
                                }
                            }
                            app.select(id, cx);
                            return;
                        }
                    }
                    if !app.nav.multi && app.shown.focus != Some(id) {
                        app.toggle_selection(cx);
                    }
                    app.nav.multi = true;
                    app.mark(id, cx);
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
        let mut inside = row()
            .h(px(h - 2.))
            .flex_1()
            .min_w_0()
            .px_2()
            .gap_2()
            .rounded_md()
            .hover(|s| s.bg(rgb(colors().hover)));
        if focused || checked.is_some() {
            inside = inside.bg(rgb(colors().select));
        }
        if self.nav.multi {
            let tick = row()
                .justify_center()
                .flex_none()
                .size(px(21.))
                .border_1()
                .border_color(rgb(if checked.is_some() {
                    colors().blue
                } else {
                    colors().border
                }))
                .bg(rgb(if checked.is_some() {
                    colors().blue
                } else {
                    colors().bg
                }))
                .rounded_sm()
                .text_color(rgb(colors().bg))
                .child(checked.map_or_else(String::new, |i| (i + 1).to_string()));
            inside = if active {
                inside.child(tick)
            } else {
                inside.child(state(r))
            };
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
        let mut label = div()
            .min_w_0()
            .flex_1()
            .truncate()
            .text_size(px(15.))
            .child(r.item.title.clone());
        if !active {
            label = label.line_through().text_color(rgb(colors().muted))
        } else if focused {
            label = label.text_color(rgb(colors().blue))
        }
        let full_title = r.item.title.clone();
        inside = inside.child(label.id(ElementId::named_usize("work-title", n)).tooltip(
            move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(full_title.clone()).build(w, cx)
            },
        ));
        #[cfg(feature = "team")]
        if !compact && let Some(person) = r.item.execution.assignment.executor.as_ref() {
            let performer = team::actor(person, r.item.execution.assigned_by, self.shown.user_id());
            let mut hint = self.members.label(&self.shown, &performer);
            if let Some(last) = r.item.execution.runs.last() {
                hint.push_str(" · ");
                hint.push_str(team::status(last.status));
            }
            inside = inside.child(
                caption(hint)
                    .truncate()
                    .max_w(px((width * 0.29).min(265.)))
                    .text_color(rgb(colors().sky)),
            );
        }
        if !compact && active && !r.ready && waiting(r) > 0 {
            inside = inside.child(
                caption(format!("等 {} 项前置", waiting(r))).text_color(rgb(colors().amber)),
            );
        }
        let (mut label, ink) = slot_label(r, &self.shown);
        let can_schedule = controls && self.enabled_for(Task::Schedule, Some(r));
        if !can_schedule && label == "安排时间" {
            label = "待安排".into();
        }
        if !label.is_empty() {
            let clock = row()
                .justify_end()
                .px_1()
                .h(px(32.))
                .rounded_md()
                .text_size(px(if compact { 13. } else { 14. }))
                .text_color(rgb(if !controls && ink == colors().blue {
                    colors().muted
                } else {
                    ink
                }))
                .child(label);
            inside = if can_schedule {
                inside.child(self.row_shortcut(clock, &target, Task::Schedule, cx))
            } else {
                inside.child(clock)
            };
        }
        self.row_menu(line.child(inside), target, cx)
    }

    fn selection_summary(&self, indices: &[usize], width: f32, cx: &mut Context<Self>) -> Div {
        let rows = &self.shown.view.rows;
        let mut summary = row().flex_none().h(px(46.)).gap_2().px_4();
        let n = self.nav.marked.len();
        let outside = n.saturating_sub(
            indices
                .iter()
                .filter(|&&i| self.nav.marked.contains(&rows[i].item.id))
                .count(),
        );
        summary = summary
            .child(caption(if outside > 0 {
                format!("已选 {n} 项 · 另日 {outside} 项")
            } else {
                format!("已选 {n} 项")
            }))
            .child(div().flex_1());
        let scheduled: Vec<_> = rows
            .iter()
            .filter(|r| self.nav.marked.contains(&r.item.id))
            .filter_map(|r| r.item.block)
            .collect();
        if self.nav.repeat > 0 {
            summary = summary
                .child(mono(format!("扩选 {}", self.nav.repeat)).text_color(rgb(colors().sky)));
        } else if width >= 530. && !scheduled.is_empty() {
            let duration = scheduled
                .iter()
                .map(|b| (b.end - b.start).num_minutes())
                .sum();
            summary = summary.child(caption(format!("已排 {}", minutes(duration))));
        }
        #[cfg(feature = "team")]
        if self.page == Page::Board
            && self.shown.can_write_work()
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
            summary = summary.child(
                control("parallel-agents")
                    .bg(rgb(colors().blue))
                    .text_color(rgb(colors().bg))
                    .child(if n > 1 {
                        "并行运行"
                    } else {
                        "运行 Agent"
                    })
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if Observation::capture(&app.shown) == seen && app.nav.marked == targets {
                            app.submit(Source::Agents(targets.clone()), w, cx);
                        } else {
                            app.error = Some("所选工作已变化，请核对后再运行。".into());
                            cx.notify();
                        }
                    })),
            );
            if width < 620. {
                return summary;
            }
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.page == Page::Board
            && self.can_write()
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
            summary = summary.child(
                primary(button(
                    "parallel-background",
                    if n > 1 {
                        "后台并行…"
                    } else {
                        "后台运行…"
                    },
                ))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.nav.marked == targets {
                        app.request_background(targets.clone(), w, cx);
                    }
                })),
            );
            if width < 670. {
                return summary;
            }
        }
        if self.page == Page::Board && n > 1 && n == scheduled.len() {
            summary = summary.child(
                control("tomorrow")
                    .bg(rgb(colors().blue))
                    .text_color(rgb(colors().bg))
                    .child("整体改期")
                    .on_click(cx.listener(|app, _, w, cx| app.shift_selection(w, cx))),
            );
        }
        if self.page == Page::Board && n > 0 {
            summary = summary.child(
                control("slots")
                    .bg(rgb(colors().select))
                    .text_color(rgb(colors().sky))
                    .child(if n > 1 { "连续排期" } else { "排期" })
                    .on_click(cx.listener(|app, _, w, cx| app.schedule_selection(w, cx))),
            );
        }
        summary
    }

    pub(super) fn work_filter(&self, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        const OPTIONS: &[(Filter, &str)] = &[
            (Filter::All, "全部"),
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
        let selected = OPTIONS.iter().find(|(v, _)| *v == filter).unwrap().1;
        let view = cx.weak_entity();
        div().flex_none().child(
            Button::new("work-filter")
                .label(selected)
                .dropdown_caret(true)
                .small()
                .ghost()
                .tab_stop(false)
                .tooltip("筛选工作项")
                .dropdown_menu(move |mut menu, _, _| {
                    for &(value, label) in OPTIONS {
                        let view = view.clone();
                        menu =
                            menu.item(PopupMenuItem::new(label).checked(value == filter).on_click(
                                move |_, _, cx| {
                                    let _ = view.update(cx, |app, cx| {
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
                    menu
                }),
        )
    }

    #[cfg(not(feature = "inbox"))]
    pub(super) fn item_counts(&self, visible: usize) -> (usize, usize) {
        (visible, self.shown.view.rows.len())
    }

    pub(super) fn agenda(
        &self,
        indices: Vec<usize>,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        #[cfg(not(feature = "inbox"))]
        let _ = height;
        let mut pane = column().flex_1();
        #[cfg(all(feature = "team", target_os = "linux"))]
        if !self.nav.multi
            && self.nav.mode == Mode::Items
            && let Some(status) = self.activity_strip(width, cx)
        {
            pane = pane.child(status);
        }
        if self.nav.multi {
            pane = pane.child(self.selection_summary(&indices, width, cx));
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
            if indices.is_empty() && matches {
                return pane;
            }
        }
        if indices.is_empty() {
            let mut empty = column()
                .flex_1()
                .items_center()
                .justify_center()
                .gap_3()
                .child(title(if self.item_counts(0).1 == 0 {
                    "还没有工作"
                } else {
                    "没有匹配的工作"
                }));
            if self.nav.mode == Mode::Items
                && (!self.nav.query.is_empty() || self.nav.filter != Filter::All)
            {
                empty = empty.child(
                    control("reset-filter")
                        .text_color(rgb(colors().blue))
                        .child("查看全部工作")
                        .on_click(cx.listener(|app, _, w, cx| {
                            if !app.sending && app.form.is_none() {
                                app.nav.filter = Filter::All;
                                app.clear_search(w, cx);
                            }
                        })),
                );
            } else if self.enabled(Task::Add) {
                empty = empty.child(caption("点击「新建工作」记下第一件事。"));
            }
            return pane.child(empty);
        }
        let mut entries = Vec::with_capacity(indices.len());
        let mut previous = None;
        for (n, i) in indices.into_iter().enumerate() {
            if !self.nav.multi {
                let section = self.nav.item_section(&self.shown.view.rows[i]);
                if previous != Some(section) {
                    entries.push((i, None));
                    previous = Some(section);
                }
            }
            entries.push((i, Some(n)));
        }
        pane.child(
            uniform_list(
                "work-list",
                entries.len(),
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|index| {
                            let &(i, n) = entries.get(index)?;
                            let r = app.shown.view.rows.get(i)?;
                            if let Some(n) = n {
                                return Some(app.agenda_row(r, n, width, 46., cx));
                            }
                            let (home, group) = app.nav.item_section(r);
                            let heading = if home == app.shown.scope {
                                group.to_owned()
                            } else {
                                format!("{} · {group}", scope_name(&app.shown, home))
                            };
                            let mut line = row()
                                .px(px(if width < 510. { 20. } else { 36. }))
                                .w_full()
                                .h(px(46.))
                                .pt_3()
                                .child(
                                    div()
                                        .size(px(10.))
                                        .flex_none()
                                        .rounded_full()
                                        .bg(rgb(overview::scope_tone(&app.shown, home).line)),
                                )
                                .child(title(heading).text_size(px(16.)));
                            if width >= 600. {
                                let dates = app.shown.project_dates(home);
                                if !dates.is_empty() {
                                    line = line.child(caption(dates).truncate())
                                }
                            }
                            Some(line.into_any_element())
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.nav.list)
            .flex_1()
            .w_full(),
        )
    }
}
