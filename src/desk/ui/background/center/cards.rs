use super::*;
use gpui_kit::prelude::FluentBuilder as _;

fn formatted_record(result: &str, feedback: &str, previous: Option<&str>) -> bool {
    crate::reading::has_markup(result)
        || crate::reading::has_markup(feedback)
        || previous.is_some_and(crate::reading::has_markup)
}

fn review_note(id: &'static str, label: &'static str, text: &str, raw: bool) -> Div {
    if raw || !crate::reading::has_markup(text) {
        return pane::fact(label, text);
    }
    column()
        .min_w_0()
        .flex_none()
        .gap_1()
        .py_1()
        .child(caption(label))
        .child(crate::reading::compact(id, text).flex_none())
}

fn run_mark(state: RunStatus) -> Div {
    if state == RunStatus::Running {
        progress_mark(ProgressMark::Started)
    } else {
        icons::icon_at(run_icon(state), run_ink(state), 14.)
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
    let elapsed = run.ended.unwrap_or_else(Utc::now) - run.started;
    if elapsed.num_seconds() == 0 {
        return format!("{} 毫秒", elapsed.num_milliseconds().max(0));
    }
    duration(elapsed.num_seconds())
}
fn actual_span(
    start: chrono::DateTime<Utc>,
    end: Option<chrono::DateTime<Utc>>,
    zone: chrono_tz::Tz,
) -> String {
    let clock = if end.is_some_and(|t| t - start < chrono::TimeDelta::seconds(1)) {
        "%T%.3f"
    } else {
        "%T"
    };
    let (at, until) = team::local_span(start, end, zone, clock);
    format!("{at} – {}", until.as_deref().unwrap_or("现在"))
}

// Single-line fields may strip the newline while pasting the two labels.
fn copied_ids(query: &str, key: RunKey) -> Option<bool> {
    let parse = |s: &str| s.trim().trim_start_matches('#').parse::<Id>().ok();
    if let Some(work) = query.trim().strip_prefix("工作") {
        if let Some((work, run)) = work.split_once("执行") {
            return Some((parse(work)?, parse(run)?) == key);
        }
        return Some(parse(work)? == key.0);
    }
    if let Some(run) = query.trim().strip_prefix("执行") {
        return Some(parse(run)? == key.1);
    }
    None
}
impl Workbench {
    fn entry_actor(&self, entry: Entry<'_>, source: SourceView) -> String {
        let actor = team::actor(
            &entry.run.executor,
            Some(entry.run.assigned_by),
            self.shown.user_id(),
        );
        if source == SourceView::Agents {
            team::label(&actor)
        } else {
            self.members.label(&self.shown, &actor)
        }
    }

    pub(super) fn matches_entry(&self, entry: Entry<'_>, source: SourceView, needle: &str) -> bool {
        let work = &entry.row.item;
        if let Some(matched) = copied_ids(needle, entry.key()) {
            return matched;
        }
        work.title.to_lowercase().contains(needle)
            || work.id.to_string().contains(needle)
            || entry.run.id.to_string().contains(needle)
            || self
                .entry_actor(entry, source)
                .to_lowercase()
                .contains(needle)
            || agenda::scope_name(&self.shown, work.home)
                .to_lowercase()
                .contains(needle)
    }

    pub(super) fn center_card(
        &self,
        entry: Entry<'_>,
        source: SourceView,
        open: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let run = entry.run;
        let item = &entry.row.item;
        let key = entry.key();
        let color = crate::desk::ui::run_ink(run.status);
        let actor = self.entry_actor(entry, source);
        let scope = agenda::scope_name(&self.shown, item.home);
        let work = match item.status {
            mcbtodo_client::model::WorkItemStatus::Completed => "工作已完成",
            mcbtodo_client::model::WorkItemStatus::Archived => "工作已归档",
            mcbtodo_client::model::WorkItemStatus::Cancelled => "工作已取消",
            _ if entry.row.ready => "工作未完成",
            _ => "工作有前置阻塞",
        };

        let attempt = if entry.mine {
            "待我复核"
        } else {
            team::status(run.status)
        };
        let at = run
            .started
            .with_timezone(&self.shown.zone)
            .format("%m/%d %H:%M")
            .to_string();
        let description = format!(
            "{}  ·  #{:.8}\n{scope}  ·  {work}\n第 {} 次执行  ·  {attempt}  ·  {actor}  ·  {at}",
            item.title,
            item.id.to_string(),
            entry.number
        );
        let mut line = work_line(format!("center-row-{}-{}", key.0, key.1), open)
            .aria_label(description.clone())
            .tooltip(move |w, cx| calendar::hover_note(&description).build(w, cx))
            .on_click(cx.listener(move |app, _, w, cx| app.center_choose(Some(key), w, cx)))
            .child(run_mark(run.status))
            .child(
                mono(format!("#{:.8}", item.id.to_string()))
                    .text_size(px(11.))
                    .flex_none()
                    .text_color(rgb(colors().muted)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(crate::reading::inline(&item.title)),
            );
        if width >= 680. || !item.status.is_active() {
            line = line.child(caption(work).flex_none().text_size(px(11.)));
        }
        if width >= 585. {
            line = line.child(caption(scope).max_w(px(94.)).truncate().text_size(px(11.)));
        }
        if width >= 650. {
            line = line.child(caption(at).flex_none().text_size(px(11.)));
        }
        if width >= 465. {
            line = line.child(div().max_w(px(85.)).truncate().child(actor));
        }
        let stack = column().flex_none().child(
            line.child(
                caption(attempt)
                    .flex_none()
                    .text_size(px(12.))
                    .text_color(rgb(color)),
            ),
        );
        #[cfg(target_os = "linux")]
        let stack =
            if source == SourceView::Scope && run.status == RunStatus::Running && external(run) {
                let (label, color) = if item.home != self.shown.scope {
                    ("进入归属后核对本机记录", colors().muted)
                } else if run.started_by != self.shown.user_id() {
                    ("其他账号发起 · 仅共享记录", colors().muted)
                } else if !self.shown.can_write_work() {
                    ("没有当前写权 · 本机未核对", colors().muted)
                } else {
                    match entry.device {
                        Some(Evidence::Known(BackgroundState::Running)) => {
                            ("本机进程运行中", colors().info)
                        }
                        Some(Evidence::Known(BackgroundState::Stopping)) => {
                            ("本机已请求停止", colors().amber)
                        }
                        Some(Evidence::Known(BackgroundState::Finishing)) => {
                            ("本机正在收尾", colors().info)
                        }
                        Some(Evidence::Known(BackgroundState::Interrupted)) => {
                            ("本机无暂存 · 外部结果未知", colors().amber)
                        }
                        Some(Evidence::Known(BackgroundState::ResultSaved)) => {
                            ("本机有暂存 · 待核验", colors().amber)
                        }
                        Some(Evidence::Untracked) => ("本机未跟踪", colors().muted),
                        Some(Evidence::Unavailable) => ("本机状态读取失败", colors().red),
                        None if self.offline.is_some() => ("本机状态未核对", colors().muted),
                        None => ("正在读取本机状态…", colors().muted),
                    }
                };
                stack.child(
                    caption(label)
                        .pl(px(41.))
                        .py_1()
                        .text_size(px(11.))
                        .text_color(rgb(color)),
                )
            } else {
                stack
            };
        stack
    }

    pub(super) fn center_details(
        &self,
        entry: Entry<'_>,
        panel: &Center,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        use gpui_kit::component::input::Textarea;
        let source = panel.source;
        let run = entry.run;
        let key @ (item, run_id) = entry.key();
        let home = entry.row.item.home;
        let work = &entry.row.item;
        let rev = work.rev;
        let actor = self.entry_actor(entry, source);
        let tone = crate::desk::ui::run_ink(run.status);
        let status = match work.status {
            mcbtodo_client::model::WorkItemStatus::Completed => "已完成",
            mcbtodo_client::model::WorkItemStatus::Archived => "已归档",
            mcbtodo_client::model::WorkItemStatus::Cancelled => "已取消",
            _ if entry.row.ready => "未完成",
            _ => "前置阻塞",
        };
        let label = if entry.mine {
            "执行复核"
        } else {
            "执行详情"
        };
        let heading = if compact {
            pane::bar()
                .child(
                    control("back-center-list")
                        .px_1()
                        .child(icon(Icon::Left, colors().subtle))
                        .aria_label("返回执行列表")
                        .on_click(cx.listener(|app, _, w, cx| app.center_choose(None, w, cx))),
                )
                .child(title(label).text_size(px(15.)).min_w_0().flex_1())
                .child(self.center_tools(panel, false, cx))
        } else {
            pane::header(label)
        };
        let mut body = column()
            .flex_1()
            .min_h_0()
            .id(format!("center-detail-{item}-{run_id}"))
            .overflow_y_scroll()
            .p(px(17.))
            .text_size(px(12.))
            .line_height(px(20.))
            .child(
                caption(format!(
                    "#{:.8}  ·  第 {} 次执行  ·  {}",
                    item.to_string(),
                    entry.number,
                    if matches!(run.executor, Performer::Agent(_)) {
                        "Agent"
                    } else {
                        "人工"
                    }
                ))
                .text_size(px(11.))
                .flex_none(),
            )
            .child(
                div()
                    .flex_none()
                    .mt(px(8.))
                    .mb(px(18.))
                    .text_size(px(17.))
                    .line_height(px(25.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_normal()
                    .child(crate::reading::inline(&work.title)),
            )
            .child(
                row()
                    .min_h(px(32.))
                    .flex_none()
                    .justify_between()
                    .child(caption("执行状态").flex_none())
                    .child(
                        row().gap(px(6.)).child(run_mark(run.status)).child(
                            caption(if entry.mine {
                                "待我复核"
                            } else {
                                team::status(run.status)
                            })
                            .text_color(rgb(tone)),
                        ),
                    ),
            )
            .child(pane::fact("工作状态", status))
            .child(pane::fact("归属", agenda::scope_name(&self.shown, home)))
            .child(pane::fact("执行者", actor));
        let latest = entry.number == work.execution.runs.len();
        if !latest {
            body = body
                .child(caption("这是历史记录，后续已有其他执行。").text_color(rgb(colors().amber)));
        }
        // Do not apply a newer assignment or a different scope's member
        // directory to historical evidence. Labels do not grant access.
        let role = |person: &Performer, by| {
            let actor = team::actor(person, by, self.shown.user_id());
            if source == SourceView::Agents {
                team::label(&actor)
            } else if matches!(actor, Performer::Me) {
                format!("我（{}）", self.shown.user_name())
            } else {
                self.members.label(&self.shown, &actor)
            }
        };
        let mut delegated = false;
        if let Some(by) = run.reviewed_by {
            let reviewer = run.reviewed_with.as_ref().and_then(|a| a.reviewer.as_ref());
            let recorder = role(&Performer::Member(by), None);
            if let Some(person) = reviewer {
                body = body.child(pane::fact("复核人", role(person, run.review_assigned_by)));
            } else {
                body = body.child(pane::fact("复核人", recorder.clone()));
            }
            body = body.child(pane::fact("复核记录人", recorder));
        } else if latest
            && run.status == RunStatus::PendingReview
            && let Some(by) = inspect::TeamPanel::reviewer(&work.execution)
        {
            let current = &work.execution;
            let reviewer = current.assignment.reviewer.as_ref();
            let name =
                reviewer.map_or_else(|| "由指派者核对".into(), |p| role(p, current.assigned_by));
            delegated = matches!(reviewer, Some(Performer::Person(_) | Performer::Agent(_)));
            body = body
                .child(pane::fact("复核人", name))
                .child(pane::fact("复核记录人", role(&Performer::Member(by), None)));
        }
        body = body
            .child(pane::fact(
                "执行时间",
                format!(
                    "{}  ·  {}",
                    actual_span(run.started, run.ended, self.shown.zone),
                    elapsed(run)
                ),
            ))
            .child(
                control("center-ids")
                    .px_0()
                    .justify_start()
                    .child(icon(
                        if panel.details {
                            Icon::Down
                        } else {
                            Icon::Right
                        },
                        colors().muted,
                    ))
                    .child("编号与来源")
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(p) = app
                            .background
                            .center
                            .as_mut()
                            .filter(|p| p.expanded == Some(key))
                        {
                            p.details = !p.details;
                            cx.notify();
                        }
                    })),
            );
        if panel.details {
            let by = team::actor(
                &Performer::Member(run.started_by),
                Some(run.assigned_by),
                self.shown.user_id(),
            );
            let who = if source == SourceView::Agents {
                team::label(&by)
            } else {
                self.members.label(&self.shown, &by)
            };
            let planned = run
                .planned
                .map(|b| {
                    let (at, end) = team::local_span(b.start, Some(b.end), self.shown.zone, "%R");
                    format!("{at}–{}", end.unwrap_or_default())
                })
                .unwrap_or_else(|| "未排期".into());
            body = body
                .child(pane::fact("发起人", who))
                .child(pane::fact("原计划", planned))
                .child(pane::fact("工作编号", item.to_string()))
                .child(pane::fact("执行编号", run_id.to_string()))
                .child(
                    row()
                        .flex_wrap()
                        .gap_1()
                        .child(
                            control("copy-execution-ids")
                                .child("复制两个编号")
                                .on_click(cx.listener(move |app, _, _, cx| {
                                    if !app.read_denied
                                        && app
                                            .background
                                            .center
                                            .as_ref()
                                            .is_some_and(|p| p.expanded == Some(key))
                                    {
                                        cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                            format!("工作 {item}\n执行 {run_id}"),
                                        ));
                                    }
                                })),
                        )
                        .children(
                            [
                                ("copy-work-id", "复制工作编号", item),
                                ("copy-run-id", "复制执行编号", run_id),
                            ]
                            .into_iter()
                            .map(|(id, label, value)| {
                                control(id).child(label).on_click(cx.listener(
                                    move |app, _, _, cx| {
                                        if !app.read_denied
                                            && app
                                                .background
                                                .center
                                                .as_ref()
                                                .is_some_and(|p| p.expanded == Some(key))
                                        {
                                            cx.write_to_clipboard(
                                                gpui_kit::ClipboardItem::new_string(
                                                    value.to_string(),
                                                ),
                                            );
                                        }
                                    },
                                ))
                            }),
                        ),
                );
        }
        let previous = work
            .execution
            .runs
            .iter()
            .take(entry.number.saturating_sub(1))
            .enumerate()
            .rev()
            .find(|(_, r)| r.status == RunStatus::Returned);
        let raw = panel.record_source;
        if formatted_record(
            &run.result,
            &run.feedback,
            previous
                .filter(|_| panel.show_previous)
                .map(|(_, r)| r.feedback.as_str()),
        ) {
            body = body.child(
                control("center-read-mode")
                    .flex_none()
                    .px_0()
                    .justify_start()
                    .text_color(rgb(colors().accent))
                    .child(if raw {
                        "阅读排版"
                    } else {
                        "核对记录原文"
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(p) = app.background.center.as_mut()
                            && p.expanded == Some(key)
                        {
                            p.record_source = !raw;
                            cx.notify();
                        }
                    })),
            );
        }
        if !run.result.is_empty() {
            let record = if raw {
                div()
                    .min_w_0()
                    .text_size(px(13.))
                    .whitespace_normal()
                    .child(run.result.clone())
            } else {
                crate::reading::compact("center-record", &run.result)
            };
            body = body
                .child(pane::rule())
                .child(title("共享记录").text_size(px(12.)).mb_2().flex_none())
                .child(record.line_height(px(22.)).flex_none());
            if matches!(run.executor, Performer::Agent(_)) {
                body=body.child(caption("共享内容可能只是收件说明或节选，未关联可核实的原回复。材料不足时可暂缓或退回补充。").flex_none().whitespace_normal().line_height(px(20.)));
            }
        }
        if !run.feedback.is_empty() {
            body = body.child(review_note(
                "center-feedback",
                "复核意见",
                &run.feedback,
                raw,
            ));
        }
        if let Some((idx, earlier)) = previous {
            body = body.child(
                control("previous-return")
                    .px_0()
                    .justify_start()
                    .text_color(rgb(colors().accent))
                    .child(icon(Icon::History, colors().accent))
                    .child(format!(
                        "第 {} 次退回  ·  {}意见",
                        idx + 1,
                        if panel.show_previous {
                            "收起"
                        } else {
                            "查看"
                        }
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if let Some(p) = app
                            .background
                            .center
                            .as_mut()
                            .filter(|p| p.expanded == Some(key))
                        {
                            p.show_previous = !p.show_previous;
                            cx.notify();
                        }
                    })),
            );
            if panel.show_previous {
                body = body.child(review_note(
                    "center-returned",
                    "退回意见",
                    &earlier.feedback,
                    raw,
                ));
            }
        }
        let can_review =
            entry.mine && self.center_blocker().is_none() && panel.review_at == Some((key, rev));
        if can_review {
            body = body
                .child(pane::rule())
                .child(title("复核意见").flex_none().text_size(px(12.)).mb_2())
                .child(
                    Textarea::new(&panel.feedback)
                        .bg(gpui_kit::rgb(colors().field))
                        .disabled(panel.confirming.is_some())
                        .aria_label("复核意见")
                        .w_full()
                        .h(px(64.))
                        .flex_none(),
                );
        } else if entry.mine && panel.review_at != Some((key, rev)) {
            body = body.child(
                caption("此工作已更新，请复制意见并重新选择，核对后再提交。")
                    .text_color(rgb(colors().amber)),
            );
        }
        #[cfg(target_os = "linux")]
        if source == SourceView::Scope
            && home == self.shown.scope
            && run.status == RunStatus::Running
            && run.started_by == self.shown.user_id()
            && external(run)
            && self.shown.can_write_work()
        {
            body = body.child(self.background_controls(item, run_id, cx).flex_none());
        }
        let actions = row()
            .flex_1()
            .min_w_0()
            .text_size(px(12.))
            .flex_wrap()
            .justify_end();
        #[cfg(target_os = "linux")]
        let actions = if team::can_background(entry.row, self)
            && entry.number == entry.row.item.execution.runs.len()
            && entry.row.item.execution.assignment.executor.as_ref() == Some(&run.executor)
            && self.center_blocker().is_none()
        {
            let rev = entry.row.item.rev;
            actions.child(button("center-retry", "再次运行…").on_click(cx.listener(
                move |app, _, w, cx| {
                    if !app.shown.view.rows.iter().any(|r| {
                        r.item.id == item
                            && r.item.home == home
                            && r.item.rev == rev
                            && r.item.execution.runs.last().is_some_and(|r| r.id == run_id)
                            && team::can_background(r, app)
                    }) {
                        app.close_center(w, cx);
                        app.error = Some("工作或分工已变化，请核对后再运行。".into());
                        return;
                    }
                    app.open_run(home, item, run_id, w, cx);
                    if app.background.center.is_none()
                        && app.shown.focus == Some(item)
                        && app.team_panel.selected_run(&app.shown) == Some(run_id)
                    {
                        app.request_background(vec![item], w, cx);
                    }
                },
            )))
        } else {
            actions
        };

        let seen = Observation::capture(&self.shown);
        let mut actions = actions;
        if self.navigation_blocker().is_none() && !panel.editing_review(cx) {
            let label = if home != self.shown.scope
                && !self.shown.view.rows.iter().any(|r| r.item.id == item)
            {
                "前往归属查看"
            } else {
                "定位本次执行"
            };
            actions = actions.child(
                control("center-work")
                    .px_1()
                    .aria_label(label)
                    .tooltip(move |w, cx| calendar::hover_note(label).build(w, cx))
                    .child(icon(Icon::Pin, colors().subtle))
                    .children(compact.then_some(label))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if seen == Observation::capture(&app.shown) {
                            app.open_run(home, item, run_id, w, cx);
                        }
                    })),
            );
        }
        if can_review {
            if let Some((approve, _, _)) = &panel.confirming {
                if !*approve {
                    body = body.child(pane::fact(
                        "退回与后续",
                        crate::desk::ui::weekly::consequences(
                            &self.shown.view.rows,
                            entry.row,
                            true,
                        ),
                    ));
                } else if run.agent_delivery
                    == Some(mcbtodo_client::desk::AgentDelivery::ReceiptOnly)
                {
                    body = body.child(pane::fact(
                        "核对交付",
                        "仅有收件回执，未共享成果。通过后不能补交。".to_string(),
                    ));
                }
                let approve = *approve;
                actions = actions
                    .child(
                        caption(format!(
                            "第 {} 次执行 · {}{}，工作状态不变。",
                            entry.number,
                            if delegated { "登记" } else { "" },
                            if approve { "通过" } else { "退回" }
                        ))
                        .w_full()
                        .whitespace_normal()
                        .line_height(px(18.)),
                    )
                    .child(
                        button("center-cancel-review", "返回编辑").on_click(cx.listener(
                            |app, _, _, cx| {
                                if let Some(p) = app.background.center.as_mut() {
                                    p.confirming = None;
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .child(
                        primary_button(
                            "center-confirm-review",
                            if approve {
                                "确认通过"
                            } else {
                                "确认退回"
                            },
                        )
                        .on_click(cx.listener(
                            move |app, event: &gpui_kit::ClickEvent, w, cx| {
                                if event.click_count() == 1 {
                                    app.review_in_center(key, rev, approve, true, w, cx);
                                }
                            },
                        )),
                    );
            } else {
                actions = actions
                    .child(div().flex_1())
                    .child(
                        button("center-return", if delegated { "登记退回" } else { "退回" })
                            .px_2()
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.review_in_center(key, rev, false, false, w, cx)
                            })),
                    )
                    .child(
                        primary_button(
                            "center-approve",
                            if delegated {
                                "登记通过"
                            } else {
                                "通过复核"
                            },
                        )
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.review_in_center(key, rev, true, false, w, cx)
                        })),
                    );
            }
        }
        let mut pane = column().child(heading);
        if compact {
            pane = pane.children(self.center_signals(panel, cx));
        }
        let mut footer = pane::footer()
            .when(compact, |s| s.children(self.reopen_rail(cx)))
            .child(actions);
        if !compact {
            footer = footer.child(self.center_toggle(true, cx));
        }
        pane.child(body).child(footer)
    }

    fn review_in_center(
        &mut self,
        key: RunKey,
        rev: u64,
        approve: bool,
        commit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.center_blocker().is_some() || !self.can_write() {
            return;
        }
        let seen = Observation::capture(&self.shown);
        let current = self.shown.view.rows.iter().any(|r| {
            r.item.id == key.0
                && r.item.rev == rev
                && r.item.execution.runs.last().is_some_and(|r| r.id == key.1)
                && inspect::TeamPanel::my_review(
                    r,
                    self.shown.user_id(),
                    self.shown.scope,
                    self.shown.can_write_work(),
                )
        });
        let Some(p) = self.background.center.as_mut() else {
            return;
        };
        if p.feedback.read(cx).is_composing() {
            return;
        }
        let input = p.feedback.read(cx).value().to_string();
        cx.notify();
        if !current
            || p.review_at != Some((key, rev))
            || p.expanded != Some(key)
            || p.source != SourceView::Scope
        {
            p.confirming = None;
            p.message = Some("执行或责任已变化，请重新选择并核对。".into());
            return;
        }
        let update = match inspect::TeamPanel::review_update(key.0, key.1, approve, &input) {
            Err(reason) => {
                p.message = Some(reason.into());
                return;
            }
            Ok(update) => update,
        };
        let choice = (approve, seen, input);
        p.message = None;
        if !commit {
            p.confirming = Some(choice);
            w.focus(&self.focus, cx);
            return;
        }
        if p.confirming.take() != Some(choice) {
            p.message = Some("工作台或复核意见已变化，请重新核对。".into());
            return;
        }
        p.submitting = true;
        w.focus(&self.focus, cx);
        self.submit(Source::Runs(vec![update]), w, cx);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn record_read_mode_is_available_for_a_visible_formatted_field() {
        assert!(!formatted_record("已核对", "同意", None));
        assert!(formatted_record("[结果](file:///missing)", "", None));
        assert!(formatted_record("已核对", "**重试**", None));
        assert!(formatted_record("", "", Some("`/retry`")));
    }

    #[test]
    fn copied_ids_target_the_exact_pair_even_when_newlines_are_stripped() {
        let (work, run) = (Id::new_v4(), Id::new_v4());
        for separator in [" ", "\n", "\r\n", ""] {
            let text = format!("工作 {work}{separator}执行 {run}");
            assert_eq!(copied_ids(&text, (work, run)), Some(true));
            assert_eq!(copied_ids(&text, (work, work)), Some(false));
            assert_eq!(copied_ids(&text, (run, run)), Some(false));
        }
        assert_eq!(copied_ids(&format!("工作 {work}"), (work, run)), Some(true));
        assert_eq!(copied_ids(&format!("执行 {run}"), (work, run)), Some(true));
        assert_eq!(copied_ids("工作交接", (work, run)), None);
    }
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
    fn elapsed_time_does_not_wrap_at_one_hour() {
        assert_eq!(duration(3605), "1 小时 0 分");
    }
}
