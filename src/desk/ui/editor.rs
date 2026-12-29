//! Inline editor shared by the schedule, journal, and plan inspector.
//! Picker buttons only change the draft. Save still passes through save_form.
mod availability;
use super::*;
use crate::appearance::layers::Hours;
pub(super) use availability::{DAYS, overlaps};
use availability::{alternatives, combined};
use chrome::control;
use chrono::{NaiveDate, TimeDelta, Timelike, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use mcbtodo_client::model::{edit::parse_start, workspace::WorkItem};

#[derive(Clone, Copy)]
enum Choice {
    Date(NaiveDate),
    Hour(u32),
    Minutes(i64),
    Slot(TimeBlock),
}

pub(super) fn day_step(offset: i64) -> Stateful<Div> {
    let (glyph, label) = if offset < 0 {
        (Icon::Left, "前一天")
    } else {
        (Icon::Right, "后一天")
    };
    control(format!("move-date-{offset}"))
        .px_1()
        .aria_label(label)
        .child(icon(glyph, colors().subtle))
}

pub(super) fn time_choice(label: impl Into<String>, active: bool) -> Stateful<Div> {
    let label = label.into();
    let choice = control(label.clone())
        .flex_1()
        .px_1()
        .aria_label(label.clone())
        .aria_selected(active)
        .child(label);
    if active {
        choice
            .bg(rgb(colors().select))
            .text_color(rgb(colors().info))
    } else {
        choice
    }
}

fn clock_on(day: NaiveDate, time: &str) -> String {
    if time.contains(['T', ' ']) {
        time.into()
    } else {
        format!("{day} {time}")
    }
}

fn adjusted(
    day: NaiveDate,
    a: &str,
    b: &str,
    choice: Choice,
    zone: chrono_tz::Tz,
) -> Option<TimeBlock> {
    if let Choice::Slot(block) = choice {
        return Some(block);
    }
    let a = clock_on(day, a);
    if let Choice::Minutes(n) = choice {
        let start = parse_start(&a, zone).ok()?.to_utc();
        return Some(TimeBlock {
            start,
            end: start.checked_add_signed(TimeDelta::minutes(n))?,
        });
    }
    let span = parse_block(&a, b, zone).ok()?;
    let old = TimeBlock {
        start: span.start_utc(),
        end: span.end_utc(),
    };
    let local = old.start.with_timezone(&zone);
    let date = match choice {
        Choice::Date(d) if d == local.date_naive() => return Some(old),
        Choice::Date(d) => d.and_time(local.time()),
        Choice::Hour(h) => local.date_naive().and_hms_opt(h, 0, 0)?,
        Choice::Minutes(_) | Choice::Slot(_) => unreachable!(),
    };
    place_block(date, Some(old), zone)
}

// Only active work counts towards optional gap suggestions. A concurrent
// appointment is informational and never blocks the user's chosen time.
pub(super) fn reservation(item: &WorkItem, target: Id) -> Option<TimeBlock> {
    if item.id == target || item.inbox || !item.status.is_active() {
        return None;
    }
    item.block
}

/// The occupancy calendar can extend outside the current scope. Resolve
/// names strictly against the visible rows and keep hidden blocks anonymous.
/// Bound the summary so a dense calendar cannot crowd out the confirmation.
pub(super) fn overlap_note(
    work: Id,
    block: TimeBlock,
    occupied: &[(Id, TimeBlock)],
    visible: &[Row],
) -> Option<String> {
    let hits: std::collections::HashSet<_> = occupied
        .iter()
        .filter_map(|(id, other)| overlaps(block, *other).then_some(*id))
        .collect();
    // Segments of the same work must stay disjoint, even when a different
    // concurrent appointment would be valid.
    if hits.contains(&work) {
        return Some("与本工作另一时段重叠，请调整".into());
    }
    if hits.is_empty() {
        return None;
    }
    let labels = visible.iter().filter(|r| hits.contains(&r.item.id));
    let names = labels
        .take(3)
        .map(|r| {
            format!(
                "「{}」{}",
                crate::reading::plain(&r.item.title),
                agenda::short_code(r.item.id)
            )
        })
        .collect::<Vec<_>>();
    if names.is_empty() {
        return Some("另有安排，可并行".into());
    }
    let extra = if names.len() < hits.len() {
        "等安排"
    } else {
        ""
    };
    Some(format!("与{}{extra}重叠，可并行", names.join("、")))
}

// Suggestions can include work not collected at the root.
// Only an unrestricted owner can use a complete inventory for this cursor.
#[derive(Clone, Copy)]
pub(super) struct CalendarItems<'a> {
    visible: &'a [Row],
    pub(super) workspace: Option<&'a [WorkItem]>,
    pub waiting: bool,
}

impl<'a> CalendarItems<'a> {
    fn new(visible: &'a [Row], owner: bool, inventory: Option<&'a [WorkItem]>) -> Self {
        let workspace = inventory.filter(|_| owner);
        Self {
            visible,
            workspace,
            waiting: owner && workspace.is_none(),
        }
    }

