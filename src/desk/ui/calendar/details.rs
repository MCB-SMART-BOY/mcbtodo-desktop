//! The same inspector serves week headers and month cells. A date changes
//! the board selection without replacing its calendar scale.
use super::*;

pub(super) fn details_rows(board: Schedule<'_>, project: Option<Id>) -> Vec<Occurrence<'_>> {
    let desk = board.desk;
    let Some(project) = project else {
        let date = desk.view.date;
        let week = days_from(board, monday(date));
        return week[date.weekday().num_days_from_monday() as usize]
            .items()
            .collect();
    };
    let mut rows: Vec<_> = board
        .rows
        .iter()
        .filter(|r| overview::on_calendar(r) && r.item.home == project)
        .map(|row| Occurrence {
            row,
            source: row.item.blocks().min_by_key(|b| b.start),
        })
        .collect();
    rows.sort_by_key(|r| {
        (
            r.item.block.is_none(),
            r.source.map(|b| b.start),
            r.item.due,
            r.item.id,
        )
    });
    rows
}

// Match the very same clipped, filtered lanes as the timeline. An all-day
// view contains parallel groups only, without unrelated due or actual rows.
fn parallel_rows(
    board: Schedule<'_>,
    start: u32,
    end: u32,
    keep: impl Fn(&Row) -> bool,
) -> Vec<Occurrence<'_>> {
    let date = board.desk.view.date;
    let mut week = days_from(board, monday(date));
    let day = &mut week[date.weekday().num_days_from_monday() as usize];
    day.retain(keep);
    day.events
        .iter()
        .filter(|e| e.width > 1 && e.start < end && e.visual_end() > start)
        .map(|e| Occurrence {
            row: e.row,
            source: Some(e.source),
        })
        .collect()
}

