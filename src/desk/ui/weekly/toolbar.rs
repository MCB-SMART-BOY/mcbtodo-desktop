use super::*;

impl Workbench {
    pub(super) fn week_toolbar(
        &self,
        week: &Week,
        groups: &[days::Group<'_>],
        today: NaiveDate,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let p = &self.weekly;
        let count = if p.checking {
            p.choices.len()
        } else {
            days::count(groups)
        };
        let range = format!(
            "{} – {}",
            week.monday.format("%Y/%m/%d"),
            week.through
                .format(if week.monday.year() == week.through.year() {
                    "%m/%d"
                } else {
                    "%Y/%m/%d"
                })
        );
        let location = week
            .scope
            .map_or_else(|| "全部可见范围".to_owned(), |id| label(week, id));
        let current = (week.monday..=week.through).contains(&today);
        let mut nav = row().flex_none().gap_0();
        if p.choices.is_empty() && !p.checking {
            for (id, name, icon_kind, day) in [
                (
                    "prev-week",
                    "上周",
                    Some(Icon::Left),
                    week.monday.checked_sub_days(Days::new(7)),
                ),
                ("current-week", "本周", None, Some(today)),
                (
                    "next-week",
                    "下周",
                    Some(Icon::Right),
                    week.monday.checked_add_days(Days::new(7)),
                ),
            ] {
                if let Some(day) = day {
                    let select_current = current && icon_kind.is_none();
                    nav = nav.child(
                        control(id)
                            .aria_label(name)
                            .px_2()
                            .when(select_current, |d| d.text_color(rgb(colors().accent)))
                            .child(if let Some(kind) = icon_kind {
                                icon(kind, colors().subtle)
                            } else {
                                div().child(name)
                            })
                            .tooltip(move |w, cx| calendar::hover_note(name).build(w, cx))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if !app.current_week() || !app.weekly.choices.is_empty() {
                                    return;
                                }
                                if select_current {
                                    app.weekly.filter(Show::All);
                                    cx.notify();
                                } else {
                                    app.load_week(day, w, cx);
                                }
                            })),
                    );
                }
            }
        }
        let mut line = row()
            .flex_wrap()
            .gap_1()
            .flex_none()
            .child(title(range).text_size(px(14.)).flex_none())
            .child(nav)
            .child(
                caption(chrome::item_count(count, week.rows.len()))
                    .pl_1()
                    .flex_none(),
            );
        let info = format!("{location} · {}", week.timezone);
        if width >= 740. {
            line = line.child(caption(info.clone()).min_w_0().truncate().flex_1().pl_2());
        }
        let mut toolbar = column()
            .gap_1()
            .flex_none()
            .py_2()
            .border_b_1()
            .border_color(rgb(colors().border))
            .child(line);
        if width < 740. {
            toolbar = toolbar.child(caption(info).truncate().line_height(px(18.)));
        }
        if p.checking {
            return toolbar;
        }
        let mut filters = segments().max_w_full().flex_wrap();
        for show in [
            Show::All,
            Show::Today,
            Show::Active,
            Show::Overdue,
            Show::Overlap,
        ] {
            if show == Show::Overlap && p.overlaps.is_empty() {
                continue;
            }
            if show == Show::Today && !current && p.show != Show::Today {
                continue;
            }
            let selected = p.show == show;
            filters = filters.child(
                segment(show.name(), selected, if width < 440. { 48. } else { 60. })
                    .aria_selected(selected)
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.current_week() {
                            app.weekly.filter(show);
                            cx.notify();
                        }
                    })),
            );
        }
        let mut tools = row().flex_wrap().gap_1().child(filters);
        if !groups.is_empty() {
            let expand = groups.iter().any(|g| p.hidden.contains(&g.day));
            let visible_days: Vec<_> = groups.iter().map(|g| g.day).collect();
            tools = tools.child(
                control("weekly-fold")
                    .text_size(px(12.))
                    .px_1()
                    .child(if expand {
                        "全部展开"
                    } else {
                        "全部折叠"
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.current_week() {
                            if expand {
                                app.weekly.hidden.clear();
                            } else {
                                app.weekly.hidden.extend(visible_days.iter().copied());
                            }
                            app.weekly.expanded = None;
                            cx.notify();
                        }
                    })),
            );
        }
        if !p.choices.is_empty() {
            tools = tools.child(caption("翻周前请先核对或清空选择。"));
        } else if !p.overlaps.is_empty() && width >= 740. {
            tools = tools.child(
                caption(format!("本周 {} 项时间重叠", p.overlaps.len()))
                    .text_color(rgb(colors().amber))
                    .pl_2(),
            );
        }
        toolbar.child(tools)
    }

    pub(super) fn week_list(
        &self,
        week: &Week,
        groups: &[days::Group<'_>],
        today: NaiveDate,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut body = column().flex_none();
        if self.weekly.removed > 0 {
            body = body.child(
                caption(format!(
                    "{} 项已变化或不再可见，请重新选择。",
                    self.weekly.removed
                ))
                .py_2()
                .text_color(rgb(colors().amber)),
            );
        }
        if groups.is_empty() {
            return body.child(
                caption(match self.weekly.show {
                    Show::All => "这一周没有可见工作。",
                    Show::Today => "今天没有排期或截止的工作。",
                    Show::Active => "这一周没有未完成的工作。",
                    Show::Overdue => "这一周没有已逾期的工作。",
                    Show::Overlap => "这一周未发现时间重叠。",
                })
                .py_4(),
            );
        }
        let ready = self.week_navigation_ready(cx);
        for group in groups {
            let day = group.day;
            let closed = self.weekly.hidden.contains(&day);
            let label = group.title(today);
            let n = group.items.len();
            let key = day.map_or_else(|| "backlog".into(), |d| d.to_string());
            let current = day == Some(today);
            // Keep disclosure and navigation as siblings. In particular a click
            // on a folded date must never reopen it before leaving the page.
            let fold = control(format!("week-group-{key}"))
                .aria_label(format!(
                    "{} {label} · {n} 项",
                    if closed { "展开" } else { "收起" }
                ))
                .aria_expanded(!closed)
                .size(px(pane::ROW_HEIGHT))
                .px_0()
                .justify_center()
                .child(icons::icon_at(
                    if closed { Icon::Right } else { Icon::Down },
                    colors().muted,
                    13.,
                ))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.current_week() {
                        pane::toggle_hidden(&mut app.weekly.hidden, day);
                        cx.notify();
                    }
                }));
            let heading = title(label)
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .text_color(rgb(if current {
                    colors().accent
                } else {
                    colors().text
                }));
            let line = row()
                .mt_2()
                .gap_1()
                .flex_none()
                .items_center()
                .when(current, |d| d.rounded(px(5.)).bg(rgb(colors().soft)))
                .child(fold);
            let line = if let Some(date) = day
                && ready
            {
                let hint = format!("查看当前日程范围的 {date}，保留周页选择");
                line.child(
                    control(format!("week-agenda-{date}"))
                        .aria_label(hint.clone())
                        .min_w_0()
                        .h(px(pane::ROW_HEIGHT))
                        .px_1()
                        .child(heading)
                        .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.week_navigation_ready(cx) && app.weekly.can_open_day(date) {
                                app.close_week(w, cx);
                                app.go_day(date, w, cx);
                            }
                        })),
                )
            } else {
                line.child(heading.px_1())
            };
            let line = line.child(caption(format!("{n} 项")).flex_none());
            body = body.child(line);
            if !closed {
                for entry in &group.items {
                    body = body.child(self.week_row(week, entry, compact, today, ready, cx));
                }
            }
        }
        body
    }
}