    pub(super) fn iter(self) -> impl Iterator<Item = &'a WorkItem> {
        let rows = if self.workspace.is_some() {
            &[]
        } else {
            self.visible
        };
        self.workspace
            .unwrap_or_default()
            .iter()
            .chain(rows.iter().map(|r| &r.item))
    }

    fn busy_blocks(self, except: Option<Id>) -> Vec<TimeBlock> {
        self.iter()
            .filter(|item| Some(item.id) != except && !item.inbox && item.status.is_active())
            .flat_map(|item| item.blocks())
            .collect()
    }

    pub(super) fn occupied(self, work: Id, block: TimeBlock) -> bool {
        self.iter().any(|item| {
            reservation(item, work).is_some() && item.blocks().any(|b| overlaps(b, block))
        })
    }
}

pub(super) fn proposed_time(edit: &Edit, reverse: bool, zone: chrono_tz::Tz) -> Option<TimeBlock> {
    let span = match (edit, reverse) {
        (Edit::Schedule { start, end, .. }, false) => parse_block(start, end, zone).ok()?,
        (
            Edit::Schedule {
                replace: Some(old), ..
            },
            true,
        )
        | (Edit::Unschedule { remove: old, .. }, true) => *old,
        _ => return None,
    };
    Some(TimeBlock {
        start: span.start_utc(),
        end: span.end_utc(),
    })
}

// Single-slot edits leave every other occurrence untouched. Never attach
// this claim to a stale plan whose original slot has disappeared.
pub(super) fn unchanged_segments(
    desk: &Desk,
    blocks: impl IntoIterator<Item = TimeBlock>,
    old: Option<TimeBlock>,
) -> Option<String> {
    let mut found = old.is_none();
    let mut retained = Vec::new();
    for block in blocks {
        if Some(block) == old {
            found = true;
        } else {
            retained.push(format!(
                "{} {}",
                block.start.with_timezone(&desk.zone).format("%F"),
                agenda::time_label(desk, block)
            ));
        }
    }
    (found && !retained.is_empty()).then(|| format!("保持不变的时段 · {}", retained.join(" · ")))
}

/// Vacate the exact old slots before adding their replacements. When moving
/// onto another original slot in this plan, the new occupant must survive.
#[derive(Default)]
struct PlanTimes {
    removed: Vec<(Id, TimeBlock)>,
    added: Vec<(Id, TimeBlock)>,
}

impl PlanTimes {
    fn new(
        rows: &[mcbtodo_client::model::planning::PlanRow],
        editing: Option<usize>,
        zone: chrono_tz::Tz,
    ) -> Self {
        let mut times = Self::default();
        for (i, line) in rows.iter().enumerate() {
            if !line.selected && editing != Some(i) {
                continue;
            }
            if let Some(old) = proposed_time(&line.edit, true, zone) {
                times.removed.push((line.id, old));
            }
            if editing != Some(i)
                && let Some(new) = proposed_time(&line.edit, false, zone)
            {
                times.added.push((line.id, new));
            }
        }
        times
    }

    fn retained(&self, item: &WorkItem) -> impl Iterator<Item = TimeBlock> {
        item.blocks()
            .filter(|&block| !self.removed.contains(&(item.id, block)))
    }
}

// The action is determined by the form, never by local calendar hints.
fn submit_label(kind: FormKind, drafting: bool) -> &'static str {
    match kind {
        #[cfg(feature = "inbox")]
        FormKind::ScheduleInbox(_) => "保存并转换",
        FormKind::Add => "创建工作",
        FormKind::AddAt(_) => "创建后排期",
        FormKind::SetTitle(_) | FormKind::SetDue(_) | FormKind::SetSchedule(_) => "保存草案",
        FormKind::Slots => "创建共享草案",
        FormKind::Rename | FormKind::Due | FormKind::Schedule | FormKind::Segment(_) => {
            if drafting { "保存草案" } else { "保存" }
        }
    }
}

impl Form {
    fn count(&self) -> usize {
        if self.kind == FormKind::Slots {
            self.slots.len()
        } else {
            1
        }
    }
}

