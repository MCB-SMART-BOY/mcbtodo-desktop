//! Local date picker. Only the service can decide which reservations collide.
use super::*;
use crate::appearance::layers::Hours;
use chrome::{control, minutes};
use chrono::{NaiveDate, TimeDelta, Utc};
use mcbtodo_client::desk::shift_block;

// Keep the relative dates and local start times of the entire selection.
// Count each occupied minute once even when existing reservations overlap.
fn overlap_minutes(block: TimeBlock, sorted: &[TimeBlock]) -> i64 {
    let mut cursor = block.start;
    let mut occupied = TimeDelta::zero();
    for other in sorted {
        if other.start >= block.end {
            break;
        }
        let a = cursor.max(other.start);
        let b = block.end.min(other.end);
        if b > a {
            occupied += b - a;
            cursor = b;
        }
    }
    (occupied.num_seconds() + 59) / 60
}

fn free_shift(
    old: &[TimeBlock],
    busy: &[TimeBlock],
    hours: Hours,
    zone: chrono_tz::Tz,
    delta: i64,
    now: chrono::DateTime<Utc>,
    allowed: impl Fn(usize, TimeBlock) -> bool,
) -> Option<i64> {
    (delta + 1..=delta + editor::DAYS).find(|&offset| {
        if offset == 0 || old.is_empty() {
            return false;
        }
        // Simultaneous blocks inside the batch intentionally move together.
        for (index, block) in old.iter().enumerate() {
            let Some(slot) = shift_block(*block, offset, zone) else {
                return false;
            };
            if slot.start < now
                || !allowed(index, slot)
                || !hours.contains(slot, zone)
                || overlap_minutes(slot, busy) > 0
            {
                return false;
            }
        }
        true
    })
}

fn day_label(d: NaiveDate) -> String {
    format!(
        "{d}  周{}",
        WEEK[d.weekday().num_days_from_monday() as usize]
    )
}

