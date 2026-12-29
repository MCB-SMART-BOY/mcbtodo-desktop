//! Personal reminders live in this window only. They do not grant access,
//! edit calendar data or register another operating-system notification.
mod state;
use super::*;
use chrono::{DateTime, TimeDelta, Utc};
use gpui_kit::{component::tooltip::Tooltip, prelude::FluentBuilder as _};
pub(in crate::desk) use state::State;
use state::{Slot, Watch};

#[derive(Clone, Copy)]
enum Action {
    Inspect,
    Locate,
    Edit,
    Before(i64),
    Later(i64),
    Dismiss,
}

fn local_time(desk: &Desk, instant: DateTime<Utc>, now: DateTime<Utc>) -> String {
    use chrono::TimeZone as _;
    let time = instant.with_timezone(&desk.zone);
    let today = now.with_timezone(&desk.zone).date_naive();
    let format = if time.date_naive() == today {
        "%H:%M"
    } else if time.year() != today.year() {
        "%Y/%m/%d %H:%M"
    } else {
        "%m/%d %H:%M"
    };
    let mut text = time.format(format).to_string();
    if matches!(
        desk.zone.from_local_datetime(&time.naive_local()),
        chrono::LocalResult::Ambiguous(..)
    ) {
        text.push_str(&time.format(" %:z").to_string());
    }
    text
}

fn when(desk: &Desk, block: TimeBlock) -> String {
    let start = block.start.with_timezone(&desk.zone);
    format!(
        "{} 周{}  {}",
        start.format("%Y/%m/%d"),
        ["一", "二", "三", "四", "五", "六", "日"][start.weekday().num_days_from_monday() as usize],
        agenda::time_label(desk, block)
    )
}

impl Workbench {
    fn reminders_available(&self) -> bool {
        self.page == Page::Board
            && !self.nav.in_inbox()
            && self.nav.mode != Mode::Graph
            && !self.read_denied
            && self.offline.is_none()
            && !self.shown.confirm
            && self.form.is_none()
            && !self.nav.multi
            && self.shown.write_status() == WriteStatus::Ready
    }

    pub(in crate::desk) fn reminders_open(&self) -> bool {
        let state = &self.panels.reminders;
        state.open && state.belongs_to(&self.shown) && self.reminders_available()
    }

    pub(super) fn close_reminders(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panels.reminders.close() {
            cx.notify();
            return true;
        }
        false
    }

    pub(super) fn has_reminder(&self, id: Id, block: TimeBlock) -> bool {
        !self.read_denied
            && self.offline.is_none()
            && self
                .panels
                .reminders
                .watch(&self.shown, Slot { id, block })
                .is_some()
    }

    fn reminder_selection(&self) -> Option<Slot> {
        let row = self.selected()?;
        let id = row.item.id;
        if self.nav.preview(id)
            || self.nav.calendar_details != navigation::CalendarDetails::Work
            || row.item.inbox
            || !row.item.status.is_active()
        {
            return None;
        }
        // Keep the exact interval even if it just disappeared. The panel
        // then explains the stale selection instead of picking its sibling.
        let block = self
            .panels
            .segment_focus
            .filter(|(owner, _)| *owner == id)
            .map(|(_, block)| block)
            .or_else(|| row.item.blocks().find(|b| b.end > Utc::now()))
            .or(row.item.block)?;
        Some(Slot { id, block })
    }

