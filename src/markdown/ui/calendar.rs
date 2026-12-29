//! A date and a selected occurrence have one identity across all three
//! projections. Changing the projection never sends a scheduling command.
mod placement;
use super::*;
use chrono::{Days, Months};
use gpui_kit::{ScrollHandle, Stateful, point};
use mcbtodo_client::model::workspace::TimeBlock;
use placement::Drag;
use time_grid::{DayAxis, Event, MonthLayout, STANDARD_HOUR, WEEK_AXIS, date_badge};

#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(in crate::markdown) enum View {
    Day,
    #[default]
    Week,
    Month,
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Anchor {
    day: NaiveDate,
    view: View,
    slot: Option<Slot>,
}

struct TimedEntry {
    width: f32,
    height: f32,
    start: u32,
    end: u32,
    axis: DayAxis,
}

#[derive(Default)]
pub(in crate::markdown) struct Calendar {
    pub(in crate::markdown) view: View,
    horizontal: ScrollHandle,
    preparing: Option<gpui_kit::Task<()>>,
    pending_scroll: gpui_kit::UniformListScrollHandle,
    grab: Option<(Slot, NaiveDate, Option<u32>)>,
    week: ScrollHandle,
    month: ScrollHandle,
    anchor: std::cell::Cell<Option<Anchor>>,
}

impl Calendar {
    fn minute_at(&self, pointer_y: gpui_kit::Pixels) -> u32 {
        let y = pointer_y - self.week.bounds().top() - self.week.offset().y;
        (f32::from(y) * 60. / STANDARD_HOUR).floor() as u32
    }
}

impl WorkspaceApp {
    pub(super) fn calendar_view(&mut self, view: View, cx: &mut Context<Self>) {
        let location = match self.location {
            Location::Day(_) => self.location,
            Location::Board(_, Some(slot)) => Location::Day(Some(slot)),
            _ => {
                let selected = self.selected_work();
                let previous =
                    self.history
                        .iter()
                        .rev()
                        .find_map(|visit| match visit.location {
                            Location::Day(Some(slot))
                                if visit.day == self.day
                                    && selected.is_none_or(|id| id == slot.work_id())
                                    && self.schedule.day(visit.day).iter().any(|&i| {
                                        Slot::from(&self.cache.calendar()[i]) == slot
                                    }) =>
                            {
                                Some(slot)
                            }
                            _ => None,
                        });
                Location::Day(previous.or_else(|| selected.map(Slot::Work)))
            }
        };
        self.navigate(
            Visit {
                day: self.day,
                location,
                view,
            },
            cx,
        );
    }

    fn page_date(&self, next: bool) -> Option<NaiveDate> {
        let days = Days::new(if self.calendar.view == View::Week {
            7
        } else {
            1
        });
        match (self.calendar.view, next) {
            (View::Month, true) => self.day.checked_add_months(Months::new(1)),
            (View::Month, false) => self.day.checked_sub_months(Months::new(1)),
            (_, true) => self.day.checked_add_days(days),
            (_, false) => self.day.checked_sub_days(days),
        }
    }