impl Workbench {
    pub(super) fn calendar_items(&self) -> CalendarItems<'_> {
        let desk = &self.shown;
        CalendarItems::new(
            &desk.view.rows,
            desk.is_owner() && desk.session_id().is_none(),
            self.room
                .visible_env(desk)
                .filter(|env| env.editable && !self.read_denied && self.offline.is_none())
                .map(|env| env.items.as_slice()),
        )
    }

    #[cfg(feature = "inbox")]
    pub(in crate::desk::ui) fn inbox_default_time(&self, id: Id) -> FormValue {
        let fallback = self.default_time(self.shown.view.date, 1);
        if self.shown.view.date != Utc::now().with_timezone(&self.shown.zone).date_naive() {
            return fallback;
        }
        self.opening_for_day(Some(id)).map_or(fallback, |slot| {
            FormValue::schedule(&self.shown, Some(slot))
        })
    }

    pub(super) fn opening_for_day(&self, id: Option<Id>) -> Option<TimeBlock> {
        let day = self.shown.view.date;
        let zone = self.shown.zone;
        let now = Utc::now();
        let calendar = self.calendar_items();
        if day < now.with_timezone(&zone).date_naive() || calendar.waiting {
            return None;
        }
        let FormValue::Time(start, end) = self.default_time(day, 1) else {
            return None;
        };
        let first = schedule_value(&start, &end, day, zone).ok()?;
        let mut busy = calendar.busy_blocks(id);
        if let Some(target) = id {
            self.time_limits(target, &[], false).restrict(
                zone,
                TimeDelta::zero(),
                TimeDelta::zero(),
                &mut busy,
            );
        }
        alternatives(first, 1, zone, self.preference_layers.hours(), busy, now)
            .slots
            .into_iter()
            .find(|b| b.start.with_timezone(&zone).date_naive() == day)
    }

    pub(super) fn first_time(&self, form: &Form, cx: &Context<Self>) -> Option<TimeBlock> {
        if !form.kind.schedule() {
            return None;
        }
        schedule_value(
            self.field.read(cx).value().trim(),
            self.end.read(cx).value().trim(),
            form.day,
            self.shown.zone,
        )
        .ok()
    }

    // A selected sibling vacates its previous time in the final calendar.
    fn time_options(&self, form: &Form, cx: &mut Context<Self>) -> Option<(Div, Option<Div>)> {
        if form.context != DraftContext::new(&self.shown) {
            return None;
        }
        let first = self.first_time(form, cx)?;
        let count = form.count();
        let run = combined(first, count)?;
        let zone = self.shown.zone;
        let day = first.start.with_timezone(&zone).date_naive();
        let hours = self.preference_layers.hours();
        let outside = !hours.contains(run, zone);
        let calendar = self.calendar_items();
        let mut busy = Vec::new();
        let mut occupied = Vec::new();
        let mut moved = PlanTimes::default();
        let work = match form.kind {
            #[cfg(feature = "inbox")]
            FormKind::ScheduleInbox(id) => id,
            FormKind::Schedule | FormKind::Segment(_) => form.context.focus?,
            FormKind::Slots => *form.slots.first()?,
            FormKind::SetSchedule(index) => {
                let plan = self.shown.plan.as_ref()?;
                moved = PlanTimes::new(&plan.rows, Some(index), zone);
                occupied.extend(moved.added.iter().copied());
                plan.rows.get(index)?.id
            }
            _ => return None,
        };
        let mut originals = Vec::new();
        for item in calendar.iter() {
            if item.id == work || form.slots.contains(&item.id) {
                let previous = match form.kind {
                    FormKind::Segment(original) => original,
                    FormKind::SetSchedule(index) => {
                        proposed_time(&self.shown.plan.as_ref()?.rows[index].edit, true, zone)
                    }
                    _ => item.block,
                };
                originals.extend(previous);
                occupied.extend(
                    moved
                        .retained(item)
                        .filter(|b| Some(*b) != previous)
                        .map(|b| (item.id, b)),
                );
            } else if reservation(item, work).is_some() {
                occupied.extend(moved.retained(item).map(|b| (item.id, b)));
            }
        }
        busy.extend(occupied.iter().map(|&(_, b)| b));
        let mut risks = Vec::new();
        let mut bounds = Vec::new();
        let selected = if form.slots.is_empty() {
            std::slice::from_ref(&work)
        } else {
            &form.slots
        };
        let mut slot = first;
        for (i, &id) in selected.iter().enumerate() {
            let limits = self.time_limits(id, selected, form.kind.plan_row().is_some());
            let mut notes = limits.notes(Some(slot), zone, &self.shown.view.rows);
            notes.extend(overlap_note(id, slot, &occupied, &self.shown.view.rows));
            if !notes.is_empty() {
                let label = if count > 1 {
                    format!("第 {} 项 · ", i + 1)
                } else {
                    String::new()
                };
                risks.push(format!("{label}{}", notes.join("，")));
            }
            bounds.extend(limits.notes(None, zone, &self.shown.view.rows));
            limits.restrict(zone, slot.start - run.start, run.end - slot.end, &mut busy);
            slot.start = slot.end;
            slot.end = slot.start.checked_add_signed(first.end - first.start)?;
        }
        bounds.sort();
        bounds.dedup();
        let now = Utc::now();
        let original = count == 1 && originals.contains(&first);
        let past = first.start < now && !original;
        if risks.is_empty() && !outside && !past && !original && !calendar.waiting {
            return None;
        }
        let mut options = column().flex_none().gap_1();
        for risk in &risks {
            options = options.child(
                caption(risk.clone())
                    .whitespace_normal()
                    .text_color(rgb(colors().amber)),
            );
        }
        if outside {
            options = options.child(caption(format!(
                "所选时间在偏好时段 {} 之外。",
                hours.label()
            )));
        }
        if past {
            options =
                options.child(caption("所选的开始时间已过。").text_color(rgb(colors().amber)));
        }
        if calendar.waiting {
            return Some((
                options.child(caption("工作区日程还未同步，暂不推荐空档。")),
                None,
            ));
        }
        // Don't suggest "moving" the work to its own original time.
        busy.extend(originals);
        let suggestions = alternatives(first, count, zone, hours, busy, now);
        if suggestions.slots.is_empty() {
            let limits = if risks.is_empty() && !bounds.is_empty() {
                format!("{}。", bounds.join("，"))
            } else {
                String::new()
            };
            return Some((
                options.child(caption(format!("{limits}偏好时段内暂无其他推荐空档。"))),
                None,
            ));
        }
        if day >= now.with_timezone(&zone).date_naive()
            && risks.is_empty()
            && suggestions.longest < run.end - run.start
            && suggestions.longest.num_minutes() > 0
        {
            options = options.child(caption(format!(
                "所选日最长空档 {} 分钟。",
                suggestions.longest.num_minutes()
            )));
        }
        let source = if calendar.workspace.is_some() {
            "可选空档 · 工作区"
        } else {
            "可选空档 · 仅当前范围"
        };
        let notices = options;
        let mut options = column().flex_none().gap_1().child(caption(source).mt_1());
        for slot in suggestions.slots {
            let date = slot.start.with_timezone(&zone);
            let label = format!(
                "{} 周{}  {}",
                date.format("%m/%d"),
                WEEK[date.weekday().num_days_from_monday() as usize],
                agenda::time_label(&self.shown, combined(slot, count)?)
            );
            options =
                options.child(
                    row()
                        .id(format!("slot-{}", slot.start.timestamp()))
                        .h(px(32.))
                        .rounded_md()
                        .px_1()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(div().flex_1().text_size(px(13.)).child(label))
                        .child(caption("选用").text_color(rgb(colors().accent)))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.choose_time(Choice::Slot(slot), w, cx)
                        })),
                );
        }
        Some((notices, Some(options)))
    }

    fn choose_time(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        let Some(form) = &mut self.form else { return };
        self.error = None;
        if form.kind.due()
            && let Choice::Date(day) = choice
        {
            self.field
                .update(cx, |s, cx| s.set_value(day.to_string(), w, cx));
        } else if form.kind.schedule() {
            let Some(block) = adjusted(
                form.day,
                self.field.read(cx).value().trim(),
                self.end.read(cx).value().trim(),
                choice,
                self.shown.zone,
            ) else {
                self.error = Some(
                    "请检查开始和结束时间。遇到夏令时切换，请换一个时间或指定时区偏移。".into(),
                );
                cx.notify();
                return;
            };
            let FormValue::Time(start, end) = FormValue::schedule(&self.shown, Some(block)) else {
                unreachable!()
            };
            form.day = block.start.with_timezone(&self.shown.zone).date_naive();
            self.field.update(cx, |s, cx| s.set_value(start, w, cx));
            self.end.update(cx, |s, cx| s.set_value(end, w, cx));
        }
        // A pointer click can take focus off both inputs. Keep Enter bound to
        // this form even when the last edit came from a date or time choice.
        self.field.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }

    fn date_choices(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let text = self.field.read(cx).value();
        let zone = self.shown.zone;
        let day = if form.kind.schedule() {
            parse_start(&clock_on(form.day, text.trim()), zone)
                .ok()
                .map(|t| t.date_naive())
        } else {
            text.trim().parse().ok()
        }
        .unwrap_or(form.day);
        let today = Utc::now().with_timezone(&zone).date_naive();
        let arrow = |offset: i64, cx: &mut Context<Self>| {
            day_step(offset).on_click(cx.listener(move |app, _, w, cx| {
                if let Some(d) = day.checked_add_signed(TimeDelta::days(offset)) {
                    app.choose_time(Choice::Date(d), w, cx);
                }
            }))
        };
        let mut shortcuts = row().gap_1();
        for (days, label) in [(0, "今天"), (1, "明天"), (7, "+7 天")] {
            let anchor = if days == 7 { day } else { today };
            let Some(d) = anchor.checked_add_signed(TimeDelta::days(days)) else {
                continue;
            };
            let pick = time_choice(label, day == d)
                .tooltip(move |w, cx| calendar::hover_note(&format!("切换到 {d}")).build(w, cx))
                .on_click(
                    cx.listener(move |app, _, w, cx| app.choose_time(Choice::Date(d), w, cx)),
                );
            shortcuts = shortcuts.child(pick);
        }
        column()
            .gap_1()
            .child(
                row()
                    .gap_0()
                    .child(arrow(-1, cx))
                    .child(div().flex_1().text_center().child(format!(
                        "{}  周{}",
                        day.format("%Y/%m/%d"),
                        WEEK[day.weekday().num_days_from_monday() as usize]
                    )))
                    .child(arrow(1, cx)),
            )
            .child(shortcuts)
    }

    fn clock_choices(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let zone = self.shown.zone;
        let span = parse_block(
            &clock_on(form.day, self.field.read(cx).value().trim()),
            self.end.read(cx).value().trim(),
            zone,
        )
        .ok();
        let mut start = row().gap_1();
        let mut has_start = false;
        let mut length = row().gap_1();

        let pick = |label: String, choice, selected: bool, cx: &mut Context<Self>| {
            time_choice(label, selected)
                .px_0()
                .on_click(cx.listener(move |app, _, w, cx| app.choose_time(choice, w, cx)))
        };
        // Common times are direct editing shortcuts, not gap suggestions.
        let target = form.kind.inbox_target().or(form
            .context
            .focus
            .filter(|_| matches!(form.kind, FormKind::Schedule | FormKind::Segment(_))));
        let limits = target.map(|id| self.time_limits(id, &[], false));
        for hour in [9, 10, 14, 16] {
            let Some(work) = target else {
                break;
            };
            let Some(block) = adjusted(
                form.day,
                self.field.read(cx).value().trim(),
                self.end.read(cx).value().trim(),
                Choice::Hour(hour),
                zone,
            ) else {
                continue;
            };
            if limits.is_some_and(|limits| !limits.allows(block, zone))
                || block.start < Utc::now()
                || self.selected().is_some_and(|row| {
                    row.item.id == work && row.item.blocks().any(|b| overlaps(b, block))
                })
            {
                continue;
            }
            has_start = true;
            let time = format!("{hour:02}:00");
            start = start.child(pick(
                time,
                Choice::Hour(hour),
                span.as_ref()
                    .is_some_and(|s| s.start().hour() == hour && s.start().minute() == 0),
                cx,
            ));
        }
        for n in [15, 30, 60, 90] {
            length = length.child(pick(
                format!("{n} 分"),
                Choice::Minutes(n),
                span.as_ref()
                    .is_some_and(|s| s.end_utc() - s.start_utc() == TimeDelta::minutes(n)),
                cx,
            ));
        }
        column()
            .gap_1()
            .children(has_start.then(|| caption("常用时间")))
            .children(has_start.then_some(start))
            .child(caption("时长").mt_1())
            .child(length)
    }

    pub(super) fn create_dialog(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let heading = pane::header("新建工作").child(
            control("close-create")
                .aria_label("取消新建工作")
                .child(icon(Icon::Close, colors().muted))
                .on_click(cx.listener(|app, _, w, cx| app.cancel_form(w, cx))),
        );
        let mut panel = column()
            .id("create-fields")
            .overflow_y_scroll()
            .px_4()
            .gap_2()
            .child(caption("工作标题"))
            .child(self.edit_input(&self.field, "工作标题".into(), 0))
            .child(pane::fact(
                "实际归属",
                scope_caption(&self.shown, self.shown.scope),
            ));
        if self.nav.filtering() {
            let hidden = self
                .schedule()
                .homes
                .is_some_and(|ids| !ids.contains(&self.shown.scope));
            let hint = if hidden {
                "工作将建在筛选范围外。创建后可点「显示这项工作」，或先取消并切换到目标范围。"
            } else {
                "日程筛选不改变工作归属。"
            };
            panel = panel.child(caption(hint));
        }
        if self.shown.scope != self.shown.view.cursor.root
            && self.shown.is_owner()
            && self.shown.session_id().is_none()
        {
            panel = panel.child(caption("创建后可在详情中收录到根范围，共用同一条日程。"));
        }
        if let FormKind::AddAt(at) = form.kind {
            panel = panel
                .child(caption(format!(
                    "拟安排 {} · {}",
                    at.start
                        .with_timezone(&self.shown.zone)
                        .format("%F %H:%M %:z"),
                    self.shown.zone
                )))
                .child(caption(
                    "先创建工作，再确认时段。取消第二步会保留未排期的工作。",
                ));
        }
        if let Some(error) = &self.error {
            panel = panel.child(
                caption(error.clone())
                    .text_color(rgb(colors().red))
                    .flex_none(),
            );
        }
        dialog_overlay(
            dialog_surface("create-work")
                .p_0()
                .overflow_hidden()
                .child(heading)
                .child(panel)
                .child(pane::footer().child(self.form_actions(
                    form,
                    submit_label(form.kind, form.context.drafting),
                    cx,
                ))),
        )
    }

    pub(super) fn resume_created(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.resume_created_id() != Some(id)
            || !self.workspace_available()
            || !self.shell_ready(cx)
        {
            return;
        }
        let Some(at) = self.panels.created_slot.as_ref().map(|offer| offer.at) else {
            return;
        };
        self.nav.ranges.include_created_home(&self.shown);
        #[cfg(feature = "team")]
        {
            self.nav.week_executor = None;
        }
        self.nav.filter = Filter::All;
        self.clear_search(w, cx);
        self.sync_schedule();
        self.select(id, cx);
        self.nav.reveal_cursor(&self.shown);
        self.offer_created_slot((id, at), w, cx);
    }

    fn form_actions(&self, form: &Form, submit: &'static str, cx: &mut Context<Self>) -> Div {
        let (cancel, label, save) = if form.kind.adding() {
            ("cancel-create", "取消", "save-create")
        } else if form.kind.inbox_target().is_some() {
            ("cancel-edit", "保留收件", "save-edit")
        } else if self.scheduling_creation(form) {
            ("cancel-edit", "暂不排期，保留工作", "save-edit")
        } else {
            ("cancel-edit", "放弃编辑", "save-edit")
        };
        row()
            .min_w_0()
            .w_full()
            .flex_wrap()
            .justify_end()
            .child(
                button(cancel, label)
                    .aria_label(format!("{label} Esc"))
                    .on_click(cx.listener(|app, _, w, cx| app.cancel_form(w, cx))),
            )
            .child(primary_button(save, submit).on_click(cx.listener(
                |app, event: &gpui_kit::ClickEvent, w, cx| {
                    if event.click_count() == 1 {
                        app.save_form(w, cx);
                    }
                },
            )))
    }

    fn edit_input(&self, state: &Entity<InputState>, label: String, i: isize) -> impl IntoElement {
        Input::new(state)
            .aria_label(label)
            .tab_index(i)
            .disabled(!self.can_write())
            .w_full()
            .h(px(38.))
            .bg(rgb(colors().field))
    }

    pub(super) fn edit_form(&self, form: &Form, width: f32, cx: &mut Context<Self>) -> Div {
        let quick = form.kind.schedule() || form.kind.due();
        let entry = |state: &Entity<InputState>, label: String, i| {
            div()
                .flex_1()
                .min_w_0()
                .child(self.edit_input(state, label, i))
        };
        let mut panel = column().flex_none().gap_3();
        let mut heading = row().child(title(form.caption.clone()).text_size(px(15.)));
        if form.kind.schedule() {
            heading = heading.child(caption(self.shown.zone.to_string()).truncate());
        }
        panel = panel.child(heading);
        if form.kind.inbox_target().is_some() {
            panel = panel
                .child(caption("保存并转换后，这条收件才会成为已排期的工作。").whitespace_normal());
        } else if self.scheduling_creation(form) {
            panel = panel.child(
                caption(format!(
                    "已保存在 {}，尚未排期。",
                    scope_caption(&self.shown, self.shown.scope)
                ))
                .whitespace_normal(),
            );
        }
        if quick {
            panel = panel.child(self.date_choices(form, cx));
        }
        if form.kind == FormKind::Slots {
            panel = panel.child(
                caption("按序等长排列。先创建共享草案，采纳后才改变日程。").whitespace_normal(),
            );
        }
        let inputs = if form.kind.schedule() {
            let field = |name: &'static str, state, tab| {
                row()
                    .min_w_0()
                    .when(width >= 520., |v| v.flex_1())
                    .child(caption(name))
                    .child(entry(state, name.into(), tab))
            };
            let fields = if width >= 520. {
                row()
            } else {
                column().gap_1()
            };
            fields
                .flex_none()
                .child(field("开始", &self.field, 0))
                .child(field("结束", &self.end, 1))
        } else {
            row().child(entry(&self.field, form.caption.clone(), 0))
        };
        // Show constraints before committing, without pushing the primary
        // action below the list of alternative time slots.
        let (notices, alternatives) = self.time_options(form, cx).unzip();
        panel = panel.child(inputs);
        if quick && form.kind.schedule() {
            panel = panel.child(self.clock_choices(form, cx));
        }
        let retained = if let FormKind::Segment(old) = form.kind
            && form.context == DraftContext::new(&self.shown)
            && let Some(work) = self.selected()
        {
            unchanged_segments(&self.shown, work.item.blocks(), old)
        } else {
            None
        };
        if form.kind == FormKind::Slots {
            let first = self.first_time(form, cx);
            panel = panel.child(self.selection_overview(&form.slots, first, true, cx));
        }
        panel
            .children(retained.map(|label| caption(label).whitespace_normal().flex_none()))
            .children(notices)
            .children(alternatives.flatten())
            .children(form.kind.schedule().then(|| {
                caption(format!(
                    "工作区偏好 {} · 可在设置中修改",
                    self.preference_layers.hours().label()
                ))
                .whitespace_normal()
                .text_size(px(11.))
            }))
    }

    // Buttons belong to the pane, never to the scrolling form. The same
    // guard is enforced on keyboard submission and on pointer activation.
    pub(super) fn edit_footer(&self, form: &Form, cx: &mut Context<Self>) -> Div {
        let mut footer = pane::footer()
            .flex_col()
            .items_stretch()
            .justify_center()
            .gap_1();
        let mut submit = submit_label(form.kind, form.context.drafting);
        if let Some(first) = self.first_time(form, cx) {
            let slot = |b: TimeBlock| {
                format!(
                    "{} {}",
                    b.start.with_timezone(&self.shown.zone).format("%m/%d"),
                    agenda::time_label(&self.shown, b)
                )
            };
            if form.kind == FormKind::Slots {
                let changed = form.changed_durations(&self.shown, first);
                if changed > 0 {
                    let confirmed = self.nav.confirmed_slot == Some(first);
                    submit = if confirmed {
                        "确认创建草案"
                    } else {
                        "核对时长"
                    };
                    let note = if confirmed {
                        format!(
                            "确认将 {changed} 项改为每项 {}？",
                            chrome::minutes((first.end - first.start).num_minutes())
                        )
                    } else {
                        format!("{changed} 项时长会改变，请核对预览。")
                    };
                    footer = footer.child(
                        caption(note)
                            .whitespace_normal()
                            .text_color(rgb(colors().amber)),
                    );
                }
            } else if let Some(id) = form.kind.inbox_target().or(form
                .context
                .focus
                .filter(|_| form.kind == FormKind::Schedule))
            {
                let slot_label = self
                    .shown
                    .view
                    .rows
                    .iter()
                    .find(|r| r.item.id == id)
                    .and_then(|r| r.item.block)
                    .map(|old| format!("原 {}", slot(old)));
                let collision = self.calendar_items().occupied(id, first);
                let warning = !self
                    .time_limits(id, &[], false)
                    .allows(first, self.shown.zone);
                let mut labels = Vec::new();
                labels.extend(slot_label);
                if collision {
                    labels.push("存在重叠".into());
                }
                if warning {
                    labels.push("有排期提醒".into());
                }
                if !labels.is_empty() {
                    footer =
                        footer.child(caption(labels.join(" · ")).whitespace_normal().text_color(
                            rgb(if collision || warning {
                                colors().amber
                            } else {
                                colors().muted
                            }),
                        ));
                }
            }
        }
        let actions = self.form_actions(form, submit, cx);
        footer.child(
            row()
                .min_w_0()
                .child(actions.flex_1())
                .when(form.page != Page::Review, |bar| {
                    bar.child(self.details_toggle(true, cx))
                }),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::WorkItemStatus;

    #[test]
    fn retained_slot_labels_match_the_selected_occurrence_in_a_repeated_hour() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::America::New_York;
        let first = TimeBlock {
            start: "2026-11-01T01:00:00-04:00".parse().unwrap(),
            end: "2026-11-01T01:30:00-04:00".parse().unwrap(),
        };
        let second = TimeBlock {
            start: first.start + TimeDelta::hours(1),
            end: first.end + TimeDelta::hours(1),
        };
        let labels = |old| unchanged_segments(&desk, [first, second], old);
        let moved = labels(Some(second)).unwrap();
        assert!(moved.contains("2026-11-01 01:00–01:30 -04:00"));
        assert!(!moved.contains("-05:00"));
        let appended = labels(None).unwrap();
        assert!(appended.contains("-04:00") && appended.contains("-05:00"));
        assert!(unchanged_segments(&desk, [first], Some(first)).is_none());
        assert!(unchanged_segments(&desk, [first], Some(second)).is_none());
    }

    #[test]
    fn collision_summary_disambiguates_names_without_revealing_hidden_work() {
        let mut rows = graph::tests::fixture(3, &[]);
        rows[0].item.title = "会议".into();
        rows[1].item.title = "会议".into();
        rows[2].item.title = "不可见".into();
        let block = TimeBlock {
            start: "2026-12-19T09:00:00Z".parse().unwrap(),
            end: "2026-12-19T10:00:00Z".parse().unwrap(),
        };
        let busy = rows.iter().map(|r| (r.item.id, block)).collect::<Vec<_>>();
        let work = Id::new_v4();
        assert_eq!(
            overlap_note(rows[0].item.id, block, &busy, &rows).as_deref(),
            Some("与本工作另一时段重叠，请调整")
        );
        let note = overlap_note(work, block, &busy, &rows[..2]).unwrap();
        assert!(note.contains("#0001") && note.contains("#0002"));
        assert!(!note.contains("不可见") && !note.contains("#0003"));
        assert_eq!(
            overlap_note(work, block, &busy, &[]).as_deref(),
            Some("另有安排，可并行")
        );
        assert_eq!(overlap_note(work, block, &[], &rows), None);
        rows[0].item.title = "**会议**".into();
        rows[1].item.title = "[会议](file:///missing)".into();
        let marked = overlap_note(work, block, &busy, &rows[..2]).unwrap();
        assert_eq!(marked, note);
        assert_eq!(rows[0].item.title, "**会议**");
    }

    #[test]
    fn only_active_scheduled_work_other_than_the_target_reserves_time() {
        let target = Id::from_u128(2);
        let block = TimeBlock {
            start: "2026-12-21T00:30:00Z".parse().unwrap(),
            end: "2026-12-21T02:00:00Z".parse().unwrap(),
        };
        let mut item = WorkItem {
            extra_blocks: vec![],
            execution: Default::default(),
            id: Id::from_u128(1),
            home: Id::from_u128(3),
            rev: 1,
            title: "前置工作".into(),
            status: WorkItemStatus::Todo,
            inbox: false,
            due: None,
            block: Some(block),
        };
        assert_eq!(reservation(&item, item.id), None);
        assert_eq!(reservation(&item, target), Some(block));
        let second = TimeBlock {
            start: block.start + TimeDelta::days(1),
            end: block.end + TimeDelta::days(1),
        };
        item.extra_blocks.push(second);
        let inventory = [item.clone()];
        let owner = CalendarItems::new(&[], true, Some(&inventory));
        assert_eq!(owner.busy_blocks(Some(target)), [block, second]);
        assert!(owner.busy_blocks(Some(item.id)).is_empty());
        assert!(owner.occupied(target, second));
        assert!(owner.occupied(target, block));
        assert!(!owner.occupied(item.id, block));
        let restricted = CalendarItems::new(&[], false, Some(&inventory));
        assert!(!restricted.occupied(target, block));
        assert!(CalendarItems::new(&[], true, None).waiting);
        item.inbox = true;
        assert_eq!(reservation(&item, target), None);
        item.inbox = false;
        item.status = WorkItemStatus::Completed;
        assert_eq!(reservation(&item, target), None);
        item.status = WorkItemStatus::InProgress;
        assert_eq!(reservation(&item, target), Some(block));
    }

    #[test]
    fn previews_check_the_resulting_time_for_forward_and_reverse_actions() {
        let zone = chrono_tz::Asia::Shanghai;
        let old = parse_block("2026-12-21 22:30", "23:30", zone).unwrap();
        let edit = Edit::Schedule {
            target: "task".into(),
            revision: None,
            start: "2026-12-22 08:00".into(),
            end: "09:00".into(),
            replace: Some(old),
            preview: false,
        };
        let hours = Hours::default();
        assert!(hours.contains(proposed_time(&edit, false, zone).unwrap(), zone));
        assert!(!hours.contains(proposed_time(&edit, true, zone).unwrap(), zone));
        let unschedule = Edit::Unschedule {
            target: "task".into(),
            revision: None,
            remove: old,
        };
        assert_eq!(proposed_time(&unschedule, false, zone), None);
        assert_eq!(
            proposed_time(&unschedule, true, zone),
            proposed_time(&edit, true, zone)
        );
    }

    #[test]
    fn week_creation_sends_only_the_title_until_a_new_object_is_acknowledged() {
        let desk = crate::desk::tests::desk();
        let at = place_block(
            desk.view.date.and_hms_opt(10, 30, 0).unwrap(),
            None,
            desk.zone,
        )
        .unwrap();
        let form = Form {
            caption: String::new(),
            day: desk.view.date,
            kind: FormKind::AddAt(at),
            context: DraftContext::new(&desk),
            slots: Vec::new(),
            page: Page::Board,
        };
        assert!(form.kind.adding());
        assert!(!form.kind.schedule());
        assert_eq!(submit_label(form.kind, form.context.drafting), "创建后排期");
        let Source::Form(action) = form.submission(" 同名 ", "12:00", desk.zone).unwrap() else {
            panic!("a week slot may only ask to create the item");
        };
        assert_eq!(action, DeskAction::Add("同名".into()));
        assert!(form.submission("", "", desk.zone).is_err());
        assert_eq!(form.created_slot(&desk, &desk), None);
    }

    #[test]
    fn schedule_labels_distinguish_direct_changes_from_shared_drafts() {
        assert_eq!(submit_label(FormKind::Schedule, false), "保存");
        assert_eq!(submit_label(FormKind::Schedule, true), "保存草案");
        assert_eq!(submit_label(FormKind::Segment(None), true), "保存草案");
        assert_eq!(submit_label(FormKind::Slots, false), "创建共享草案");
        assert_eq!(submit_label(FormKind::SetSchedule(0), false), "保存草案");
    }

    #[test]
    fn optional_gaps_never_replace_a_parallel_slot_outside_preferred_hours() {
        let mut desk = crate::desk::tests::desk();
        let id = Id::from_u128(12);
        desk.focus = Some(id);
        let form = Form {
            page: Page::Board,
            slots: vec![],
            caption: String::new(),
            kind: FormKind::Schedule,
            context: DraftContext::new(&desk),
            day: desk.view.date,
        };
        let chosen = schedule_value("23:15", "23:45", form.day, desk.zone).unwrap();
        let other = schedule_value("23:00", "23:30", form.day, desk.zone).unwrap();
        let hours = Hours::default();
        assert!(!hours.contains(chosen, desk.zone));
        assert!(overlaps(other, chosen));
        let gaps = alternatives(chosen, 1, desk.zone, hours, vec![other], other.start);
        assert!(!gaps.slots.is_empty());
        assert!(!gaps.slots.contains(&chosen));
        let Source::Form(DeskAction::Schedule { start, end }) =
            form.submission("23:15", "23:45", desk.zone).unwrap()
        else {
            panic!("an ordinary schedule should save directly");
        };
        assert_eq!(start, chosen.start.to_rfc3339());
        assert_eq!(end, chosen.end.to_rfc3339());

        #[cfg(feature = "inbox")]
        {
            let inbox = Form {
                kind: FormKind::ScheduleInbox(id),
                ..form
            };
            assert_eq!(
                submit_label(inbox.kind, inbox.context.drafting),
                "保存并转换"
            );
            let Source::Inbox(
                _,
                InboxAction::File {
                    id: filed,
                    schedule,
                },
            ) = inbox.submission("23:15", "23:45", desk.zone).unwrap()
            else {
                panic!("filing and scheduling should stay atomic");
            };
            assert_eq!(filed, id);
            assert_eq!(schedule, Some(chosen));
        }
    }

    #[test]
    fn presets_follow_the_edited_start_and_keep_elapsed_time_across_midnight() {
        let zone = chrono_tz::Asia::Shanghai;
        let day = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let extended = adjusted(day, "23:45", "", Choice::Minutes(30), zone).unwrap();
        assert_eq!(
            extended.end.with_timezone(&zone).naive_local(),
            day.succ_opt().unwrap().and_hms_opt(0, 15, 0).unwrap()
        );
        let moved = adjusted(
            day,
            "2027-01-02 23:45",
            "2027-01-03 00:15",
            Choice::Date(day),
            zone,
        )
        .unwrap();
        assert_eq!(extended, moved);
        assert!(adjusted(day, "bad", "10:00", Choice::Date(day), zone).is_none());
    }
    #[test]
    fn picker_never_guesses_a_nonexistent_or_repeated_hour() {
        let zone = chrono_tz::America::New_York;
        for (month, day, hour) in [(3, 8, "02:30"), (11, 1, "01:30")] {
            let target = NaiveDate::from_ymd_opt(2026, month, day).unwrap();
            assert!(
                adjusted(
                    target.pred_opt().unwrap(),
                    hour,
                    "03:30",
                    Choice::Date(target),
                    zone
                )
                .is_none()
            );
        }
    }
}
