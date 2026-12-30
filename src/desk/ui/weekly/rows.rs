//! The fast path is one line. Scope, permissions and deadline choices
//! expand in place without changing the observed work or its destination.
use super::*;

fn rights(row: &WeekRow) -> &'static str {
    match (row.can_draft, row.can_write) {
        (true, true) => "可起草、可写",
        (true, false) => "可起草",
        (false, true) => "可写",
        (false, false) => "只读",
    }
}

impl days::Entry<'_> {
    // Keep the clock column aligned. Show an offset transition or a carry-in
    // with its original endpoints on the detail line, never as a clipped date.
    fn schedule(&self, desk: &Desk) -> (String, Vec<String>) {
        let mut clock = if self.day.is_some() {
            "仅截止"
        } else {
            "未排期"
        }
        .to_owned();
        let mut details = Vec::new();
        for &b in &self.slots {
            let start = b.start.with_timezone(&desk.zone);
            let span = agenda::time_label(desk, b);
            if self.slots.first() == Some(&b) {
                if self.day == Some(start.date_naive()) && span.chars().count() <= 13 {
                    clock = span;
                    continue;
                }
                clock = if self.day == Some(start.date_naive()) {
                    start.format("%R %:z").to_string()
                } else {
                    "跨日延续".into()
                };
            }
            details.push(format!("{} {span}", start.format("%Y/%m/%d")));
        }
        (clock, details)
    }
}

impl Workbench {
    fn visit_week_work(&mut self, id: Id, scope: Id, w: &mut Window, cx: &mut Context<Self>) {
        if !self.week_navigation_ready(cx) || !self.weekly.can_open_scope(self.shown.scope, scope) {
            return;
        }
        let Some(Display::List(week)) = &self.weekly.display else {
            return;
        };
        let Some(item) = week
            .rows
            .iter()
            .find(|r| r.id == id && r.targets.contains(&scope))
        else {
            return;
        };
        let inbox = item.inbox;
        self.close_week(w, cx);
        if self.shown.scope != scope {
            // Inbox entries are not board rows. Only a work ID may be
            // resolved against the new board after an authorized switch.
            if !inbox {
                self.room.jump = Some((scope, id, false));
            }
            self.choose_scope(scope, Page::Board, w, cx);
        } else if inbox {
            #[cfg(feature = "inbox")]
            self.show_inbox(id, w, cx);
            #[cfg(not(feature = "inbox"))]
            {
                self.notice = Some("请在支持收件箱的客户端打开此条目。".into());
            }
        } else if self.shown.view.rows.iter().any(|r| r.item.id == id) {
            self.inspect_visible_work(id, w, cx);
        } else {
            self.error = Some("原工作已无法查看，请重新选择。".into());
        }
    }

