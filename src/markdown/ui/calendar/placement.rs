//! The pointer proposes an interval. As with S and M the user must still
//! inspect the server preview before anything is written.
use super::*;
use crate::markdown::edit::{Target, span_inputs};
use chrono::{Duration as Delta, TimeZone};
use mcbtodo_client::model::time::DateTimeSpan;

#[derive(Clone)]
pub(super) struct Drag {
    slot: Slot,
    title: String,
    visit: Visit,
}

struct Preview {
    drag: Drag,
    offset: gpui_kit::Point<gpui_kit::Pixels>,
    owner: gpui_kit::WeakEntity<WorkspaceApp>,
}

fn edge_step(pointer: f32, min: f32, max: f32) -> f32 {
    if pointer < min + 14. {
        5.
    } else if pointer > max - 14. {
        -5.
    } else {
        0.
    }
}

impl Drag {
    fn proposal(
        &self,
        app: &WorkspaceApp,
        day: NaiveDate,
        minute: Option<u32>,
    ) -> Option<DateTimeSpan> {
        let grab = app
            .calendar
            .grab
            .and_then(|(slot, day, m)| (slot == self.slot).then_some((day, m)));
        placement(day, minute, self.slot.when(), grab, app.timezone)
    }
}

impl Preview {
    fn label_at(&self, app: &WorkspaceApp, w: &mut Window) -> Option<String> {
        if app.visit() != self.drag.visit || app.pending {
            return Some("日程已更新，请重新拖动".into());
        }
        let horizontal = &app.calendar.horizontal;
        let month = app.calendar.view == View::Month;
        let vertical = if month {
            &app.calendar.month
        } else {
            &app.calendar.week
        };
        // Both calendars use a horizontal viewport around an independently
        // scrollable body. Move only the relevant axis of each handle.
        let h = horizontal.bounds();
        let v = vertical.bounds();
        let p = w.mouse_position();
        if !h.contains(&p) || !v.contains(&p) {
            return None;
        }
        {
            let dx = edge_step(p.x.into(), h.left().into(), h.right().into());
            let dy = edge_step(p.y.into(), v.top().into(), v.bottom().into());
            let x = horizontal.offset().x;
            let y = vertical.offset().y;
            let next_x = (x + px(dx)).clamp(-horizontal.max_offset().x, px(0.));
            let next_y = (y + px(dy)).clamp(-vertical.max_offset().y, px(0.));
            if x != next_x || y != next_y {
                let horizontal = horizontal.clone();
                let vertical = vertical.clone();
                w.on_next_frame(move |w, cx| {
                    if cx.has_active_drag()
                        && w.mouse_position() == p
                        && horizontal.offset().x == x
                        && vertical.offset().y == y
                    {
                        horizontal.set_offset(point(next_x, px(0.)));
                        vertical.set_offset(point(px(0.), next_y));
                        w.refresh();
                    }
                });
            }
        }
        let axis = if month { 0. } else { WEEK_AXIS };
        let col =
            ((f32::from(p.x - v.left()) - axis) * 7. / (f32::from(v.size.width) - axis)).floor();
        if !(0. ..7.).contains(&col) {
            return None;
        }
        let (first, minute) = if month {
            // Month rows grow with their busiest day. Use actual layout
            // bounds, excluding the pending tray below the sixth row.
            let y = p.y - vertical.offset().y;
            let row = (0..6).find(|&i| {
                vertical
                    .bounds_for_item(i)
                    .is_some_and(|r| y >= r.top() && y < r.bottom())
            })?;
            (app.grid_start() + Days::new(7 * row as u64), None)
        } else {
            let monday = app.day - Days::new(app.day.weekday().num_days_from_monday().into());
            (monday, Some(app.calendar.minute_at(p.y)))
        };
        let day = if !month && f32::from(v.size.width) < time_grid::WEEK_MIN {
            app.day
        } else {
            first + Days::new(col as u64)
        };
        let span = self.drag.proposal(app, day, minute)?;
        let a = span.start().with_timezone(&app.timezone);
        let b = span.end().with_timezone(&app.timezone);
        let end = if a.date_naive() == b.date_naive() {
            "%H:%M"
        } else {
            "%m-%d %H:%M"
        };
        Some(format!("{} – {}", a.format("%m-%d %H:%M"), b.format(end)))
    }
}