    pub(super) fn reminder_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.reminder_bell(None, cx)
    }

    pub(super) fn segment_reminder_button(
        &self,
        id: Id,
        block: TimeBlock,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.reminder_bell(Some(Slot { id, block }), cx)
    }

    fn reminder_bell(&self, target: Option<Slot>, cx: &mut Context<Self>) -> Stateful<Div> {
        let seen = Observation::capture(&self.shown);
        let watches = self
            .panels
            .reminders
            .watches(&self.shown)
            .iter()
            .filter(|w| target.is_none_or(|s| w.slot == s));
        let available = self.reminders_available();
        let armed = watches.clone().next().is_some();
        let due = watches.filter(|w| w.due).count();
        let id = if target.is_some() {
            "segment-reminder"
        } else {
            "schedule-reminders"
        };
        let hint = if !available {
            "请先结束编辑或多选，再查看提醒".to_owned()
        } else if target.is_some() {
            if armed {
                "查看本段提醒"
            } else {
                "提醒我 · 仅本窗口"
            }
            .to_owned()
        } else if due > 0 {
            format!("日程提醒 · {due} 项已到时间")
        } else {
            "日程提醒 · 仅本窗口".to_owned()
        };
        control(id)
            .debug_selector(move || id.into())
            .aria_label(hint.clone())
            .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx))
            .relative()
            .size(px(if cfg!(target_os = "android") {
                44.
            } else {
                34.
            }))
            .p_0()
            .child(icon(
                Icon::Bell,
                if !available {
                    colors().muted
                } else if due > 0 {
                    colors().amber
                } else {
                    colors().subtle
                },
            ))
            .when(available && armed, |r| {
                r.child(
                    div()
                        .absolute()
                        .top(px(4.))
                        .right(px(4.))
                        .size(px(7.))
                        .rounded_full()
                        .bg(rgb(if due > 0 {
                            colors().amber
                        } else {
                            colors().accent
                        })),
                )
            })
            .on_click(cx.listener(move |a, _, w, cx| {
                if let Some(slot) = target {
                    // The detail card owns this click. Never fall back to
                    // another segment if its snapshot has been replaced.
                    if !seen.is_current(&a.shown)
                        || slot.row(&a.shown).is_none()
                        || a.nav.preview(slot.id)
                    {
                        return;
                    }
                } else {
                    cx.stop_propagation();
                }
                if a.close_reminders(cx)
                    || !a.reminders_available()
                    || !a.shell_ready(cx)
                    || a.sending
                    || a.room.editing()
                    || a.nav.shift.is_some()
                {
                    return;
                }
                let slot = target.or_else(|| a.reminder_selection());
                a.panels.reminders.open(&a.shown, slot);
                w.focus(&a.focus, cx);
                cx.notify();
            }))
    }

    fn act_on_reminder(
        &mut self,
        seen: &Observation,
        slot: Slot,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.reminders_open()
            || !seen.is_current(&self.shown)
            || slot.row(&self.shown).is_none()
            || self.sending
            || self.nav.shift.is_some()
            || self.room.editing()
        {
            self.close_reminders(cx);
            return;
        }
        let now = Utc::now();
        let state = &mut self.panels.reminders;
        let at = match action {
            Action::Inspect => {
                state.focus = Some(slot);
                state.later = false;
                cx.notify();
                return;
            }
            Action::Locate => {
                self.close_reminders(cx);
                self.locate_work(slot.id, Some(slot.block), w, cx);
                return;
            }
            Action::Edit => {
                if state.focus == Some(slot)
                    && self.shown.can_write_work()
                    && !self.nav.preview(slot.id)
                {
                    self.close_reminders(cx);
                    self.reveal_work_home(slot.id);
                    self.select(slot.id, cx);
                    self.panels.segment_focus = Some((slot.id, slot.block));
                    if self.enabled(Task::Schedule) {
                        self.edit_segment(Some(slot.block), w, cx);
                    }
                }
                return;
            }
            Action::Before(n) => slot.block.start.checked_sub_signed(TimeDelta::minutes(n)),
            Action::Later(n) if slot.can_snooze(state.watch(&self.shown, slot), now) => {
                now.checked_add_signed(TimeDelta::minutes(n))
            }
            Action::Later(_) => return,
            Action::Dismiss => None,
        };
        if (at.is_some() || matches!(action, Action::Dismiss))
            && state.change(&self.shown, slot, at, now)
        {
            if self.segment_alert.as_ref().is_some_and(|alert| alert.local) {
                self.segment_alert = None;
            }
            if at.is_none() {
                state.close();
            }
        }
        cx.notify();
    }

    pub(super) fn reminder_layer(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !self.reminders_open() {
            return None;
        }
        let desk = &self.shown;
        let state = &self.panels.reminders;
        let now = Utc::now();
        let current = state
            .focus
            .and_then(|slot| slot.row(desk).map(|r| (slot, r)));
        let watch = state.focus.and_then(|slot| state.watch(desk, slot));
        let label = match watch {
            Some(Watch {
                slot, due: true, ..
            }) if now < slot.block.start => format!(
                "{} 分钟后开始",
                ((slot.block.start - now).num_milliseconds() + 59_999) / 60_000
            ),
            Some(Watch { due: true, .. }) => "这个时段已开始".to_owned(),
            Some(watch) => format!("{} 提醒", local_time(desk, watch.at, now)),
            None => "日程提醒".to_owned(),
        };
        let c = colors();
        let ink = if watch.is_some_and(|w| w.due) {
            c.amber
        } else {
            c.subtle
        };
        let top = if height < 380. { 8. } else { 62. };
        let mut panel = dialog_surface("reminder-card")
            .w(px((width - 24.).clamp(180., 378.)))
            .max_h(px((height - top - 12.).max(110.)))
            .gap_2()
            .pt(px(10.))
            .child(
                row()
                    .flex_none()
                    .child(icon(Icon::Bell, ink))
                    .child(caption(label).text_color(rgb(ink)).flex_1())
                    .child(caption("仅本窗口"))
                    .child(
                        control("close-reminders")
                            .aria_label("关闭日程提醒")
                            .p_0()
                            .size(px(pane::ROW_HEIGHT))
                            .child(icon(Icon::Close, c.muted))
                            .on_click(cx.listener(|a, _, _, cx| {
                                a.close_reminders(cx);
                            })),
                    ),
            );
        if let Some((slot, row)) = current {
            panel = panel.child(self.reminder_detail(slot, row, watch, now, cx));
        } else {
            panel = panel.child(
                caption(if state.focus.is_some() {
                    "原时段已变更，请从日程重新选择。"
                } else {
                    "先在日程选中一个时段，再点铃铛设置提醒。"
                })
                .whitespace_normal(),
            );
        }
        let others = state
            .watches(desk)
            .iter()
            .filter(|w| Some(w.slot) != state.focus && w.slot.block.end > now);
        let mut other_header = false;
        for (i, alarm) in others.enumerate() {
            let slot = alarm.slot;
            let Some(r) = slot.row(desk) else { continue };
            if !other_header {
                panel = panel.child(pane::rule()).child(caption("其他提醒"));
                other_header = true;
            }
            let seen = Observation::capture(desk);
            let at = if alarm.due {
                "已到时间".to_owned()
            } else {
                local_time(desk, alarm.at, now)
            };
            panel = panel.child(
                pane::entry_inline(
                    ("other-alarm", i),
                    Icon::Bell,
                    &r.item.title,
                    Some(format!("{at} · {}", when(desk, slot.block))),
                    false,
                )
                .on_click(cx.listener(move |a, _, w, cx| {
                    a.act_on_reminder(&seen, slot, Action::Inspect, w, cx)
                })),
            );
        }
        panel = panel.child(
            caption("工作区可用时在此提醒。关窗、切换账号或范围、失去访问权限或本段变更后失效。系统通知不变。")
                .line_height(px(18.))
                .whitespace_normal(),
        );
        Some(
            pane::overlay()
                .items_start()
                .justify_end()
                .child(
                    pane::scrim("outside-reminders")
                        .absolute()
                        .inset_0()
                        .bg(gpui_kit::rgba(if width < 620. {
                            c.scrim
                        } else {
                            0x00000009
                        }))
                        .on_click(cx.listener(|a, _, _, cx| {
                            cx.stop_propagation();
                            a.close_reminders(cx);
                        })),
                )
                .child(panel.occlude().mt(px(top)).mr(px(12.))),
        )
    }
}