    fn week_disclosure(&self, key: Expand, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, id, day) = match key {
            Expand::Due(id, day) => ("due", id, day),
            Expand::Targets(id, day) => ("targets", id, day),
        };
        let expanded = self.weekly.expanded == Some(key);
        control(format!("week-{name}-{id}-{day:?}"))
            .aria_expanded(expanded)
            .px_1()
            .gap_1()
            .text_size(px(12.))
            .when(expanded, |s| s.bg(rgb(colors().select)))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.current_week() {
                    app.weekly.expanded = (!expanded).then_some(key);
                    cx.notify();
                }
            }))
    }

    pub(super) fn week_row(
        &self,
        week: &Week,
        entry: &days::Entry<'_>,
        compact: bool,
        today: NaiveDate,
        ready: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let r = entry.row;
        let id = r.id;
        let key = format!("{id}-{:?}", entry.day);
        let c = colors();
        let choice = self.weekly.choices.get(&id);
        let state = if r.inbox {
            "收件箱"
        } else {
            inspect::work_status(r.status)
        };
        let home = week.names.get(&r.home).map_or("范围", String::as_str);
        let open = ready
            .then_some(self.shown.scope)
            .filter(|s| r.targets.contains(s));
        let mut hint = format!(
            "{}\n归属 {} · {}\n{id}",
            crate::reading::plain(&r.title),
            label(week, r.home),
            rights(r)
        );
        if open.is_some() {
            hint.push_str("\n点标题查看工作");
        } else if !r.targets.is_empty() {
            hint.push_str("\n点标题查看可打开的范围");
        }
        let targets = Expand::Targets(id, entry.day);
        let title = div()
            .id(format!("weekly-work-{key}"))
            .flex_1()
            .min_w_0()
            .py_1()
            .text_size(px(14.))
            .line_height(px(21.))
            .font_weight(FontWeight::MEDIUM)
            .child(crate::reading::inline(&r.title))
            .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
            .when(open.is_none() && !r.targets.is_empty(), |d| {
                d.aria_label(format!("查看可打开的范围 · {}", r.title))
                    .aria_expanded(self.weekly.expanded == Some(targets))
                    .cursor_pointer()
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.current_week() {
                            app.weekly.expanded =
                                (app.weekly.expanded != Some(targets)).then_some(targets);
                            cx.notify();
                        }
                    }))
            })
            .when_some(open, |d, scope| {
                d.aria_label(format!("打开工作 · {}", r.title))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(colors().accent)))
                    .on_click(
                        cx.listener(move |app, _, w, cx| app.visit_week_work(id, scope, w, cx)),
                    )
            });
        let scope = self
            .week_disclosure(Expand::Targets(id, entry.day), cx)
            .aria_label(format!("范围与权限 · {home} · {}", rights(r)))
            .tooltip(|w, cx| calendar::hover_note("查看范围与权限").build(w, cx))
            .min_w_0()
            .justify_start()
            .when(compact, |d| d.flex_1())
            .when(!compact, |d| d.w(px(190.)))
            .child(
                div()
                    .size(px(7.))
                    .rounded_full()
                    .flex_none()
                    .bg(rgb(self.scope_tone(r.home).line)),
            )
            .child(div().min_w_0().truncate().child(home.to_string()))
            .child(icon(Icon::Down, c.muted).flex_none());
        let status = caption(if !r.can_write && !r.can_draft {
            format!("{state} · 只读")
        } else {
            state.to_owned()
        })
        .flex_none();

        let (clock, mut details) = entry.schedule(&self.shown);
        let mut time = column()
            .flex_none()
            .w(px(108.))
            .child(mono(clock).text_color(rgb(c.subtle)));
        if let Some(hit) = entry.overlap
            && let Some(other) = week.rows.get(hit.other)
        {
            let marker = format!(
                "{} 重叠",
                hit.shared
                    .start
                    .with_timezone(&self.shown.zone)
                    .format("%R")
            );
            let hint = format!(
                "{} {} · 当日首次重叠\n本项 {}，与「{}」{} 的时段相交。仅比较同一执行者或均未指派的工作。",
                hit.day,
                agenda::time_label(&self.shown, hit.shared),
                agenda::time_label(&self.shown, hit.block),
                crate::reading::plain(&other.title)
                    .chars()
                    .take(56)
                    .collect::<String>(),
                agenda::short_code(other.id)
            );
            time = time.child(
                div()
                    .id(format!("week-overlap-{key}"))
                    .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
                    .child(caption(marker).text_size(px(11.)).text_color(rgb(c.amber))),
            );
        }
        let overdue = days::overdue(r, today);
        let due = r.due.map(|date| {
            let verb = if overdue { "逾期" } else { "截止" };
            if choice.is_some() {
                details.push(format!("原截止日 {date}"));
            } else if date.year() != entry.day.unwrap_or(week.monday).year() {
                details.push(format!("截止日 {date}"));
            }
            format!("{verb} {}", date.format("%m/%d"))
        });
        let mut action = div().flex_none().w(px(108.)).flex().justify_end();
        if editable(r) {
            let text = choice.map_or_else(
                || due.unwrap_or_else(|| "拟定截止".into()),
                |ch| format!("拟定 {}", ch.due.format("%m/%d")),
            );
            action = action.child(
                self.week_disclosure(Expand::Due(id, entry.day), cx)
                    .aria_label(format!("拟定截止 · {} · {text}", r.title))
                    .child(text)
                    .child(icon(Icon::Down, c.muted))
                    .when(overdue, |d| d.text_color(rgb(c.amber)))
                    .when(choice.is_some(), |d| {
                        d.text_color(rgb(c.accent)).bg(rgb(c.select))
                    }),
            );
        } else {
            action = action.child(
                caption(due.unwrap_or_else(|| "无截止".into()))
                    .when(overdue, |d| d.text_color(rgb(c.amber))),
            );
        }

        let mut body = column()
            .flex_none()
            .py_1()
            .px_2()
            .border_b_1()
            .border_color(rgb(c.rule));
        body = if compact {
            body.child(row().child(time).child(title)).child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .child(scope.min_w(px(54.)))
                    .child(status)
                    .child(action),
            )
        } else {
            body.child(
                row()
                    .min_h(px(34.))
                    .child(time)
                    .child(title)
                    .child(scope)
                    .child(status.w(px(86.)))
                    .child(action),
            )
        };
        if !details.is_empty() {
            body = body.child(
                caption(details.join(" · "))
                    .line_height(px(20.))
                    .when(!compact, |d| d.pl(px(116.))),
            );
        }
        if self.weekly.expanded == Some(Expand::Targets(id, entry.day)) {
            let mut open = row().flex_wrap().gap_1().child(caption(format!(
                "归属 {} · {} · {}",
                label(week, r.home),
                rights(r),
                agenda::short_code(id)
            )));
            if !self.weekly.choices.is_empty() && r.targets.iter().any(|&s| s != self.shown.scope) {
                open = open.child(caption("切换范围前请先保存草稿或清空选择。"));
            }
            for &scope in &r.targets {
                if !ready || !self.weekly.can_open_scope(self.shown.scope, scope) {
                    continue;
                }
                let verb = if self.shown.scope != scope {
                    if r.inbox {
                        "进入范围"
                    } else {
                        "切换并打开"
                    }
                } else {
                    "打开"
                };
                let name = format!("{verb} · {}", label(week, scope));
                open = open.child(
                    control(format!("visit-{key}-{scope}"))
                        .max_w_full()
                        .child(div().min_w_0().truncate().child(name))
                        .child(icon(Icon::Right, c.muted))
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.visit_week_work(id, scope, w, cx)),
                        ),
                );
            }
            body = body.child(open);
        }
        if editable(r) && self.weekly.expanded == Some(Expand::Due(id, entry.day)) {
            let mut buttons = row().flex_wrap().gap_1().child(caption("选择截止日"));
            for i in 0..7 {
                let day = week.monday.checked_add_days(Days::new(i)).unwrap();
                if r.due == Some(day) {
                    continue;
                }
                let selected = choice.is_some_and(|c| c.due == day);
                buttons = buttons.child(
                    control(format!("day-{key}-{i}"))
                        .aria_label(format!("{} 拟定截止 {day}", r.title))
                        .aria_selected(selected)
                        .px_2()
                        .child(format!(
                            "{}{} {}",
                            if selected { "✓ " } else { "" },
                            weekday(day),
                            day.format("%m/%d")
                        ))
                        .when(selected, |s| s.bg(rgb(colors().select)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !app.current_week() {
                                return;
                            }
                            app.weekly.pick(id, day);
                            cx.notify();
                        })),
                );
            }
            body = body.child(buttons);
            if let Some(c) = choice {
                let mut target = row().flex_wrap().gap_1().child(caption("草稿范围"));
                for &scope in &r.targets {
                    target = target.child(
                        control(format!("target-{key}-{scope}"))
                            .aria_selected(scope == c.scope)
                            .max_w_full()
                            .child(div().min_w_0().truncate().child(format!(
                                "{}{}",
                                if scope == c.scope { "✓ " } else { "" },
                                label(week, scope)
                            )))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if app.current_week()
                                    && let Some(c) = app.weekly.choices.get_mut(&id)
                                    && c.work.targets.contains(&scope)
                                {
                                    c.scope = scope;
                                    cx.notify();
                                }
                            })),
                    );
                }
                body = body.child(target);
            }
        }
        body
    }
}