    pub(super) fn calendar_bar(&self, cx: &mut Context<Self>) -> Div {
        let current = self.calendar.view;
        let label = match current {
            View::Day => self.day.format("%-m 月 %-d 日").to_string(),
            View::Week => crate::components::time_grid::week_label(self.day),
            _ if self.day.year() != self.today().year() => {
                self.day.format("%Y 年 %-m 月").to_string()
            }
            _ => self.day.format("%-m 月").to_string(),
        };
        let mut bar = pane::bar().gap_1().child(
            control("calendar-today")
                .px_0()
                .text_color(rgb(colors().text))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(if label.len() > 18 && self.layout().body < 555. {
                    11.
                } else {
                    15.
                }))
                .child(label)
                .tooltip(|w, cx| Tooltip::new("回到今天    T").build(w, cx))
                .on_click(|_, w, cx| w.dispatch_action(Today.boxed_clone(), cx)),
        );
        for (id, glyph, next) in [("previous", Icon::Left, false), ("next", Icon::Right, true)] {
            bar = bar.child(
                control(id)
                    .px_1()
                    .child(icon(glyph, colors().subtle))
                    .aria_label(match (current, next) {
                        (View::Day, false) => "前一天",
                        (View::Day, true) => "后一天",
                        (View::Week, false) => "上一周",
                        (View::Week, true) => "下一周",
                        (View::Month, false) => "上个月",
                        (View::Month, true) => "下个月",
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(day) = app.page_date(next) {
                            app.select_day(day, cx);
                        }
                    })),
            );
        }
        let mut tabs = segments();
        for (mode, label, tip) in [
            (View::Day, "日", "当日日程    Ctrl 1"),
            (View::Week, "周", "周历    Ctrl 2"),
            (View::Month, "月", "月历    Ctrl 3"),
        ] {
            tabs = tabs.child(
                segment(label, current == mode, 32.)
                    .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                    .on_click(cx.listener(move |app, _, _, cx| app.calendar_view(mode, cx))),
            );
        }
        bar.when(current == View::Day, |b| {
            b.child(
                caption(self.timezone.name())
                    .text_size(px(11.))
                    .min_w_0()
                    .truncate(),
            )
        })
        .child(div().flex_1())
        .child(tabs)
        .child(self.page_actions())
    }

    fn show_date_list(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        self.navigate(
            Visit {
                day,
                location: if day == self.day {
                    self.location
                } else {
                    Location::Day(None)
                },
                view: View::Day,
            },
            cx,
        );
    }

    // GPUI keeps a pending tooltip alive while its original bounds contain
    // the pointer, even after a dialog occludes the cell. Removing the builder
    // cancels both its timer and any active tooltip at the next prepaint.
    fn calendar_hover(&self, cx: &App) -> bool {
        !cx.has_active_drag()
            && self.calendar.preparing.is_none()
            && self.editor.is_none()
            && self.search.is_none()
            && self.reminders.is_none()
            && self.board.panel.is_none()
            && self.close_focus.is_none()
            && !self.rail_open
            && !self.inspectors.overlay
    }

    fn calendar_entry(
        &self,
        day: NaiveDate,
        index: usize,
        block: Option<TimedEntry>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let row = &self.cache.calendar()[index];
        let slot = Slot::from(row);
        let selected = self.day == day && self.location == Location::Day(Some(slot));
        let (kind, ink) = self.kind(row.kind);
        let status = self
            .schedule
            .work
            .get(&row.id)
            .and_then(|&i| self.cache.graph().get(i))
            .map(|x| x.status);
        let done = matches!(
            status,
            Some(WorkUnitStatus::Completed | WorkUnitStatus::Cancelled)
        );
        let tip = format!(
            "{} · {}   {}\n{}",
            day,
            kind,
            time_text(row, self.timezone),
            row.title
        );
        let mut card = column()
            .id(format!("entry-{day}-{index}"))
            .aria_label(tip.clone())
            .flex_none()
            .overflow_hidden()
            .cursor_pointer()
            .when(self.calendar_hover(cx), |card| {
                card.tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            })
            .rounded(px(5.))
            .bg(rgb(if selected {
                colors().select
            } else {
                colors().soft
            }))
            .border_1()
            .border_color(rgb(if selected {
                colors().focus
            } else {
                colors().border
            }))
            .hover(|s| s.border_color(rgb(colors().edge)))
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                if app
                    .schedule
                    .day(day)
                    .iter()
                    .any(|&i| Slot::from(&app.cache.calendar()[i]) == slot)
                {
                    app.navigate(
                        Visit {
                            day,
                            location: Location::Day(Some(slot)),
                            view: app.calendar.view,
                        },
                        cx,
                    );
                    cx.notify();
                }
            }));
        if !done && status.is_some() && slot.when().is_some() {
            card = self.draggable(card, slot, &row.title, Some(day), cx);
        }
        let marker = if row.kind == CalendarKind::Deadline {
            "◇ "
        } else {
            ""
        };
        let name = div()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .flex_none()
            .when(done, |s| s.line_through().text_color(rgb(colors().muted)));
        let Some(TimedEntry {
            width,
            height,
            start,
            axis,
            end,
        }) = block
        else {
            let month = self.calendar.view == View::Month;
            return card
                .justify_center()
                .px(px(4.))
                .when(!selected, |s| s.border_0())
                .text_color(rgb(colors().subtle))
                .child(
                    name.line_height(px(15.))
                        .text_size(px(11.))
                        .map(|label| {
                            if month {
                                label.whitespace_normal().line_clamp(2).text_ellipsis()
                            } else {
                                label.truncate()
                            }
                        })
                        .child(crate::reading::decorated(marker, &row.title, "")),
                );
        };
        if height < 12. || width < 24. {
            return card
                .border_0()
                .bg(if selected { rgb(colors().focus) } else { ink });
        }
        let (padding, available) = time_grid::card_spacing(width);
        let compact = width < 78. || height < 25.;
        let size = time_grid::card_font(available, height, compact);
        let line = (size + 5.).min(height);
        let (lines, timed) = time_grid::card_text(&row.title, available, height, size, line);
        let shifted = axis.minutes != 1440;
        let clock = if timed && available >= if shifted { 136. } else { 60. } {
            axis.period(start, end)
        } else {
            axis.local(start)
                .format(if shifted { "%R %:z" } else { "%R" })
                .to_string()
        };
        let used = line * lines as f32 + if timed { 14. } else { 0. };
        let inset = ((height - used - 2.) / 2.).clamp(0., 6.);
        let name = name
            .line_height(px(line))
            .text_size(px(size))
            .font_weight(FontWeight::MEDIUM)
            .map(|n| {
                if lines > 1 {
                    n.whitespace_normal()
                        .line_clamp(lines)
                        .text_ellipsis()
                        .max_h(px(line * lines as f32))
                } else {
                    n.truncate()
                }
            })
            .child(if !timed && lines == 1 && available >= 66. {
                crate::reading::decorated(&format!("{clock}  {marker}"), &row.title, "")
            } else if !marker.is_empty() {
                crate::reading::decorated(marker, &row.title, "")
            } else {
                time_grid::styled_card_title(row.title.clone(), available, size, lines)
            });
        card = card
            .when(selected, |s| s.border(px(1.5)))
            .px(px(padding))
            .pt(px(inset))
            .border_color(rgb(if selected {
                colors().focus
            } else if done {
                colors().border
            } else {
                colors().event_rule
            }))
            .relative()
            .when(!selected, |card| {
                card.child(
                    div()
                        .absolute()
                        .left_0()
                        .top_0()
                        .h_full()
                        .w(px(2.))
                        .bg(if done { rgb(colors().edge) } else { ink }),
                )
            })
            .child(name);
        if timed {
            card = card.child(
                caption(clock)
                    .text_size(px(10.))
                    .line_height(px(14.))
                    .truncate(),
            );
        }
        card
    }

    fn calendar_more(&self, day: NaiveDate, count: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        control(format!("all-{day}"))
            .px(px(3.))
            .h(px(22.))
            .text_size(px(11.))
            .text_color(rgb(colors().accent))
            .child(format!("+{count}"))
            .when(self.calendar_hover(cx), |button| {
                button.tooltip(|w, cx| Tooltip::new("展开当天的全部日程").build(w, cx))
            })
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.show_date_list(day, cx)
            }))
    }

    fn month_days(&self, width: f32, reveal: bool, cx: &mut Context<Self>) -> Div {
        let start = self.grid_start();
        if reveal {
            self.calendar
                .month
                .scroll_to_item((self.day - start).num_days() as usize / 7);
        }
        let today = self.today();
        let header = row()
            .h(px(56.))
            .gap_0()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().rule))
            .children(WEEK.map(|d| {
                caption(format!("周{d}"))
                    .flex_1()
                    .text_center()
                    .text_size(px(11.))
            }));
        let mut weeks = column()
            .id("months")
            .track_scroll(&self.calendar.month)
            .flex_1()
            .overflow_y_scroll();
        for week in 0..6 {
            let max_items = (0..7)
                .map(|d| self.schedule.day(start + Days::new(week * 7 + d)).len())
                .max()
                .unwrap_or_default();
            let layout = MonthLayout::for_week(0, max_items, width);
            let mut line = row()
                .gap_0()
                .items_stretch()
                .flex_grow(1.)
                .flex_shrink_0()
                .min_h(px(layout.min_height()))
                .border_b_1()
                .border_color(rgb(colors().rule));
            for weekday in 0..7 {
                let date = start + Days::new(week * 7 + weekday);
                let selected = date == self.day;
                let entries = self.schedule.day(date);
                let mut head = row()
                    .flex_none()
                    .h(px(layout.header_height))
                    .justify_between()
                    .child(
                        div()
                            .size(px(21.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .when(date.month() != self.day.month(), |s| {
                                s.text_color(rgb(colors().muted))
                            })
                            .when(selected, |s| {
                                s.bg(rgb(colors().select)).text_color(rgb(colors().accent))
                            })
                            .when(date == today, |s| {
                                s.bg(rgb(colors().ink)).text_color(rgb(colors().inverse))
                            })
                            .child(date.day().to_string()),
                    );
                let mut indices: Vec<_> = entries.iter().copied().take(layout.slots).collect();
                if entries.len() > layout.slots {
                    head = head.child(self.calendar_more(date, entries.len() - layout.slots, cx));
                    if selected && let Some(i) = self.index().filter(|&i| i >= layout.slots) {
                        indices[layout.slots - 1] = entries[i];
                    }
                }
                let mut cell = column()
                    .id(format!("month-{date}"))
                    .min_w_0()
                    .flex_1()
                    .pb(px(7.))
                    .px(px(6.))
                    .border_l_1()
                    .border_color(rgb(colors().rule))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .child(head)
                    .drag_over::<Drag>(|s, _, _, _| s.bg(rgb(colors().select)))
                    .on_drop(cx.listener(move |app, item: &Drag, w, cx| {
                        app.drop_on(item, date, None, w, cx)
                    }))
                    .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, _, cx| {
                        if e.click_count() == 2 {
                            app.show_date_list(date, cx)
                        } else {
                            app.select_day(date, cx)
                        }
                    }));
                for i in indices {
                    cell = cell.child(
                        self.calendar_entry(date, i, None, cx)
                            .mt(px(layout.gap))
                            .py(px(4.))
                            .min_h(px(layout.item_height)),
                    );
                }
                line = line.child(cell);
            }
            weeks = weeks.child(line);
        }
        column()
            .h_full()
            .w(px(width))
            .flex_none()
            .child(header)
            .child(weeks)
    }

    fn week_days(&self, width: f32, reveal: bool, cx: &mut Context<Self>) -> Div {
        let monday = self.day - Days::new(self.day.weekday().num_days_from_monday().into());
        let dates = std::array::from_fn::<_, 7, _>(|i| monday + Days::new(i as u64));
        let axes = dates.map(|d| DayAxis::new(d, self.timezone));
        let mut head = row()
            .gap_0()
            .flex_none()
            .h(px(56.))
            .border_b_1()
            .border_color(rgb(colors().rule))
            .child(
                caption(self.timezone.to_string())
                    .text_size(px(10.))
                    .truncate()
                    .w(px(WEEK_AXIS))
                    .text_center(),
            );
        let hours = axes
            .iter()
            .flatten()
            .map(|a| a.minutes.div_ceil(60))
            .max()
            .unwrap_or(24)
            .max(24);
        let mut scale = column().w(px(WEEK_AXIS)).flex_none();
        for hour in 0..hours {
            scale = scale.child(
                caption(format!("{hour:02}:00"))
                    .pr(px(7.))
                    .text_right()
                    .text_size(px(10.))
                    .h(px(STANDARD_HOUR))
                    .flex_none(),
            );
        }
        let mut all_day = row().gap_0().flex_none().h(px(29.)).child(
            caption("全天")
                .w(px(WEEK_AXIS))
                .text_size(px(11.))
                .text_center(),
        );
        let mut has_all_day = false;
        let mut axis_row = row()
            .gap_0()
            .items_stretch()
            .w_full()
            .flex_none()
            .h(px(hours as f32 * STANDARD_HOUR))
            .child(scale);
        let mut first = u32::MAX;
        let mut focus = None;
        let today = self.today();
        let compact = width < time_grid::WEEK_MIN;
        let day_width = (width - WEEK_AXIS) / if compact { 1. } else { 7. };
        for (n, day) in dates.into_iter().enumerate() {
            let axis = axes[n];
            let shifted = axis.is_some_and(|a| a.minutes != 1440);
            let mut button = control(format!("day-header-{n}"))
                .flex_1()
                .gap(px(6.))
                .when(compact, |d| d.flex_col().gap_0().px_0().min_w_0())
                .aria_selected(day == self.day)
                .h_full()
                .child(caption(format!("周{}", WEEK[n])).text_size(px(11.)))
                .child(date_badge(day, today, day == self.day))
                .when(self.calendar_hover(cx), |button| {
                    button.tooltip(move |w, cx| {
                        Tooltip::new(format!("{day} · 双击查看当天日程")).build(w, cx)
                    })
                })
                .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, _, cx| {
                    if e.click_count() == 2 {
                        app.show_date_list(day, cx)
                    } else {
                        app.select_day(day, cx)
                    }
                }));
            if shifted {
                button = button.child(caption("＊").text_color(rgb(colors().amber)));
            }
            head = head.child(button);
            if compact && day != self.day {
                continue;
            }
            let mut intervals = Vec::new();
            let mut other = Vec::new();
            for i in self.schedule.day(day) {
                let entry = &self.cache.calendar()[*i];
                if entry.kind != CalendarKind::ActivePeriod
                    && let Occurrence::Span(Span::DateTimeSpan(span)) = entry.occurrence
                    && let Some(axis) = axis
                    && let Some(event) = Event::clipped(
                        i,
                        TimeBlock {
                            start: span.start().to_utc(),
                            end: span.end().to_utc(),
                        },
                        axis,
                    )
                {
                    first = first.min(event.start);
                    if day == self.day && self.location == Location::Day(Some(Slot::from(entry))) {
                        focus = Some(event.start);
                    }
                    intervals.push(event);
                } else {
                    other.push(*i);
                }
            }
            time_grid::assign_lanes(&mut intervals, |&i| self.cache.calendar()[i].id);
            let mut top = row().flex_1().min_w_0().gap_0().px(px(3.));
            if let Some(&i) = other.first() {
                has_all_day = true;
                top = top.child(self.calendar_entry(day, i, None, cx).flex_1().h(px(23.)));
                if other.len() > 1 {
                    top = top.child(self.calendar_more(day, other.len() - 1, cx));
                }
            }
            all_day = all_day.child(top);
            let mut col = column()
                .relative()
                .flex_1()
                .border_l_1()
                .border_color(rgb(colors().rule));
            for hour in 0..hours {
                let mut line = div()
                    .h(px(STANDARD_HOUR))
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(colors().rule));
                if let Some(axis) = axis
                    && shifted
                    && hour * 60 < axis.minutes
                {
                    line = line.child(
                        caption(axis.local(hour * 60).format("%R %:z").to_string())
                            .text_size(px(10.)),
                    );
                }
                col = col.child(line);
            }
            let mut dense_until = 0;
            for event in intervals {
                let lane_width = day_width / event.width as f32;
                let (y, h) =
                    time_grid::event_bounds(event.start, event.visual_end(), STANDARD_HOUR);
                if lane_width < 32. {
                    // One route to the complete day instead of overlapping labels.
                    if event.start >= dense_until {
                        col = col.child(
                            control(format!("dense-{day}-{}", event.start))
                                .absolute()
                                .top(px(y))
                                .left(px(2.))
                                .right(px(2.))
                                .h(px(h.clamp(4., 26.)))
                                .overflow_hidden()
                                .bg(rgb(colors().soft))
                                .text_size(px(11.))
                                .child(format!("{} 项并行", event.width))
                                .on_click(
                                    cx.listener(move |app, _, _, cx| app.show_date_list(day, cx)),
                                ),
                        );
                    }
                    dense_until = dense_until.max(event.visual_end());
                    continue;
                }
                // There can be several occurrences of the same work in one day.
                let i = *event.row;
                let gutter = time_grid::card_gutter(lane_width);
                let width = lane_width - 2. * gutter;
                let block = self
                    .calendar_entry(
                        day,
                        i,
                        Some(TimedEntry {
                            width,
                            height: h,
                            start: event.start,
                            end: event.end,
                            axis: axis.expect("only events clipped to this day's axis"),
                        }),
                        cx,
                    )
                    .absolute()
                    .top(px(y))
                    .left(px(event.lane as f32 * lane_width + gutter))
                    .w(px(width))
                    .h(px(h));
                col = col.child(block);
            }
            axis_row = axis_row.child(
                col.id(format!("timeline-{day}"))
                    .drag_over::<Drag>(|s, _, _, _| s.bg(rgb(colors().soft)))
                    .on_drop(cx.listener(move |app, item: &Drag, w, cx| {
                        let minute = app.calendar.minute_at(w.mouse_position().y);
                        app.drop_on(item, day, Some(minute), w, cx);
                    })),
            );
        }
        if reveal && !matches!(self.location, Location::Day(Some(Slot::Pending(_)))) {
            let scroll = &self.calendar.week;
            let height = f32::from(scroll.bounds().size.height);
            let target = focus.unwrap_or(first.min(9 * 60));
            let visible_hours = (if height > 0. {
                height
            } else {
                (f32::from(self.viewport.height) - 190.).max(60.)
            }) / STANDARD_HOUR;
            let hour = target as f32 / 60.;
            let top = if (8. ..8. + visible_hours - 0.5).contains(&hour) {
                8.
            } else {
                (hour.floor() - 1.).max(0.)
            };
            scroll.set_offset(point(px(0.), px(-top * STANDARD_HOUR)));
        }
        column()
            .w(px(width))
            .h_full()
            .flex_none()
            .child(head)
            .when(has_all_day, |pane| pane.child(all_day))
            .child(
                column()
                    .id("week-hours")
                    .track_scroll(&self.calendar.week)
                    .overflow_y_scroll()
                    .flex_1()
                    .child(axis_row),
            )
    }

    pub(super) fn calendar_grid(&self, cx: &mut Context<Self>) -> AnyElement {
        let layout = self.layout();
        let viewport = layout.body;
        let day = self.day.weekday().num_days_from_monday() as usize;
        let anchor = Some(Anchor {
            day: self.day,
            view: self.calendar.view,
            slot: match self.location {
                Location::Day(slot) => slot,
                _ => None,
            },
        });
        // Geometry changes must not undo an explicit wheel/trackpad scroll.
        // The handles clamp offsets for a new viewport without needing a reveal.
        let reveal = self.calendar.anchor.replace(anchor) != anchor;
        let (_, stride) = time_grid::week_columns(viewport);
        // The week header always offers all seven dates. When seven usable
        // lanes will not fit, give the entire time axis to the selected date.
        let width = if self.calendar.view == View::Week {
            viewport
        } else {
            (WEEK_AXIS + 7. * stride).max(viewport)
        };
        if reveal {
            let shift = time_grid::week_reveal(
                day,
                viewport,
                -f32::from(self.calendar.horizontal.offset().x),
            );
            self.calendar
                .horizontal
                .set_offset(point(px(-shift), px(0.)));
        }
        let grid = if self.calendar.view == View::Month {
            self.month_days(width, reveal, cx)
        } else {
            self.week_days(width, reveal, cx)
        };
        let grid = row()
            .id("date-grid")
            .gap_0()
            .items_stretch()
            .track_scroll(&self.calendar.horizontal)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_x_scroll()
            .child(grid);
        let body = row()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .items_stretch()
            .child(grid);
        let grid =
            time_grid::with_horizontal_scrollbar(body, &self.calendar.horizontal, width, viewport);
        // A compact window still needs a drag source without covering the calendar.
        if self.has_pending_tray(&layout) && self.inspectors.list_visible(self.visit()) {
            column()
                .flex_1()
                .min_h_0()
                .child(grid)
                .child(
                    self.pending_list(cx)
                        .flex_none()
                        .h(px(pane::ROW_HEIGHT + 16.))
                        .border_t_1()
                        .border_color(rgb(colors().border)),
                )
                .into_any_element()
        } else {
            grid.into_any_element()
        }
    }
}
