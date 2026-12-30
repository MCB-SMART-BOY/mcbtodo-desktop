//! One immutable weekly read. A queue contains intent only. Re-expand each
//! target against a fresh cursor before creating its own reviewable draft.
use super::*;
use chrono::{Days, NaiveDate};
use gpui_kit::prelude::FluentBuilder as _;
use mcbtodo_client::model::workspace::{Week, WeekRow};
use std::collections::BTreeMap;

mod days;
mod impact;
mod overlap;
mod rows;
#[cfg(test)]
mod tests;
mod toolbar;
use days::{Show, weekday};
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
    Due(Id, Option<NaiveDate>),
    Targets(Id, Option<NaiveDate>),
}

#[derive(Default)]
pub(in crate::desk) struct Planner {
    seen: Option<Observation>,
    display: Option<Display>,
    choices: BTreeMap<Id, Choice>,
    checking: bool,
    removed: usize,
    expanded: Option<Expand>,
    show: Show,
    overlaps: overlap::Hits,
    hidden: std::collections::HashSet<Option<NaiveDate>>,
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
    fn filter(&mut self, show: Show) {
        self.show = show;
        self.hidden.clear();
        self.expanded = None;
    }

    fn can_visit(&self, date: NaiveDate) -> bool {
        self.choices
            .values()
            .all(|c| calendar::monday(c.due) == calendar::monday(date))
    }

    fn can_open_scope(&self, current: Id, target: Id) -> bool {
        current == target || self.choices.is_empty()
    }

    fn can_open_day(&self, date: NaiveDate) -> bool {
        matches!(&self.display, Some(Display::List(week))
            if (week.monday..=week.through).contains(&date) && self.can_visit(date))
    }

    fn pick(&mut self, id: Id, day: NaiveDate) {
        let Some(Display::List(week)) = &self.display else {
            return;
        };
        let Some(item) = week.rows.iter().find(|r| r.id == id) else {
            return;
        };
        if !editable(item) || !(week.monday..=week.through).contains(&day) || item.due == Some(day)
        {
            return;
        }
        let Some(scope) = destination(item) else {
            return;
        };
        match self.choices.get_mut(&id) {
            Some(choice) if choice.due == day => {
                self.choices.remove(&id);
            }
            Some(choice) => choice.due = day,
            None => {
                self.choices.insert(
                    id,
                    Choice {
                        work: item.clone(),
                        scope,
                        due: day,
                    },
                );
            }
        }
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
        self.overlaps.clear();
        self.filter(Show::All);
        self.display = Some(Display::List(week));
    }
}
fn destination(item: &WeekRow) -> Option<Id> {
    if item.targets.contains(&item.home) {
        Some(item.home)
    } else {
        item.targets.first().copied()
    }
}

fn editable(item: &WeekRow) -> bool {
    item.can_draft && item.status.is_active() && !item.inbox && !item.targets.is_empty()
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
        if !self.weekly.can_visit(day) {
            return;
        }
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
                        Ok(week) => {
                            let overlaps = overlap::visible(app, &week);
                            app.weekly.accept(week);
                            app.weekly.overlaps = overlaps;
                        }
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
    fn week_navigation_ready(&self, cx: &App) -> bool {
        self.current_week()
            && self.shell_ready(cx)
            && !self.sending
            && !self.room.editing()
            && self.nav.shift.is_none()
            && !self.nav.multi
            && !self.nav.finding
            && !self.weekly.checking
            && matches!(&self.weekly.display, Some(Display::List(week)) if week.cursor == self.shown.view.cursor)
    }

    fn week_footer(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.weekly;
        pane::footer()
            .children(self.reopen_rail(cx))
            .flex_wrap()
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
            )
    }

    fn week_review(&self, week: &Week, cx: &mut Context<Self>) -> Div {
        let p = &self.weekly;
        let mut body = column().gap_1().flex_none();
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
                            Source::Weekly(Observation::capture(&app.shown), scope, edits.clone()),
                            w,
                            cx,
                        );
                    })),
            );
        }
        body
    }

    pub(super) fn week_paper(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let mut box_ = column().gap_2().flex_none();
        let mut footer = None;
        let mut toolbar = None;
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
                    let today = chrono::Utc::now()
                        .with_timezone(&self.shown.zone)
                        .date_naive();
                    let groups = days::groups(
                        week,
                        self.weekly.show,
                        today,
                        self.shown.zone,
                        &self.weekly.overlaps,
                    );
                    toolbar = Some(self.week_toolbar(week, &groups, today, width, cx));
                    box_ = if self.weekly.checking {
                        self.week_review(week, cx).pt_2()
                    } else {
                        self.week_list(week, &groups, today, width < 790., cx)
                    };
                    if !self.weekly.choices.is_empty() {
                        footer = Some(self.week_footer(cx));
                    }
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
        let mut scroll = column()
            .id((
                "week-content",
                self.weekly.show as usize * 2 + self.weekly.checking as usize,
            ))
            .min_h_0()
            .flex_1()
            .overflow_y_scroll()
            .pb_4();
        // On short windows the toolbar must not consume the list's viewport.
        if height < 390. || width < 480. && height < 520. {
            scroll = scroll.children(toolbar.take());
        }
        let content = column()
            .w_full()
            .max_w(px(1040.))
            .flex_1()
            .px(px(if width < 480. { 8. } else { 16. }))
            .children(toolbar)
            .child(scroll.child(box_))
            .children(footer.or_else(|| pane::restore(self.reopen_rail(cx), None, None)));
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
            .child(column().flex_1().items_center().child(content))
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