impl Workbench {
    fn timed_selection(&self) -> impl Iterator<Item = (&str, TimeBlock)> {
        self.nav.marked.iter().filter_map(|id| {
            let row = self
                .shown
                .view
                .rows
                .iter()
                .find(|r| r.item.id == *id && r.item.status.is_active())?;
            Some((row.item.title.as_str(), row.item.block?))
        })
    }
    pub(super) fn marked_start(&self) -> Option<NaiveDate> {
        let mut times = self.timed_selection();
        let first = times.next()?.1;
        (1 + times.count() == self.nav.marked.len())
            .then(|| first.start.with_timezone(&self.shown.zone).date_naive())
    }
    fn offset_day(&mut self, step: i64, cx: &mut Context<Self>) {
        if let Some((_, to)) = &mut self.nav.shift
            && let Some(date) = to.checked_add_signed(TimeDelta::days(step))
        {
            *to = date;
            cx.notify();
        }
    }
    fn date_arrow(&self, n: i64, cx: &mut Context<Self>) -> Stateful<Div> {
        control(format!("offset-{n}"))
            .px_1()
            .child(icon(
                if n < 0 { Icon::Left } else { Icon::Right },
                colors().info,
            ))
            .on_click(cx.listener(move |app, _, _, cx| app.offset_day(n, cx)))
    }
    fn draft_shift(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some((from, to)) = self.nav.shift else {
            return;
        };
        if !self.validate_schedule_selection(cx) || self.marked_start() != Some(from) {
            self.nav.shift = None;
            self.error
                .get_or_insert_with(|| "所选时段已变化，请重新核对后改期。".into());
            cx.notify();
            return;
        }
        let delta = (to - from).num_days();
        if delta == 0
            || self
                .timed_selection()
                .any(|(_, block)| shift_block(block, delta, self.shown.zone).is_none())
        {
            return;
        }
        self.nav.shift = None;
        self.submit(Source::Shift(self.nav.marked.clone(), delta), w, cx);
    }
    pub(super) fn shift_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        match key {
            "left" | "h" => self.offset_day(-1, cx),
            "right" | "l" => self.offset_day(1, cx),
            "enter" => self.draft_shift(w, cx),
            _ => {}
        }
    }
    pub(super) fn date_picker(
        &self,
        from: NaiveDate,
        to: NaiveDate,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let narrow = width < 590.;
        let n = self.nav.marked.len();
        let total = self
            .timed_selection()
            .map(|(_, b)| (b.end - b.start).num_minutes())
            .sum();
        let delta = (to - from).num_days();
        let close = |app: &mut Workbench,
                     _: &gpui_kit::ClickEvent,
                     _: &mut Window,
                     cx: &mut Context<Self>| {
            app.nav.shift = None;
            cx.notify();
        };
        let head = row()
            .flex_none()
            .child(icon(Icon::Calendar, colors().accent))
            .child(title("改期预览"))
            .child(caption(format!("{n} 项  ·  {}", minutes(total))))
            .child(div().flex_1())
            .child(
                control("dismiss-dates")
                    .child(icon(Icon::Close, colors().muted))
                    .on_click(cx.listener(close)),
            );
        let mut range = row()
            .flex_none()
            .justify_center()
            .bg(rgb(colors().bg))
            .rounded_md()
            .px_2()
            .py_2();
        if !narrow {
            range = range
                .child(mono(day_label(from)).text_size(px(15.)))
                .child(div().flex_1())
                .child(icon(Icon::Right, colors().muted))
                .child(div().flex_1());
        }
        range = range
            .child(self.date_arrow(-1, cx))
            .child(
                mono(day_label(to))
                    .text_size(px(15.))
                    .text_color(rgb(colors().accent)),
            )
            .child(self.date_arrow(1, cx));
        let mut dates = row().flex_none().flex_wrap();
        for (offset, label) in [
            (1, "次日"),
            (2, "两天后"),
            (7 - from.weekday().num_days_from_monday() as i64, "下周一"),
            (7, "一周后"),
        ] {
            if label == "下周一" && matches!(offset, 1 | 2 | 7) {
                continue;
            }
            let Some(target) = from.checked_add_signed(TimeDelta::days(offset)) else {
                continue;
            };
            let mut b = control(label)
                .px_2()
                .text_size(px(13.))
                .border_1()
                .border_color(rgb(colors().border))
                .child(label)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.nav.shift = Some((from, target));
                    cx.notify()
                }));
            if to == target {
                b = b.bg(rgb(colors().select)).text_color(rgb(colors().info));
            }
            dates = dates.child(b);
        }
        let mut list = column().id("shift-lines").overflow_y_scroll().flex_1();
        let hours = self.preference_layers.hours();
        let zone = self.shown.zone;
        let calendar = self.calendar_items();
        let mut busy: Vec<_> = calendar
            .iter()
            .filter(|item| {
                !self.nav.marked.contains(&item.id) && !item.inbox && item.status.is_active()
            })
            .flat_map(|item| item.blocks())
            .collect();
        busy.sort_unstable_by_key(|b| b.start);
        let old_times = self.timed_selection().map(|(_, b)| b).collect::<Vec<_>>();
        let mut order = self.nav.marked.clone();
        order.sort_by_key(|id| {
            self.shown
                .view
                .rows
                .iter()
                .find(|r| r.item.id == *id)
                .and_then(|r| r.item.block)
                .map(|b| b.start)
        });
        let limits = self
            .nav
            .marked
            .iter()
            .map(|&id| self.time_limits(id, &order, false))
            .collect::<Vec<_>>();
        let mut risks = Vec::new();
        let mut valid = old_times.len() == n;
        let mut outside = 0;
        let mut short = 0;
        for (i, (name, old)) in self.timed_selection().enumerate() {
            let moved = shift_block(old, delta, self.shown.zone);
            valid &= moved.is_some();
            let mut line = row()
                .flex_none()
                .gap_3()
                .h(px(46.))
                .border_b_1()
                .border_color(rgb(colors().border))
                .child(mono((i + 1).to_string()).text_color(rgb(colors().muted)));
            if let Some(block) = moved {
                risks.extend(limits[i].notes(Some(block), zone));
                let conflicts = overlap_minutes(block, &busy);
                short += conflicts;
                if !hours.contains(block, zone) {
                    outside += 1;
                    line = line.child(caption("偏好时段外"));
                } else if conflicts > 0 {
                    line = line.child(caption("并行").text_color(rgb(colors().info)));
                }
                let at = block.start.with_timezone(&self.shown.zone);
                if !narrow || at.date_naive() != to {
                    line = line
                        .child(mono(at.format("%m/%d").to_string()).text_color(rgb(colors().info)));
                }
                line = line.child(mono(agenda::time_label(&self.shown, block)));
            } else {
                line = line.child(caption("时间无效").text_color(rgb(colors().red)));
            }
            line = line.child(div().flex_1().truncate().child(name.to_owned()));
            if !narrow {
                line = line.child(
                    mono(minutes((old.end - old.start).num_minutes()))
                        .text_color(rgb(colors().muted)),
                );
            }
            list = list.child(line);
        }
        let hint = if !valid {
            "目标时间不存在或有歧义。请换一天。"
        } else if delta == 0 {
            "请选择其他日期。"
        } else if outside > 0 {
            "有工作在偏好时段之外，可按原时刻一起移动。"
        } else if narrow {
            "先共享草案，采纳后再移动。"
        } else {
            "先共享草案，采纳后整体移动。保留时刻、时长和截止日。"
        };
        let warning = delta != 0 && (outside > 0 || short > 0 || !risks.is_empty());
        let mut advice = row().flex_none().flex_wrap();
        if warning {
            let mut notes = Vec::new();
            if let Some(reason) = risks.first() {
                notes.push(format!("排期风险 · {reason}"));
            }
            if outside > 0 {
                notes.push(format!("{outside} 项在偏好 {} 外", hours.label()));
            }
            if short > 0 {
                notes.push(format!("与其他工作并行，累计 {short} 分钟"));
            }
            advice = advice.child(caption(notes.join(" · ")).text_color(rgb(
                if risks.is_empty() {
                    colors().subtle
                } else {
                    colors().amber
                },
            )));
            if calendar.waiting {
                advice = advice.child(caption("工作区日程还未同步，暂不推荐日期。"));
            } else if let Some(day) = free_shift(
                &old_times,
                &busy,
                hours,
                zone,
                delta,
                Utc::now(),
                |i, slot| limits[i].allows(slot, zone),
            )
            .and_then(|d| from.checked_add_signed(TimeDelta::days(d)))
            {
                advice = advice.child(
                    control("shift-to-free")
                        .text_color(rgb(colors().accent))
                        .child(format!(
                            "{} {} 周{}",
                            if calendar.workspace.is_some() {
                                "工作区空档"
                            } else {
                                "当前范围空档"
                            },
                            day.format("%m/%d"),
                            WEEK[day.weekday().num_days_from_monday() as usize]
                        ))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.nav.shift = Some((from, day));
                            cx.notify();
                        })),
                );
            } else {
                advice = advice.child(caption(if calendar.workspace.is_some() {
                    "此后 31 天内没有整组空档，仍可并行。"
                } else {
                    "仅核对当前范围，此后 31 天内没有整组空档，仍可并行。"
                }));
            }
        }
        let mut foot = row().flex_none().justify_end().child(
            control("keep-dates")
                .child("取消")
                .on_click(cx.listener(close)),
        );
        if valid && delta != 0 {
            foot = foot.child(
                primary_button("draft-dates", "创建共享草案")
                    .on_click(cx.listener(|app, _, w, cx| app.draft_shift(w, cx))),
            );
        }
        let card = dialog(width)
            .h(px((height - 24.).min(
                312. + n as f32 * 46. + if warning { 64. } else { 0. },
            )))
            .gap_3()
            .p(px(if narrow { 12. } else { 22. }))
            .child(head)
            .child(range)
            .child(dates)
            .child(list)
            .children(warning.then_some(advice))
            .child(caption(hint).flex_none())
            .child(foot);
        div()
            .absolute()
            .inset_0()
            .occlude()
            .bg(gpui_kit::rgba(colors().scrim))
            .flex()
            .items_center()
            .justify_center()
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_suggestion_preserves_times_and_checks_every_item() {
        let day: chrono::DateTime<Utc> = "2026-12-21T00:00:00Z".parse().unwrap();
        let at = |d, h, length| {
            let start = day + TimeDelta::days(d) + TimeDelta::hours(h);
            TimeBlock {
                start,
                end: start + TimeDelta::minutes(length),
            }
        };
        let old = [at(0, 8, 60), at(0, 17, 90)];
        let busy = [at(1, 8, 60), at(1, 8, 60), at(2, 18, 60)];
        let find = |hours| free_shift(&old, &busy, hours, chrono_tz::UTC, 1, day, |_, _| true);
        assert_eq!(
            free_shift(
                &old,
                &busy,
                Hours::default(),
                chrono_tz::UTC,
                1,
                day,
                |_, b| b.end <= at(3, 17, 0).start
            ),
            None
        );
        assert_eq!(overlap_minutes(at(1, 8, 60), &busy), 60);
        assert_eq!(find(Hours::default()), Some(3));
        assert_eq!(
            free_shift(
                &[at(0, 8, 90), at(0, 8, 30)],
                &[],
                Hours::default(),
                chrono_tz::UTC,
                1,
                day,
                |_, _| true
            ),
            Some(2)
        );
        assert_eq!(
            find(Hours {
                start: 420,
                end: 1080
            }),
            None
        );
    }
}
