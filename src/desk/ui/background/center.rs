//! One entry per work, latest Agent attempt first. The SDK supplies only rows
//! visible to this identity. Actions always target the work's home scope.
use super::*;
use chrono::Utc;
use mcbtodo_client::desk::{Performer, Run};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Segment {
    #[default]
    All,
    Live,
    Review,
    Attention,
    Done,
}
impl Segment {
    fn accepts(self, status: RunStatus) -> bool {
        match self {
            Self::All => true,
            Self::Live => status == RunStatus::Running,
            Self::Review => status == RunStatus::PendingReview,
            Self::Attention => matches!(
                status,
                RunStatus::Failed | RunStatus::Stopped | RunStatus::Returned
            ),
            Self::Done => status == RunStatus::Approved,
        }
    }
}
pub(super) struct Center {
    key: Id,
    query: Entity<InputState>,
    segment: Segment,
    rows: Vec<Row>,
    expanded: Option<Id>,
    loading: bool,
    failed: bool,
    refreshed: Option<Observation>,
}
fn latest(row: &Row) -> Option<&Run> {
    row.item
        .execution
        .runs
        .iter()
        .rev()
        .find(|r| matches!(r.executor, Performer::Agent(_)))
}
fn tone(state: RunStatus) -> u32 {
    match state {
        RunStatus::Running => colors().blue,
        RunStatus::Approved => colors().mint,
        RunStatus::PendingReview => colors().amber,
        RunStatus::Failed | RunStatus::Returned => colors().red,
        RunStatus::Stopped => colors().muted,
    }
}
fn duration(seconds: i64) -> String {
    let s = seconds.max(0);
    if s < 60 {
        format!("{s} 秒")
    } else if s < 3600 {
        format!("{} 分 {} 秒", s / 60, s % 60)
    } else {
        format!("{} 小时 {} 分", s / 3600, s % 3600 / 60)
    }
}
fn elapsed(run: &Run) -> String {
    duration((run.ended.unwrap_or_else(Utc::now) - run.started).num_seconds())
}
fn actual_span(
    start: chrono::DateTime<Utc>,
    end: Option<chrono::DateTime<Utc>>,
    zone: chrono_tz::Tz,
) -> String {
    let local = start.with_timezone(&zone);
    let until = end
        .map(|date| {
            let finish = date.with_timezone(&zone);
            let format = if local.date_naive() == finish.date_naive() {
                "%H:%M:%S"
            } else {
                "%m/%d %H:%M:%S"
            };
            finish.format(format).to_string()
        })
        .unwrap_or_else(|| "现在".into());
    format!("{} – {until}", local.format("%m/%d %H:%M:%S"))
}
fn status(run: &Run, local: Option<&BackgroundState>) -> &'static str {
    match (run.status, local) {
        (RunStatus::Running, Some(BackgroundState::Stopping)) => "停止中",
        (RunStatus::Running, Some(BackgroundState::Finishing)) => "保存中",
        (RunStatus::Running, Some(BackgroundState::Interrupted)) => "已中断",
        (RunStatus::Running, Some(BackgroundState::ResultSaved)) => "待补记",
        _ => team::status(run.status),
    }
}
impl Workbench {
    pub(in crate::desk::ui) fn center_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let n = self
            .shown
            .view
            .rows
            .iter()
            .filter(|r| latest(r).is_some_and(|s| s.status == RunStatus::Running))
            .count();
        let mut btn = control("task-center")
            .px_1()
            .gap_1()
            .child(icon(
                Icon::Clock,
                if n == 0 {
                    colors().subtle
                } else {
                    colors().blue
                },
            ))
            .tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new("Agent 任务中心").build(w, cx)
            });
        if n > 0 {
            btn = btn.child(caption(n.to_string()).text_color(rgb(colors().blue)));
        }
        btn.on_click(cx.listener(|app, _, w, cx| app.open_center(w, cx)))
    }
    pub(in crate::desk::ui) fn open_center(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.offline.is_some() || self.read_denied {
            return;
        }
        self.close_chat_popovers(w);
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("搜索任务、Agent 或项目"));
        cx.observe(&query, |_, _, cx| cx.notify()).detach();
        self.background.center = Some(Center {
            key: Id::new_v4(),
            query,
            segment: Segment::All,
            rows: vec![],
            expanded: None,
            loading: false,
            failed: false,
            refreshed: None,
        });
        w.focus(&self.focus, cx);
        self.sync_center(cx);
    }
    pub(super) fn sync_center(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.background.center.as_mut() else {
            return;
        };
        let seen = Observation::capture(&self.shown);
        if self.read_denied || self.offline.is_some() {
            panel.failed = true;
            panel.rows.clear();
            panel.refreshed = None;
            cx.notify();
            return;
        }
        if panel.loading {
            return;
        }
        if panel.refreshed.as_ref() == Some(&seen) && !panel.failed {
            if panel
                .rows
                .iter()
                .any(|r| latest(r).is_some_and(|q| q.status == RunStatus::Running))
            {
                cx.notify()
            }
            return;
        }
        panel.loading = true;
        let key = panel.key;
        let desk = self.shown.clone();
        cx.notify();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut rows = desk.background_rows()?;
                    rows.sort_by_key(|r| {
                        std::cmp::Reverse(
                            latest(r).map(|run| (run.status == RunStatus::Running, run.started)),
                        )
                    });
                    anyhow::Ok(rows)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(panel) = app.background.center.as_mut().filter(|p| p.key == key) else {
                    return;
                };
                panel.loading = false;
                if app.read_denied
                    || app.offline.is_some()
                    || seen != Observation::capture(&app.shown)
                {
                    panel.rows.clear();
                    panel.refreshed = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(rows) => {
                        panel.rows = rows;
                        panel.refreshed = Some(seen);
                        panel.failed = false;
                    }
                    Err(_) => {
                        panel.failed = true;
                        panel.rows.clear();
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn open_job(&mut self, scope: Id, item: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending
            || self.form.is_some()
            || self.room.editing()
            || self.shown.confirm
            || self.offline.is_some()
        {
            self.background.center = None;
            self.error = Some("请先结束当前编辑或确认操作。".into());
            cx.notify();
            return;
        }
        self.background.center = None;
        w.focus(&self.focus, cx);
        if scope == self.shown.scope {
            self.inspect_visible_work(item, w, cx);
        } else {
            self.background.locate = Some((scope, item));
            self.choose_scope(scope, Page::Board, w, cx);
        }
    }
    pub(in crate::desk) fn finish_job_jump(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.queued.is_some() {
            return;
        }
        if let Some((scope, id)) = self.background.locate.take()
            && self.shown.scope == scope
            && !self.read_denied
            && self.offline.is_none()
        {
            self.inspect_visible_work(id, w, cx);
        }
    }
    pub(in crate::desk::ui) fn center_view(
        &self,
        body: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let panel = self.background.center.as_ref().expect("task center");
        let needle = panel.query.read(cx).value().trim().to_lowercase();
        let rows: Vec<_> = panel
            .rows
            .iter()
            .filter_map(|r| {
                let run = latest(r)?;
                let Performer::Agent(name) = &run.executor else {
                    return None;
                };
                let scope = agenda::scope_name(&self.shown, r.item.home);
                (needle.is_empty()
                    || [&r.item.title, name, &scope]
                        .iter()
                        .any(|v| v.to_lowercase().contains(&needle)))
                .then_some((r, run, name, scope))
            })
            .collect();
        let mut tabs = row().gap_0p5().p_0p5().rounded_lg().bg(rgb(colors().hover));
        for (idx, (filter, text)) in [
            (Segment::All, "全部"),
            (Segment::Live, "运行中"),
            (Segment::Review, "待复核"),
            (Segment::Attention, "需处理"),
            (Segment::Done, "已通过"),
        ]
        .into_iter()
        .enumerate()
        {
            let count = rows
                .iter()
                .filter(|(_, run, _, _)| filter.accepts(run.status))
                .count();
            let mut tab = control(ElementId::named_usize("center-filter", idx))
                .flex_1()
                .px_1()
                .h(px(30.))
                .child(format!("{text} {count}"));
            if filter == panel.segment {
                tab = tab
                    .bg(rgb(colors().bg))
                    .text_color(rgb(colors().blue))
                    .shadow_sm();
            }
            tabs = tabs.child(tab.on_click(cx.listener(move |app, _, _, cx| {
                if let Some(center) = app.background.center.as_mut() {
                    center.segment = filter;
                    center.expanded = None;
                }
                cx.notify();
            })));
        }
        let mut list = column().id("job-list").overflow_y_scroll().flex_1().gap_2();
        let mut count = 0;
        for (index, (r, run, name, scope)) in rows.into_iter().enumerate() {
            if !panel.segment.accepts(run.status) {
                continue;
            }
            count += 1;
            let item = r.item.id;
            let home = r.item.home;
            let run_id = run.id;
            let open = panel.expanded == Some(item);
            let started = run
                .started
                .with_timezone(&self.shown.zone)
                .format("%m/%d %H:%M:%S")
                .to_string();
            let color = tone(run.status);
            let local = self.background.states.get(&run_id);
            let mut card = column()
                .flex_none()
                .rounded_xl()
                .bg(rgb(colors().bg))
                .p_3()
                .gap_2();
            let mut work_title = title(r.item.title.clone()).flex_1().min_w_0();
            if !open {
                work_title = work_title.truncate();
            }
            let mut heading = row()
                .gap_2()
                .child(div().size(px(8.)).rounded_full().bg(rgb(color)))
                .child(work_title)
                .child(caption(status(run, local)).text_color(rgb(color)));
            if width > 635. {
                heading = heading.child(caption(elapsed(run)))
            }
            card = card.child(
                column()
                    .id(ElementId::named_usize("center-row", index))
                    .cursor_pointer()
                    .gap_1()
                    .child(heading.child(icon(
                        if open { Icon::Down } else { Icon::Right },
                        colors().muted,
                    )))
                    .child(
                        caption(format!(
                            "{}   ·   {scope}   ·   {started}",
                            super::super::chat::agent_label(name)
                        ))
                        .truncate(),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(p) = app.background.center.as_mut() {
                            p.expanded = (!open).then_some(item);
                        }
                        cx.notify();
                    })),
            );
            if open {
                let planned = run
                    .planned
                    .map(|b| {
                        format!(
                            "{} {}",
                            b.start.with_timezone(&self.shown.zone).format("%m/%d"),
                            agenda::time_label(&self.shown, b)
                        )
                    })
                    .unwrap_or_else(|| "未排期".into());
                let by = if run.started_by == self.shown.user_id() {
                    "我".into()
                } else {
                    self.members
                        .label(&self.shown, &Performer::Member(run.started_by))
                };
                card = card.child(div().h(px(1.)).bg(rgb(colors().rule))).child(
                    column()
                        .gap_1()
                        .child(caption(format!("计划　{planned}　　 发起人　{by}")))
                        .child(
                            caption(format!(
                                "实际　{}　 · 　{}",
                                actual_span(run.started, run.ended, self.shown.zone),
                                elapsed(run)
                            ))
                            .text_color(rgb(colors().text)),
                        ),
                );
                if !run.result.is_empty() {
                    card = card.child(
                        div()
                            .text_size(px(15.))
                            .line_height(px(24.))
                            .child(run.result.clone()),
                    )
                }
                if !run.feedback.is_empty() {
                    card = card.child(caption(format!("复核意见　{}", run.feedback)))
                }
                let mut controls = row().gap_2().flex_wrap();
                if local.is_some()
                    && home == self.shown.scope
                    && run.status == RunStatus::Running
                    && !self.sending
                {
                    controls = controls.child(self.background_controls(item, run_id, cx));
                }
                if team::can_background(r, self)
                    && r.item.execution.assignment.executor.as_ref() == Some(&run.executor)
                {
                    let revision = r.item.rev;
                    let executor = run.executor.clone();
                    controls = controls.child(button("center-retry", "再次运行…").on_click(
                        cx.listener(move |app, _, w, cx| {
                            app.background.center = None;
                            // The center is refreshed independently of this board.
                            if !app.shown.view.rows.iter().any(|row| {
                                row.item.id == item
                                    && row.item.rev == revision
                                    && row.item.execution.assignment.executor.as_ref()
                                        == Some(&executor)
                                    && latest(row).is_some_and(|last| last.id == run_id)
                            }) {
                                app.error = Some("工作或分工已变化，请核对后重试。".into());
                                cx.notify();
                                return;
                            }
                            app.inspect_visible_work(item, w, cx);
                            app.request_background(vec![item], w, cx);
                        }),
                    ));
                }
                controls = controls.child(div().flex_1()).child(
                    primary(button(
                        "center-work",
                        if home == self.shown.scope {
                            "查看工作"
                        } else {
                            "前往所属项目"
                        },
                    ))
                    .on_click(cx.listener(move |app, _, w, cx| app.open_job(home, item, w, cx))),
                );
                card = card.child(controls);
            }
            list = list.child(card);
        }
        if count == 0 {
            let msg = if panel.failed {
                "未能读取任务，请检查连接或刷新。"
            } else if panel.loading {
                "正在读取执行记录…"
            } else if !needle.is_empty() {
                "没有匹配的工作，请换个关键词。"
            } else {
                "这里还没有符合条件的 Agent 执行。"
            };
            list = list.child(caption(msg).p_5());
        }
        let subtitle = if self.shown.is_owner() {
            "所有可见项目 · 每项显示最近一次 Agent 执行"
        } else {
            "当前授权项目 · 每项显示最近一次 Agent 执行"
        };
        let head = row()
            .gap_2()
            .child(
                column()
                    .flex_1()
                    .min_w_0()
                    .child(title("Agent 任务中心").text_size(px(22.)))
                    .child(caption(subtitle).truncate()),
            )
            .child(
                button("center-refresh", "刷新").on_click(cx.listener(|app, _, _, cx| {
                    if let Some(p) = app.background.center.as_mut() {
                        p.refreshed = None;
                    }
                    app.sync_center(cx);
                })),
            )
            .child(
                control("center-close")
                    .child(icon(Icon::Close, colors().subtle))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.background.center = None;
                        cx.notify();
                    })),
            );
        let sheet = dialog(width)
            .w(px((width - 26.).min(730.)))
            .h(px((height - 32.).min(760.)))
            .p_4()
            .gap_3()
            .child(head)
            .child(
                Input::new(&panel.query)
                    .aria_label("任务搜索")
                    .h(px(35.))
                    .w_full(),
            )
            .child(tabs)
            .child(list);
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|app, e: &gpui_kit::KeyDownEvent, _, cx| {
                if e.keystroke.key == "escape" {
                    app.background.center = None;
                    cx.notify();
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui_kit::rgba(colors().scrim))
                    .justify_center()
                    .child(sheet),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn elapsed_times_show_local_date_across_midnight() {
        let at = "2026-12-21T15:59:50Z".parse().unwrap();
        let zone = chrono_tz::Asia::Shanghai;
        assert_eq!(actual_span(at, None, zone), "12/21 23:59:50 – 现在");
        assert_eq!(
            actual_span(at, Some(at + chrono::Duration::seconds(7)), zone),
            "12/21 23:59:50 – 23:59:57"
        );
        assert_eq!(
            actual_span(at, Some(at + chrono::Duration::seconds(25)), zone),
            "12/21 23:59:50 – 12/22 00:00:15"
        );
    }
    #[test]
    fn stop_and_failure_are_recoverable_but_distinct_from_pending_review() {
        for state in [RunStatus::Failed, RunStatus::Stopped, RunStatus::Returned] {
            assert!(Segment::Attention.accepts(state));
            assert!(!Segment::Review.accepts(state));
        }
        assert!(!Segment::Attention.accepts(RunStatus::Approved));
        assert_eq!(duration(3605), "1 小时 0 分");
    }
}