impl Workbench {
    fn reminder_detail(
        &self,
        slot: Slot,
        selected: &Row,
        watch: Option<Watch>,
        now: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let item = &selected.item;
        let block = slot.block;
        let seen = Observation::capture(desk);
        let button_for = |base: Stateful<Div>, action: Action, cx: &mut Context<Self>| {
            let seen = seen.clone();
            base.px_2().on_click(
                cx.listener(move |a, _, w, cx| a.act_on_reminder(&seen, slot, action, w, cx)),
            )
        };
        let index = item.blocks().position(|b| b == block).unwrap_or_default() + 1;
        let count = item.blocks().count();
        let mut card = column()
            .flex_none()
            .gap_2()
            .child(
                crate::components::title_inline(&item.title)
                    .text_size(px(18.))
                    .whitespace_normal()
                    .line_height(px(25.)),
            )
            .child(div().text_size(px(13.)).child(when(desk, block)))
            .child(
                caption(format!(
                    "{} · 第 {index} 段，共 {count} 段",
                    scope_caption(desk, item.home)
                ))
                .whitespace_normal(),
            );
        if count > 1 {
            card = card.child(pane::rule());
            for (n, b) in item.blocks().enumerate().filter(|(_, b)| *b != block) {
                let other = Slot {
                    id: slot.id,
                    block: b,
                };
                let observed = seen.clone();
                card = card.child(
                    control(("locate-reminder-segment", n))
                        .w_full()
                        .px_0()
                        .child(caption(format!("第 {} 段", n + 1)))
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_right()
                                .text_size(px(12.))
                                .child(when(desk, b)),
                        )
                        .when(self.has_reminder(slot.id, b), |c| {
                            c.child(icon(Icon::Bell, colors().accent))
                        })
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |a, _, w, cx| {
                            a.act_on_reminder(&observed, other, Action::Locate, w, cx)
                        })),
                );
            }
        }
        let mut actions = row().flex_none().flex_wrap().gap_1();
        if now < block.start && !watch.is_some_and(|w| w.due) {
            let mut choices = row().flex_none().flex_wrap().gap_1();
            for minutes in [15, 5, 0] {
                if block.start - now > TimeDelta::minutes(minutes) {
                    let label = if minutes == 0 {
                        "开始时提醒".to_owned()
                    } else {
                        format!("提前 {minutes} 分钟")
                    };
                    let active =
                        watch.is_some_and(|w| block.start - w.at == TimeDelta::minutes(minutes));
                    choices = choices.child(button_for(
                        action_button(format!("watch-{minutes}"), label, active),
                        Action::Before(minutes),
                        cx,
                    ));
                }
            }
            card = card.child(choices);
        } else if now >= block.end {
            card = card.child(caption("此段时间已结束。"));
        }
        if slot.can_snooze(watch, now) && now + TimeDelta::minutes(5) < block.end {
            let at = local_time(desk, now + TimeDelta::minutes(5), now);
            let again = if watch.is_some() {
                "再提醒"
            } else {
                "提醒"
            };
            let mut split = row().gap_0().child(button_for(
                outline("snooze-5")
                    .child(format!("{at} {again}"))
                    .aria_label(format!("5 分钟后{again}")),
                Action::Later(5),
                cx,
            ));
            if now + TimeDelta::minutes(10) < block.end {
                split = split.child(
                    control("snooze-times")
                        .px_1()
                        .aria_label("其他提醒时间")
                        .child(icon(Icon::Down, colors().muted))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            let state = &mut a.panels.reminders;
                            if state.focus == Some(slot) && state.watch(&a.shown, slot) == watch {
                                state.later = !state.later;
                                cx.notify();
                            }
                        })),
                );
            }
            actions = actions.child(split);
            if self.panels.reminders.later {
                let mut menu = row().flex_none().gap_2().flex_wrap();
                for n in [10, 15] {
                    if now + TimeDelta::minutes(n) < block.end {
                        menu = menu.child(button_for(
                            button(format!("snooze-{n}"), format!("{n} 分钟后")),
                            Action::Later(n),
                            cx,
                        ));
                    }
                }
                card = card.child(menu);
            }
        }
        if self.shown.can_write_work() && !self.nav.preview(slot.id) {
            actions = actions.child(button_for(
                button(
                    "edit-reminder",
                    if count > 1 {
                        "改本段时间"
                    } else {
                        "改时间"
                    },
                ),
                Action::Edit,
                cx,
            ));
        }
        if let Some(watch) = watch {
            actions = actions.child(button_for(
                action_button(
                    "accept-reminder",
                    if watch.due {
                        "知道了"
                    } else {
                        "取消提醒"
                    },
                    watch.due,
                ),
                Action::Dismiss,
                cx,
            ));
        } else if self.shown.focus != Some(slot.id) {
            actions = actions.child(button_for(
                button("locate-reminder", "在日程中查看"),
                Action::Locate,
                cx,
            ));
        }
        card.child(actions)
    }
}