impl Render for Preview {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = self
            .owner
            .upgrade()
            .and_then(|app| self.label_at(app.read(cx), w));
        let p = w.mouse_position();
        let size = w.viewport_size();
        let x = if p.x + px(202.) > size.width {
            -202.
        } else {
            10.
        };
        let y = if p.y + px(85.) > size.height {
            -76.
        } else {
            15.
        };
        div().relative().size(px(1.)).child(
            column()
                .absolute()
                .top(self.offset.y + px(y))
                .left(self.offset.x + px(x))
                .w(px(192.))
                .gap_1()
                .text_size(px(12.))
                .p_2()
                .rounded(px(5.))
                .bg(rgb(colors().select))
                .border_1()
                .border_color(rgb(colors().focus))
                .shadow(flyout_shadow())
                .child(
                    div()
                        .truncate()
                        .child(crate::reading::inline(&self.drag.title)),
                )
                .children(label.map(|text| {
                    mono(text)
                        .text_size(px(11.))
                        .text_color(rgb(colors().accent))
                })),
        )
    }
}

// For an existing interval, snap the *delta* from the press to the
// release, not the release itself. Axis minutes count actual elapsed time
// and distinguish the two copies of a repeated local hour.
fn placement(
    day: NaiveDate,
    minute: Option<u32>,
    previous: Option<DateTimeSpan>,
    grab: Option<(NaiveDate, Option<u32>)>,
    zone: Tz,
) -> Option<DateTimeSpan> {
    let at = if let Some(minute) = minute {
        let axis = DayAxis::new(day, zone)?;
        if minute >= axis.minutes {
            return None;
        }
        if let Some(block) = previous {
            let (origin, m) = grab?;
            let from = DayAxis::new(origin, zone)?;
            let m = m.filter(|&m| m < from.minutes)?;
            let delta = (axis.local(minute) - from.local(m)).num_minutes();
            let steps = (delta as f64 / 30.).round() as i64;
            block
                .start()
                .with_timezone(&zone)
                .checked_add_signed(Delta::try_minutes(steps * 30)?)?
        } else {
            axis.local(minute / 30 * 30)
        }
    } else {
        let new_time = if let Some(block) = previous {
            let (origin, _) = grab?;
            block
                .start()
                .with_timezone(&zone)
                .naive_local()
                .checked_add_signed(day - origin)?
        } else {
            day.and_hms_opt(9, 0, 0)?
        };
        zone.from_local_datetime(&new_time).single()?
    };
    let duration = previous.map_or(Delta::hours(1), |b| b.end() - b.start());
    DateTimeSpan::new(
        at.fixed_offset(),
        at.checked_add_signed(duration)?.fixed_offset(),
        zone,
    )
    .ok()
}

