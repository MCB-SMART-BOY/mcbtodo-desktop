//! One immutable weekly read. A queue contains intent only. Re-expand each
//! target against a fresh cursor before creating its own reviewable draft.
use super::*;
use chrono::{Days, NaiveDate};
use gpui_kit::prelude::FluentBuilder as _;
use mcbtodo_client::model::workspace::{Week, WeekRow};
use std::collections::BTreeMap;

mod impact;
#[cfg(feature = "team")]
pub(in crate::desk) use impact::consequences;

struct Choice {
    work: WeekRow,
    scope: Id,
    due: NaiveDate,
}
enum Display {
    Loading(Id),
    Error(String),
    List(Week),
    Finish(Id, String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Expand {
    Due(Id),
    Targets(Id),
}

#[derive(Default)]
pub(in crate::desk) struct Planner {
    seen: Option<Observation>,
    display: Option<Display>,
    choices: BTreeMap<Id, Choice>,
    checking: bool,
    removed: usize,
    expanded: Option<Expand>,
}

impl Planner {
    pub(in crate::desk) fn is_open(&self) -> bool {
        self.display.is_some()
    }
    pub(in crate::desk) fn submitted(&mut self, scope: Id, edits: &[(Id, NaiveDate)]) {
        self.choices
            .retain(|id, c| c.scope != scope || !edits.contains(&(*id, c.due)));
    }
    fn groups(&self) -> BTreeMap<Id, Vec<(Id, NaiveDate)>> {
        let mut groups = BTreeMap::<_, Vec<_>>::new();
        for (&id, c) in &self.choices {
            groups.entry(c.scope).or_default().push((id, c.due));
        }
        groups
    }
    fn accept(&mut self, week: Week) {
        let before = self.choices.len();
        let rows = week
            .rows
            .iter()
            .map(|r| (r.id, r))
            .collect::<HashMap<_, _>>();
        self.choices.retain(|id, c| {
            rows.get(id)
                .is_some_and(|r| **r == c.work && r.can_draft && r.targets.contains(&c.scope))
        });
        self.removed = before - self.choices.len();
        self.checking = false;
        self.expanded = None;
        self.display = Some(Display::List(week));
    }
}
fn label(week: &Week, id: Id) -> String {
    format!(
        "{} · {:.8}",
        week.names.get(&id).map_or("范围", String::as_str),
        id.to_string()
    )
}
impl Workbench {
    pub(super) fn open_week(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending
            || self.read_denied
            || self.offline.is_some()
            || self.form.is_some()
            || self.room.editing()
            || self.shown.confirm
            || self.settings.is_some()
            || self.palette.is_some()
            || self.lookup.is_some()
        {
            self.notice = Some("请先结束编辑或确认，再查看一周。".into());
            cx.notify();
            return;
        }
        #[cfg(feature = "team")]
        if self.team_panel.editing() {
            return;
        }
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        if !self
            .weekly
            .seen
            .as_ref()
            .is_some_and(|o| o.same_identity(&self.shown))
        {
            self.weekly = Planner::default();
        }
        let day = self
            .weekly
            .choices
            .values()
            .next()
            .map_or(self.shown.view.date, |c| c.due);
        self.load_week(day, w, cx);
    }
    fn load_week(&mut self, day: NaiveDate, w: &mut Window, cx: &mut Context<Self>) {
        let desk = self.shown.clone();
        let token = Id::new_v4();
        self.weekly.seen = Some(Observation::capture(&desk));
        self.weekly.display = Some(Display::Loading(token));
        w.focus(&self.focus, cx);
        cx.spawn_in(w, async move |this, cx| {
            let result = cx.background_spawn(async move { desk.my_week(day) }).await;
            let _ = this.update_in(cx, |app, _, cx| {
                if matches!(app.weekly.display,Some(Display::Loading(t)) if t==token)
                    && app.current_week()
                {
                    match result {
                        Ok(week) => app.weekly.accept(week),
                        Err(e) => {
                            app.weekly.display = Some(Display::Error(e.to_string()));
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    fn current_week(&self) -> bool {
        self.weekly.seen.as_ref() == Some(&Observation::capture(&self.shown))
            && self.offline.is_none()
            && !self.read_denied
    }
    // Dismiss only the projection. Choices survive until the next authorized read.
    pub(super) fn close_week(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.weekly.display = None;
        w.focus(&self.focus, cx);
        cx.notify();
    }
    fn week_disclosure(
        &self,
        key: Expand,
        label: impl Into<String>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (name, id) = match key {
            Expand::Due(id) => ("due", id),
            Expand::Targets(id) => ("targets", id),
        };
        let expanded = self.weekly.expanded == Some(key);
        control(format!("week-{name}-{id}"))
            .aria_expanded(expanded)
            .child(div().min_w_0().truncate().child(label.into()))
            .child(icon(Icon::Down, colors().muted))
            .when(expanded, |s| s.bg(rgb(colors().select)))
            .on_click(cx.listener(move |app, _, _, cx| {
                if app.current_week() {
                    app.weekly.expanded = (!expanded).then_some(key);
                    cx.notify();
                }
            }))
    }

    fn week_row(&self, week: &Week, r: &WeekRow, compact: bool, cx: &mut Context<Self>) -> Div {
        let id = r.id;
        let choice = self.weekly.choices.get(&id);
        let mut times = r
            .blocks
            .iter()
            .map(|b| {
                format!(
                    "{} {}",
                    b.start.with_timezone(&self.shown.zone).format("%m/%d"),
                    agenda::time_label(&self.shown, *b)
                )
            })
            .collect::<Vec<_>>();
        if let Some(due) = r.due {
            times.push(format!("截止 {due}"));
        }
        let state = if r.inbox {
            "收件箱"
        } else {
            inspect::work_status(r.status)
        };
        let rights = match (r.can_draft, r.can_write) {
            (true, true) => "可起草、可写",
            (true, false) => "可起草",
            (false, true) => "可写",
            (false, false) => "只读",
        };
        let home = week.names.get(&r.home).map_or("范围", String::as_str);
        let hint = format!(
            "{} · {}\n{} · {id}",
            crate::reading::plain(&r.title),
            label(week, r.home),
            rights
        );
        let info = column()
            .gap_1()
            .child(
                row()
                    .child(icon(Icon::Calendar, colors().muted).flex_none())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(14.))
                            .line_height(px(20.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(crate::reading::inline(&r.title)),
                    )
                    .child(caption(state).flex_none()),
            )
            .child(
                row()
                    .gap_1()
                    .id(format!("weekly-work-{id}"))
                    .child(if r.targets.is_empty() {
                        caption(home.to_owned())
                            .min_w_0()
                            .truncate()
                            .into_any_element()
                    } else {
                        self.week_disclosure(Expand::Targets(id), home, cx)
                            .aria_label(format!("打开范围 · {home}"))
                            .min_w_0()
                            .into_any_element()
                    })
                    .child(caption(rights).flex_none())
                    .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx)),
            )
            .when(!times.is_empty(), |info| {
                info.child(caption(times.join(" · ")).line_height(px(20.)))
            });
        let editable = r.can_draft && !r.inbox && r.status.is_active();
        let mut body = column().flex_none().gap_1();
        if editable {
            let action = choice.map_or_else(
                || "拟定截止".into(),
                |c| format!("拟定 {}", c.due.format("%m/%d")),
            );
            let due = self
                .week_disclosure(Expand::Due(id), action, cx)
                .when(choice.is_some(), |d| d.text_color(rgb(colors().accent)));
            body = if compact {
                body.child(info).child(row().child(due))
            } else {
                body.child(row().gap_4().child(info.flex_1()).child(due))
            };
        } else {
            body = body.child(info);
        }
        if self.weekly.expanded == Some(Expand::Targets(id)) {
            let mut open = row().flex_wrap().gap_1();
            for &scope in &r.targets {
                let name = label(week, scope);
                open = open.child(
                    control(format!("visit-{id}-{scope}"))
                        .max_w_full()
                        .child(div().min_w_0().truncate().child(name))
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !app.current_week() || app.sending {
                                return;
                            }
                            app.close_week(w, cx);
                            if app.shown.scope == scope {
                                app.inspect_visible_work(id, w, cx);
                            } else {
                                app.room.jump = Some((scope, id, false));
                                app.choose_scope(scope, Page::Board, w, cx);
                            }
                        })),
                );
            }
            body = body.child(open);
        }
        if editable && self.weekly.expanded == Some(Expand::Due(id)) {
            let mut buttons = row().flex_wrap().gap_1().child(caption("选择截止日"));
            for i in 0..7 {
                let day = week.monday.checked_add_days(Days::new(i)).unwrap();
                if r.due == Some(day) {
                    continue;
                }
                let selected = choice.is_some_and(|c| c.due == day);
                buttons = buttons.child(
                    control(format!("day-{id}-{i}"))
                        .aria_label(format!("{} 拟定截止 {day}", r.title))
                        .aria_selected(selected)
                        .px_2()
                        .child(format!(
                            "{}{}",
                            if selected { "✓ " } else { "" },
                            day.format("%m/%d")
                        ))
                        .when(selected, |s| s.bg(rgb(colors().select)))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if !app.current_week() {
                                return;
                            }
                            let p = &mut app.weekly;
                            if selected {
                                p.choices.remove(&id);
                            } else if let Some(c) = p.choices.get_mut(&id) {
                                c.due = day;
                            } else if let Some(Display::List(w)) = &p.display
                                && let Some(item) = w.rows.iter().find(|item| item.id == id)
                            {
                                p.choices.insert(
                                    id,
                                    Choice {
                                        work: item.clone(),
                                        scope: item.home,
                                        due: day,
                                    },
                                );
                            }
                            cx.notify();
                        })),
                );
            }
            body = body.child(buttons);
            if let Some(c) = choice {
                let mut target = row().flex_wrap().gap_1().child(caption("草稿范围"));
                for &scope in &r.targets {
                    target = target.child(
                        control(format!("target-{id}-{scope}"))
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

    fn week_footer(&self, week: &Week, cx: &mut Context<Self>) -> Div {
        let p = &self.weekly;
        let mut tools = pane::footer()
            .children(self.reopen_rail(cx))
            .flex_wrap()
            .justify_between();
        if p.choices.is_empty() {
            for (id, name, day) in [
                (
                    "prev-week",
                    "上周",
                    week.monday.checked_sub_days(Days::new(7)),
                ),
                (
                    "next-week",
                    "下周",
                    week.monday.checked_add_days(Days::new(7)),
                ),
            ] {
                if let Some(day) = day {
                    tools = tools.child(
                        control(id)
                            .child(name)
                            .on_click(cx.listener(move |app, _, w, cx| app.load_week(day, w, cx))),
                    );
                }
            }
        } else {
            tools = tools
                .child(
                    primary_button(
                        "review-week",
                        if p.checking {
                            "返回选择".into()
                        } else {
                            format!("按范围核对 · {} 项", p.choices.len())
                        },
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.weekly.checking = !app.weekly.checking;
                        cx.notify();
                    })),
                )
                .child(
                    control("clear-week")
                        .child("清空选择")
                        .on_click(cx.listener(|app, _, _, cx| {
                            app.weekly.choices.clear();
                            app.weekly.expanded = None;
                            app.weekly.checking = false;
                            cx.notify();
                        })),
                );
        }
        tools
    }

    fn week_content(&self, week: &Week, compact: bool, cx: &mut Context<Self>) -> Div {
        let p = &self.weekly;
        let mut body = column().gap_1().flex_none();
        let location = week
            .scope
            .map_or_else(|| "全部可见范围".to_owned(), |id| label(week, id));
        body = body.child(caption(format!(
            "{} 至 {} · {} · {} · {} 项",
            week.monday,
            week.through,
            week.timezone,
            location,
            week.rows.len()
        )));
        if p.removed > 0 {
            body = body.child(
                caption(format!("{} 项已变化或不再可见，请重新选择。", p.removed))
                    .text_color(rgb(colors().amber)),
            );
        }
        if p.checking {
            body = body.child(caption(
                "每次只保存一个范围的草稿。其他选择保留在本窗口，重新打开时会核对工作和权限。",
            ));
            for (scope, edits) in p.groups() {
                body = body
                    .child(pane::rule())
                    .child(pane::group(label(week, scope)).px_0());
                for (id, due) in &edits {
                    let r = &p.choices[id].work;
                    let old = r.due.map_or_else(|| "无".into(), |d| d.to_string());
                    body = body.child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(colors().muted))
                            .child(crate::reading::decorated(
                                "",
                                &r.title,
                                &format!(
                                    " · 归属 {} · 截止 {old} → {due} · {}",
                                    label(week, r.home),
                                    agenda::short_code(*id)
                                ),
                            ))
                            .id(format!("weekly-review-{id}"))
                            .line_height(px(20.))
                            .tooltip({
                                let full = id.to_string();
                                move |w, cx| calendar::hover_note(&full).build(w, cx)
                            }),
                    );
                }
                if edits.len() > 24 {
                    body = body.child(caption("每份草稿最多 24 项，请减少选择。"));
                    continue;
                }
                body = body.child(
                    control(format!("save-{scope}"))
                        .child("进入此范围并保存草稿")
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !app.current_week()
                                || !app.can_write()
                                || !app.weekly.checking
                                || app.weekly.groups().get(&scope) != Some(&edits)
                            {
                                return;
                            }
                            app.close_week(w, cx);
                            app.submit(
                                Source::Weekly(
                                    Observation::capture(&app.shown),
                                    scope,
                                    edits.clone(),
                                ),
                                w,
                                cx,
                            );
                        })),
                );
            }
        } else {
            body = body.child(caption(
                "按首次排期或截止日归组。拟定截止后，按范围核对并保存草稿。",
            ));
            if week.rows.is_empty() {
                body = body.child(caption("本周没有可见工作。").py_4());
            }
            let mut last = None;
            for r in &week.rows {
                if last != Some(r.first_day) {
                    last = Some(r.first_day);
                    body = body.child(
                        pane::group(
                            r.first_day
                                .map_or_else(|| "待安排".into(), |d| d.to_string()),
                        )
                        .px_0()
                        .text_color(rgb(colors().accent)),
                    );
                }
                body = body
                    .child(self.week_row(week, r, compact, cx))
                    .child(pane::rule().my_1());
            }
        }
        body
    }