// Keep inspector focus separate from the underlying board. Filtering or a
// refresh can change row order, so remember the selected ID, not its index.
fn parallel_index(
    rows: &[Occurrence<'_>],
    selected: Option<(Id, Option<TimeBlock>)>,
) -> Option<usize> {
    rows.iter()
        .position(|r| Some((r.item.id, r.source)) == selected)
        .or_else(|| (!rows.is_empty()).then_some(0))
}

impl Workbench {
    pub(in crate::desk::ui) fn parallel_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let CalendarDetails::Parallel { date, start, end } = self.nav.calendar_details else {
            return false;
        };
        if !matches!(key, "j" | "k" | "down" | "up" | "enter")
            || !matches!(self.nav.mode, Mode::Week | Mode::Month)
            || date != self.shown.view.date
            || !self.panes(f32::from(w.viewport_size().width)).inspector
        {
            return false;
        }
        let rows = parallel_rows(self.schedule(), start, end, |r| self.week_matches(r));
        let Some(index) = parallel_index(&rows, self.panels.parallel_focus) else {
            return true;
        };
        if key == "enter" {
            self.open_appointment(rows[index].item.id, date, rows[index].source, None, w, cx);
        } else {
            let next = if matches!(key, "j" | "down") {
                (index + 1).min(rows.len() - 1)
            } else {
                index.saturating_sub(1)
            };
            self.panels.parallel_focus = Some((rows[next].item.id, rows[next].source));
            self.panels.parallel_scroll.scroll_to_item(next);
            cx.notify();
        }
        true
    }

    pub(in crate::desk::ui) fn show_calendar_details(
        &mut self,
        details: CalendarDetails,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if self.form.is_some() || self.sending {
            return;
        }
        self.remember();
        self.nav.calendar_details = details;
        self.request_details(w);
        cx.notify();
    }

    pub(in crate::desk) fn show_date(
        &mut self,
        date: NaiveDate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_calendar_details(CalendarDetails::Date, w, cx);
        if self.shown.view.date != date {
            self.set_date(date, w, cx);
        }
    }

    pub(super) fn show_parallel(
        &mut self,
        date: NaiveDate,
        start: u32,
        end: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.panels.parallel_focus = None;
        self.panels.parallel_scroll = ScrollHandle::new();
        self.show_calendar_details(CalendarDetails::Parallel { date, start, end }, w, cx);
        if self.shown.view.date != date {
            self.set_date(date, w, cx);
        }
    }

    pub(in crate::desk::ui) fn calendar_inspector(
        &self,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if !matches!(self.nav.mode, Mode::Week | Mode::Month) || self.page == Page::Scopes {
            return None;
        }
        let desk = &self.shown;
        let date = desk.view.date;
        let date_heading = || {
            title(format!(
                "{} 月 {} 日   周{}",
                date.month(),
                date.day(),
                WEEK[date.weekday().num_days_from_monday() as usize]
            ))
        };
        if self.nav.filtering() && self.nav.ranges.empty() {
            return Some(
                inspect::inspector_panel("当日安排", width, cx)
                    .child(
                        column()
                            .flex_1()
                            .min_h_0()
                            .px_3()
                            .gap_0p5()
                            .child(date_heading())
                            .child(caption("工作范围已全部隐藏")),
                    )
                    .child(self.inspector_footer(cx)),
            );
        }
        let filtered = self.nav.filtering() || self.week_actor().is_some();
        let projects = active_projects(self.schedule());
        let project = match self.nav.calendar_details {
            CalendarDetails::Work => return None,
            CalendarDetails::Date | CalendarDetails::Parallel { .. } => None,
            CalendarDetails::Project(id) => projects.iter().copied().find(|s| s.id == id),
        };
        let parallel = match self.nav.calendar_details {
            CalendarDetails::Parallel {
                date: target,
                start,
                end,
            } if target == date => Some((start, end)),
            _ => None,
        };
        let rows = if let Some((start, end)) = parallel {
            parallel_rows(self.schedule(), start, end, |r| self.week_matches(r))
        } else {
            let mut rows = details_rows(self.schedule(), project.map(|p| p.id));
            rows.retain(|r| self.week_matches(r));
            rows
        };
        #[cfg(feature = "team")]
        let mut rows = rows;
        #[cfg(feature = "team")]
        if project.is_none() && parallel.is_none() {
            // A recorded run may be on another day or by a prior assignee.
            // Keep it reachable from its own cell without adding a fake plan.
            for row in self.agenda_rows() {
                if overview::on_calendar(row)
                    && self.dated_run(row, date).is_some()
                    && !rows.iter().any(|r| r.item.id == row.item.id)
                {
                    rows.push(Occurrence { row, source: None });
                }
            }
        }
        let mut content = column()
            .id(format!(
                "calendar-inspector-{date}-{parallel:?}-{}",
                project.map(|p| p.id).unwrap_or(desk.scope)
            ))
            .flex_1()
            .min_h_0()
            .px_3()
            .pb(px(16.))
            .gap_0p5();
        if parallel.is_none() {
            content = content.overflow_y_scroll();
        }
        if let Some(actor) = self.week_actor() {
            let hint = actor.full_name(self);
            content = content.child(
                control("clear-week-actor")
                    .min_w_0()
                    .text_size(px(12.))
                    .text_color(rgb(colors().accent))
                    .child(div().truncate().child(actor.name(self)))
                    .child("显示全部")
                    .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                    .on_click(cx.listener(|app, _, _, cx| app.pick_actor(None, cx))),
            );
        }
        if let Some((start, end)) = parallel {
            let period = match DayAxis::new(date, desk.zone) {
                Some(axis) if (start, end) != (0, axis.minutes) => axis.period(start, end),
                _ => "全天".into(),
            };
            content = content
                .child(date_heading())
                .child(
                    caption(format!("{period}   ·   {} 项", rows.len()))
                        .text_color(rgb(colors().amber)),
                )
                .child(
                    row()
                        .justify_between()
                        .child(
                            control("back-to-day")
                                .px_1()
                                .h(px(28.))
                                .text_color(rgb(colors().accent))
                                .child(icon(Icon::Left, colors().accent))
                                .child("全天安排")
                                .on_click(
                                    cx.listener(move |app, _, w, cx| app.show_date(date, w, cx)),
                                ),
                        )
                        .children((!rows.is_empty()).then(|| {
                            caption("↑ ↓ 选择    Enter 打开")
                                .text_size(px(11.))
                                .truncate()
                        })),
                );
        } else if let Some(s) = project {
            let tip = scope_caption(desk, s.id);
            content = content
                .child(
                    title(s.name.clone())
                        .id("calendar-project-heading")
                        .tooltip(move |w, cx| hover_note(&tip).build(w, cx)),
                )
                .child(caption(scope_caption(desk, s.id)));
            if let Some(span) = s.project.and_then(|p| p.active) {
                content = content.child(caption(format!(
                    "活动期   {} 至 {}",
                    span.start(),
                    span.through()
                )));
            }
            if let Some(due) = s.project.and_then(|p| p.due) {
                content =
                    content.child(caption(format!("◇ {due} 截止")).text_color(rgb(colors().amber)));
            }
            content = content
                .child(caption(format!("当前范围的相关工作 · {} 项", rows.len())).mt_3())
                .child(
                    control("back-agenda")
                        .child(icon(Icon::Left, colors().accent))
                        .child("当日安排")
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.show_calendar_details(CalendarDetails::Date, w, cx)
                        })),
                );
        } else {
            let stats =
                overview::totals_matching(self.schedule(), date, date, |r| self.week_matches(r));
            content = content
                .child(date_heading())
                .child(caption(if stats.blocks > 0 {
                    format!(
                        "已排 {} 项    ·    {}",
                        stats.blocks,
                        minutes(stats.covered)
                    )
                } else if filtered {
                    "当前筛选下暂无排期".to_string()
                } else {
                    "当天暂无排期".to_string()
                }));
            if stats.parallel > 0 {
                content = content.child(
                    control("parallel-day")
                        .px_0()
                        .min_w_0()
                        .justify_start()
                        .h(px(26.))
                        .child(
                            caption(format!("并行 {}", minutes(stats.parallel)))
                                .text_color(rgb(colors().amber)),
                        )
                        .child(caption(format!("计划累计 {}", minutes(stats.planned))).truncate())
                        .child(icon(Icon::Right, colors().amber))
                        .on_click(cx.listener(move |app, _, w, cx| app.open_day_parallel(w, cx))),
                );
            }
            if stats.blocks > 0 {
                content = content.child(caption(format!(
                    "计划剩余 {}    ·    已完成 {}",
                    minutes(stats.remaining()),
                    minutes(stats.done)
                )));
            }
            if let Some(record) = self.actual_summary(date, date) {
                content = content.child(
                    caption(format!(
                        "实际执行 {} 次    ·    累计 {}",
                        record.count,
                        record.label()
                    ))
                    .text_color(rgb(colors().positive))
                    .font_weight(FontWeight::MEDIUM),
                );
            }
            if self.nav.mode == Mode::Month {
                content = content.child(
                    row().mt_1().child(
                        control("open-week")
                            .text_color(rgb(colors().accent))
                            .child(icon(Icon::Calendar, colors().accent))
                            .child("在周历中查看")
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.set_mode(Mode::Week, w, cx);
                                if app.nav.mode == Mode::Week {
                                    app.nav.calendar_details = CalendarDetails::Date;
                                    // Show all seven days after leaving the month
                                    // sheet. Keep a true split inspector visible.
                                    if app.needs_detail_sheet(w) {
                                        app.panels.schedule_detail.clear_temporary();
                                    }
                                    app.week_scroll = ScrollHandle::new();
                                    cx.notify();
                                }
                            })),
                    ),
                );
            }
            for s in projects
                .iter()
                .filter(|s| s.project.is_some_and(|p| p.on(date) || p.due == Some(date)))
            {
                let id = s.id;
                let tip = scope_caption(desk, id);
                let mut button = control(format!("today-plan-{id}"))
                    .tooltip(move |w, cx| hover_note(&tip).build(w, cx))
                    .h(px(28.))
                    .px_1()
                    .text_size(px(13.))
                    .child(icon(Icon::Calendar, self.scope_tone(id).line))
                    .child(div().flex_1().truncate().child(s.name.clone()));
                if s.project.is_some_and(|p| p.due == Some(date)) {
                    button = button.child(caption("当日截止").text_color(rgb(colors().amber)));
                }
                content = content.child(button.child(icon(Icon::Right, colors().muted)).on_click(
                    cx.listener(move |app, _, w, cx| {
                        app.show_calendar_details(CalendarDetails::Project(id), w, cx)
                    }),
                ));
            }
        }
        let empty_day = rows.is_empty() && parallel.is_none() && project.is_none();
        if !empty_day {
            content = content.child(div().h(px(1.)).flex_none().bg(rgb(colors().border)).my_2());
        }
        if rows.is_empty() && !empty_day {
            content = content.child(caption(if parallel.is_some() {
                "此时段没有并行安排"
            } else {
                "暂无工作项"
            }));
        }
        if parallel.is_some() {
            let selected = parallel_index(&rows, self.panels.parallel_focus);
            let mut list = column()
                .id("parallel-rows")
                .flex_1()
                .min_h_0()
                .gap_0p5()
                .overflow_y_scroll()
                .track_scroll(&self.panels.parallel_scroll);
            for (i, row) in rows.into_iter().enumerate() {
                let item = self.detail_row(row, false, cx).border_1();
                list = list.child(if Some(i) == selected {
                    item.bg(rgb(colors().selected_tint))
                        .border_color(rgb(colors().focus))
                        .hover(|s| s.bg(rgb(colors().selected_tint)))
                } else {
                    item.border_color(rgb(colors().panel))
                });
            }
            content = content.child(list);
        } else {
            for r in rows {
                content = content.child(self.detail_row(r, project.is_some(), cx));
            }
        }
        Some(
            inspect::inspector_panel(
                if parallel.is_some() {
                    "并行日程"
                } else if project.is_some() {
                    "项目详情"
                } else {
                    "当日安排"
                },
                width,
                cx,
            )
            .child(content)
            .child(self.inspector_footer(cx)),
        )
    }

    fn detail_row(
        &self,
        occurrence: Occurrence<'_>,
        project: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Occurrence { row: r, source } = occurrence;
        let desk = &self.shown;
        let date = desk.view.date;
        let id = r.item.id;
        let (status, color) = inspect::status(r);
        let tone = self.scope_tone(r.item.home);
        let mut line = row()
            .id(format!("day-row-{id}-{:?}", source.map(|b| b.start)))
            .flex_none()
            .min_w_0()
            .gap_1p5()
            .px_1()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)));
        let mut target = date;
        let active = r.item.status.is_active();
        let info = if project {
            let when = if let Some(b) = source {
                target = b.start.with_timezone(&desk.zone).date_naive();
                format!(
                    "{}  {}",
                    target.format("%m-%d"),
                    agenda::time_label(desk, b)
                )
            } else if let Some(due) = r.item.due {
                target = due;
                format!("{} 截止", due.format("%m-%d"))
            } else {
                "未排期".into()
            };
            caption(format!("{when}    ·    {status}"))
        } else {
            let visible = source
                .filter(|_| self.week_matches(r))
                .and_then(|b| clipped(b, date, desk.zone));
            let offset = visible.is_some_and(|b| {
                agenda::ambiguous(b, desk.zone) || transition_minutes(b, desk.zone).is_some()
            });
            let display = |instant: DateTime<Utc>| {
                if offset {
                    instant
                        .with_timezone(&desk.zone)
                        .format("%R %:z")
                        .to_string()
                } else {
                    hhmm(clock(instant, date, desk.zone))
                }
            };
            let times = if let Some(block) = visible {
                column()
                    .child(
                        mono(display(block.start))
                            .text_size(px(12.))
                            .line_height(px(16.)),
                    )
                    .child(
                        mono(display(block.end))
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .text_color(rgb(colors().muted)),
                    )
            } else if self.week_matches(r) && r.item.due == Some(date) {
                caption("截止").text_color(rgb(colors().amber))
            } else {
                caption("实际").text_color(rgb(colors().positive))
            };
            line = line.child(times.w(px(if offset { 90. } else { 40. })).flex_none());
            if r.item.due == Some(date) && active && visible.is_some() {
                caption(format!("当日截止  ·  {status}")).text_color(rgb(colors().amber))
            } else if !active || !r.ready {
                caption(status).text_color(rgb(color))
            } else {
                caption(agenda::scope_name(desk, r.item.home)).truncate()
            }
        };
        let label = if project {
            r.item.title.as_str()
        } else {
            appointment_label(&r.item.title, date)
        };
        let mut name = div()
            .min_w_0()
            .w_full()
            .overflow_hidden()
            .text_size(px(13.))
            .line_height(px(17.))
            .whitespace_normal()
            .line_clamp(3)
            .text_ellipsis()
            .max_h(px(51.))
            .child(crate::reading::inline(label));
        if !active {
            name = name.line_through().text_color(rgb(colors().muted));
        }
        let tooltip = self.appointment_note(r);
        let body = column()
            .flex_1()
            .pl_2()
            .border_l_2()
            .border_color(rgb(if active { tone.line } else { colors().edge }))
            .child(name)
            .child(info.text_size(px(11.5)).line_height(px(15.)).truncate());
        #[cfg(feature = "team")]
        let (body, tooltip) = {
            let mut body = body;
            let mut tooltip = tooltip;
            if let Some(run) = self.dated_run(r, date) {
                let actual = self.run_description(run);
                let plan = run
                    .planned
                    .map(|b| {
                        format!(
                            "{} {}",
                            b.start.with_timezone(&desk.zone).format("%m/%d"),
                            agenda::time_label(desk, b)
                        )
                    })
                    .unwrap_or_else(|| "未排期".to_string());
                if r.item
                    .execution
                    .runs
                    .last()
                    .is_some_and(|last| last.id != run.id)
                {
                    tooltip.push_str(&format!("\n当日执行   {actual}"));
                }
                if run.planned != source {
                    tooltip.push_str(&format!("\n执行时计划 {plan}"));
                    body = body.child(
                        caption(format!("执行时计划  {plan}"))
                            .text_size(px(11.))
                            .line_height(px(15.))
                            .truncate(),
                    );
                }
                body = body.child(
                    caption(actual)
                        .text_size(px(11.))
                        .line_height(px(15.))
                        .truncate()
                        .text_color(rgb(colors().positive)),
                );
            } else if let Some(actor) = self.event_executor(r) {
                body = body.child(actor.caption());
            }
            (body, tooltip)
        };
        line = line
            .child(body)
            .children(
                matches!(self.nav.calendar_details, CalendarDetails::Parallel { .. })
                    .then(|| icon(Icon::Right, colors().muted)),
            )
            .tooltip(move |w, cx| hover_work(&tooltip).build(w, cx))
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                app.open_appointment(id, target, source, None, w, cx)
            }));
        // A deadline or a historical execution is not a scheduled block.
        if project || source.is_some() {
            let day = (self.nav.mode == Mode::Month && !project).then_some(date);
            self.draggable(line, r, source, day, cx)
        } else {
            line
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_sheet_tracks_only_visible_intersections_and_all_day_skips_solitary_work() {
        let mut desk = super::super::tests::calendar_fixture();
        let date = desk.view.date;
        let rows = &mut Arc::make_mut(&mut desk.view).rows;
        rows[3].item.due = Some(date);
        let ids = |start, end| {
            parallel_rows((&desk).into(), start, end, |_| true)
                .iter()
                .map(|r| r.item.id.as_u128())
                .collect::<Vec<_>>()
        };
        assert_eq!(ids(0, 30), [10, 11]);
        assert_eq!(ids(30, 55), [11, 12]);
        assert_eq!(ids(0, 1440), [10, 11, 12]);
        let entries = parallel_rows((&desk).into(), 0, 1440, |_| true);
        assert_eq!(parallel_index(&entries, None), Some(0));
        assert_eq!(
            parallel_index(&entries, Some((Id::from_u128(12), entries[2].source))),
            Some(2)
        );
        assert_eq!(
            parallel_index(&entries, Some((Id::from_u128(99), None))),
            Some(0)
        );
        assert_eq!(parallel_index(&[], None), None);
        assert!(ids(60, 120).is_empty());
        assert!(parallel_rows((&desk).into(), 0, 1440, |r| r.item.id.as_u128() != 11).is_empty());
    }
}