impl WorkspaceApp {
    pub(super) fn draggable(
        &self,
        card: Stateful<Div>,
        slot: Slot,
        title: &str,
        date: Option<NaiveDate>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let source = Drag {
            slot,
            title: title.to_owned(),
            visit: self.visit(),
        };
        let owner = cx.weak_entity();
        let card = if let Some(day) = date {
            // on_drag starts after a movement threshold, which may already be
            // on a different date. Record the original press in grid coordinates.
            card.on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(move |app, e: &gpui_kit::MouseDownEvent, _, _| {
                    let minute = (app.calendar.view == View::Week)
                        .then(|| app.calendar.minute_at(e.position.y));
                    app.calendar.grab = Some((slot, day, minute));
                }),
            )
        } else {
            card
        };
        card.cursor_grab()
            .on_drag(source, move |drag, offset, _, cx| {
                cx.new(|_| Preview {
                    drag: drag.clone(),
                    offset,
                    owner: owner.clone(),
                })
            })
    }

    pub(super) fn drop_on(
        &mut self,
        item: &Drag,
        day: NaiveDate,
        minute: Option<u32>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if item.visit != self.visit() || self.pending {
            self.note("日程已刷新，请重新拖动。", cx);
            return;
        }
        let old = item.slot.when();
        let proposal = item.proposal(self, day, minute);
        self.calendar.grab = None;
        let Some(proposal) = proposal else {
            self.note("该时刻不存在或有两次，请在周历中指定具体时段。", cx);
            return;
        };
        if Some(proposal) == old {
            return;
        }
        let source = item.clone();
        let paths = self.paths.clone();
        let id = source.slot.work_id();
        self.calendar.preparing = Some(cx.spawn_in(w, async move |this, cx| {
            let fresh = cx
                .background_spawn(async move { daemon_client::dependency_details(&paths, id) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                app.calendar.preparing = None;
                cx.notify();
                if app.visit() != source.visit
                    || app.close_focus.is_some()
                    || app.search.is_some()
                    || app.editor.is_some()
                    || app.board.panel.is_some()
                    || app.reminders.is_some()
                    || app.rail_open
                {
                    return;
                }
                let details = match fresh {
                    Ok(d)
                        if d.item.id == id
                            && d.item.title == source.title
                            && !matches!(
                                d.item.status,
                                WorkUnitStatus::Completed | WorkUnitStatus::Cancelled
                            )
                            && old.is_none_or(|when| d.blocks.iter().any(|b| b.when == when)) =>
                    {
                        d
                    }
                    Ok(_) => {
                        app.note("工作项或时间块已变化，请刷新后再试。", cx);
                        return;
                    }
                    Err(error) => {
                        app.note(format!("无法读取时间块 · {error}"), cx);
                        return;
                    }
                };
                let target = Target {
                    title: details.item.title,
                    id,
                    due: details.item.deadline,
                    revision: details.revision,
                };
                app.open_form(Form::Schedule(target, old), w, cx);
                let Some(editor) = &mut app.editor else {
                    return;
                };
                let (from, to) = span_inputs(proposal, app.workspace_zone);
                editor.initial = vec![from.clone(), to.clone()];
                for ((_, field), value) in editor.fields.iter().zip([from, to]) {
                    field.update(cx, |input, cx| input.set_value(value, w, cx));
                }
                app.confirm(w, cx);
            });
        }));
        cx.notify();
    }

    pub(in crate::markdown::ui) fn browse_pending(&mut self, next: bool, cx: &mut Context<Self>) {
        if !matches!(self.location, Location::Day(_)) || self.calendar.view == View::Day {
            return;
        }
        let pending = &self.schedule.pending;
        let selected = self
            .selected_work()
            .and_then(|id| self.schedule.pending_index(id));
        let index = if next {
            selected.map_or(0, |i| i + 1)
        } else {
            selected.unwrap_or(pending.len()).saturating_sub(1)
        };
        if let Some(row) = pending.get(index) {
            let id = self.cache.graph()[row.work].id;
            if !self.inspectors.list_visible(self.visit()) {
                self.inspectors.toggle_list(self.visit());
            }
            self.locate(Location::Day(Some(Slot::Pending(id))), cx);
            self.calendar
                .pending_scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    pub(in crate::markdown::ui) fn pending_list(&self, cx: &mut Context<Self>) -> Div {
        let count = self.schedule.pending.len();
        let list = column().flex_1().min_h_0().min_w_0().px_2().py_2();
        if count == 0 {
            return list.child(pane::group("本期没有待安排工作"));
        }
        list.child(
            uniform_list(
                "unscheduled",
                count,
                cx.processor(|app, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|i| {
                            let info = app.schedule.pending.get(i)?;
                            let work = app.cache.graph().get(info.work)?;
                            let id = work.id;
                            let slot = Slot::Pending(id);
                            let label = format!(
                                "{} · {id}  拖动到日历预览排期",
                                crate::reading::plain(&work.title)
                            );
                            let tag = if info.namesake {
                                Some(abbreviated(id))
                            } else if work.blocked {
                                Some("受阻".into())
                            } else if let Some(day) = info.due {
                                Some(format!("{} 截止", day.format("%-m/%-d")))
                            } else if work.status != WorkUnitStatus::Todo {
                                Some(app.state_label(work.status, false).0.into())
                            } else {
                                info.project
                                    .and_then(|i| app.cache.outline().get(i))
                                    .map(|p| p.title.clone())
                            };
                            let card = pane::entry_inline(
                                format!("pending-{id}"),
                                Icon::List,
                                work.title.clone(),
                                None,
                                app.location == Location::Day(Some(slot)),
                            )
                            .children(
                                tag.map(|s| {
                                    caption(s).truncate().max_w(px(78.)).text_size(px(11.))
                                }),
                            )
                            .when(app.calendar_hover(cx), |card| {
                                card.tooltip(move |w, cx| Tooltip::new(label.clone()).build(w, cx))
                            })
                            .on_click(cx.listener(
                                move |app, _, _, cx| {
                                    if app.schedule.pending_index(id).is_some() {
                                        app.locate(Location::Day(Some(slot)), cx);
                                    }
                                },
                            ));
                            Some(app.draggable(card, slot, &work.title, None, cx))
                        })
                        .collect()
                }),
            )
            .flex_1()
            .min_h_0()
            .track_scroll(&self.calendar.pending_scroll),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn span(day: NaiveDate, hr: u32, minute: u32) -> DateTimeSpan {
        let start = day.and_hms_opt(hr, minute, 0).unwrap().and_utc();
        DateTimeSpan::new(
            start.fixed_offset(),
            (start + Delta::hours(2)).fixed_offset(),
            chrono_tz::UTC,
        )
        .unwrap()
    }

    #[test]
    fn horizontal_drag_does_not_replace_start_with_grab_time() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 22).unwrap();
        let next = day.succ_opt().unwrap();
        for (hour, minute) in [(10, 30), (9, 15)] {
            let old = span(day, hour, minute);
            for offset in [5, 95] {
                let grab = hour * 60 + minute + offset;
                let moved = placement(
                    next,
                    Some(grab),
                    Some(old),
                    Some((day, Some(grab))),
                    chrono_tz::UTC,
                );
                assert_eq!(moved, Some(span(next, hour, minute)));
            }
        }
    }

    #[test]
    fn month_drag_moves_the_grabbed_day_instead_of_the_first_day() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let second = day.succ_opt().unwrap();
        let third = second.succ_opt().unwrap();
        let moved = placement(
            third,
            None,
            Some(span(day, 23, 0)),
            Some((second, None)),
            chrono_tz::UTC,
        );
        assert_eq!(moved, Some(span(second, 23, 0)));
    }

    #[test]
    fn edge_scroll_direction_and_safe_center() {
        assert_eq!(edge_step(12., 10., 60.), 5.);
        assert_eq!(edge_step(30., 10., 60.), 0.);
        assert_eq!(edge_step(57., 10., 60.), -5.);
    }

    #[test]
    fn half_hour_hit_keeps_elapsed_duration_and_repeated_hours() {
        let zone = chrono_tz::America::New_York;
        let day = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let early = placement(day, Some(115), None, None, zone).unwrap();
        let late = placement(day, Some(151), Some(early), Some((day, Some(91))), zone).unwrap();
        assert_eq!(
            early.start().format("%H:%M %:z").to_string(),
            "01:30 -04:00"
        );
        assert_eq!(late.start().format("%H:%M %:z").to_string(), "01:30 -05:00");
        assert_eq!((late.end() - late.start()).num_minutes(), 60);
        assert!(placement(day, None, Some(early), Some((day, None)), zone).is_none());
        assert!(placement(day, Some(1500), None, None, zone).is_none());
    }
}