    pub(super) fn week_paper(&self, width: f32, _height: f32, cx: &mut Context<Self>) -> Div {
        let mut box_ = column().gap_2().flex_none();
        let mut footer = None;
        let heading = if matches!(self.weekly.display, Some(Display::Finish(..))) {
            "完成前核对"
        } else {
            "我的一周"
        };
        if !self.current_week() {
            box_ = box_.child(caption("工作区、身份或连接已变化。请关闭后重新打开。"));
        } else {
            match &self.weekly.display {
                Some(Display::List(week)) => {
                    box_ = self.week_content(week, width < 600., cx);
                    footer = Some(self.week_footer(week, cx));
                }
                Some(Display::Finish(id, message)) => {
                    let id = *id;
                    box_ = box_.child(caption(message).line_height(px(21.)));
                    footer = Some(
                        pane::footer().justify_end().child(
                            control("finish-after-check")
                                .child("已核对，仍然完成")
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    if app.current_week()
                                        && app.shown.focus == Some(id)
                                        && app.can_write()
                                        && let Some(c) = Completion::capture(&app.shown)
                                    {
                                        app.close_week(w, cx);
                                        app.submit(Source::Complete(c), w, cx);
                                    }
                                })),
                        ),
                    );
                }
                Some(Display::Error(e)) => box_ = box_.child(caption(e)),
                _ => box_ = box_.child(caption("正在读取授权范围…")),
            }
        }
        column()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(
                pane::header(heading).child(
                    control("close-week")
                        .child(icon(Icon::Left, colors().muted))
                        .child("返回  Esc")
                        .on_click(cx.listener(|app, _, w, cx| app.close_week(w, cx))),
                ),
            )
            .child(
                column()
                    .id(("week-content", self.weekly.checking as usize))
                    .flex_1()
                    .overflow_y_scroll()
                    .p_4()
                    .child(box_),
            )
            .children(footer.or_else(|| pane::restore(self.reopen_rail(cx), None, None)))
    }

    pub(super) fn week_layer(&self, body: Div, width: f32, cx: &mut Context<Self>) -> Div {
        window_content()
            .relative()
            .key_context("DailyPalette")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                cx.stop_propagation();
                app.close_week(w, cx)
            }))
            .child(self.header(width, cx))
            .child(body)
    }
}
