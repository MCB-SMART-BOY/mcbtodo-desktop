use super::*;

// The row background tracks selection. The circle only tracks progress.
pub(super) fn progress_mark(status: Option<WorkUnitStatus>, blocked: bool) -> Div {
    crate::components::progress_mark(match status {
        Some(WorkUnitStatus::Completed) => ProgressMark::Completed,
        Some(WorkUnitStatus::Cancelled) => ProgressMark::Cancelled,
        Some(WorkUnitStatus::WaitingReview) => ProgressMark::Review,
        Some(WorkUnitStatus::InProgress) => ProgressMark::Started,
        Some(WorkUnitStatus::Todo) if blocked => ProgressMark::Blocked,
        _ => ProgressMark::Open,
    })
}

impl WorkspaceApp {
    fn list_row(&self, i: usize, room: gpui_kit::Pixels, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let day = matches!(self.location, Location::Day(_));
        let compact = room < px(440.);
        let (id, label, detail, tag, status, blocked, selected) = match self.location {
            Location::Work(current) => {
                let node = &self.cache.graph()[i];
                let tag = if node.blocked {
                    ("受阻", p.warning.gpui())
                } else {
                    (self.state_label(node.status, false).0, p.muted.gpui())
                };
                (
                    node.id,
                    &node.title,
                    self.scheduled_slot(node.id).map_or_else(
                        || "本期未排期".to_owned(),
                        |(day, slot)| {
                            format!(
                                "{}  {}",
                                day.format("%m-%d"),
                                slot.when()
                                    .unwrap()
                                    .start()
                                    .with_timezone(&self.timezone)
                                    .format("%H:%M")
                            )
                        },
                    ),
                    tag,
                    Some(node.status),
                    node.blocked,
                    current == Some(node.id),
                )
            }
            Location::Review(current) => {
                let entry = &self.review[i];
                let reason = if entry.overdue {
                    ("已过期", p.error.gpui())
                } else if entry.yesterday {
                    ("昨日未完成", p.warning.gpui())
                } else {
                    ("未排期", p.muted.gpui())
                };
                let mut info = vec![];
                if let Some(due) = entry
                    .item
                    .deadline
                    .and_then(|d| d.local_date(self.workspace_zone))
                {
                    info.push(format!("截止 {}", due.format("%m-%d")));
                }
                if entry.yesterday {
                    if let Some(span) = entry.previous {
                        info.push(format!(
                            "昨日 {}",
                            span.start()
                                .with_timezone(&self.workspace_zone)
                                .format("%H:%M")
                        ));
                    } else if entry.overdue {
                        info.push("昨日未完成".into());
                    }
                }
                if entry.unscheduled && (entry.overdue || entry.yesterday) {
                    info.push("未排期".into());
                }
                if !compact || info.is_empty() {
                    info.push(entry.item.task.clone());
                }
                (
                    entry.item.id,
                    &entry.item.title,
                    info.join(" · "),
                    reason,
                    Some(entry.item.status),
                    entry.item.blocked,
                    current == Some(entry.item.id),
                )
            }
            Location::Inbox(current) => {
                let entry = &self.inbox[i];
                (
                    entry.id,
                    &entry.title,
                    entry
                        .captured_at
                        .with_timezone(&self.timezone)
                        .format("%Y-%m-%d %H:%M")
                        .to_string(),
                    ("待整理", p.muted.gpui()),
                    None,
                    false,
                    current == Some(entry.id),
                )
            }
            Location::Day(current) => {
                let item = self.agenda_row(i);
                let node = self
                    .schedule
                    .work
                    .get(&item.id)
                    .map(|&idx| &self.cache.graph()[idx]);
                (
                    item.id,
                    &item.title,
                    time_text(item, self.timezone),
                    self.kind(item.kind),
                    node.map(|n| n.status),
                    node.is_some_and(|n| n.blocked),
                    current == Some(Slot::from(item)),
                )
            }
            Location::Board(..) | Location::Graph { .. } => return div().into_any_element(),
        };
        let meta = |s| self.muted(s).text_size(px(11.)).line_height(px(17.));
        let mut body = work_line(ElementId::named_usize("list-row", i), selected)
            .when(compact, |line| line.gap(px(7.)).px(px(10.)))
            .child(progress_mark(status, blocked));
        if day {
            body = body.child(
                mono(detail.clone())
                    .w(px(if compact { 90. } else { 165. }))
                    .truncate()
                    .text_size(px(11.))
                    .text_color(p.muted.gpui())
                    .flex_none(),
            );
        }
        if (!day && room >= px(520.))
            || matches!(self.location, Location::Work(_) | Location::Inbox(_))
        {
            body = body.child(
                mono(abbreviated(id))
                    .text_size(px(11.))
                    .text_color(p.muted.gpui())
                    .flex_none(),
            );
        }
        body = body
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(12.))
                    .line_height(px(18.6))
                    .truncate()
                    .child(label.clone()),
            )
            .when(!day, |line| {
                line.child(meta(detail).flex_none().max_w(gpui_kit::relative(0.36)))
            });
        let extra = match status {
            Some(s @ (WorkUnitStatus::Completed | WorkUnitStatus::Cancelled)) if day => {
                Some(self.state_label(s, blocked))
            }
            _ if blocked && !matches!(self.location, Location::Work(_)) => {
                Some(("受阻", p.warning.gpui()))
            }
            _ => None,
        };
        if let Some((label, tint)) = extra {
            body = body.child(meta(label.into()).flex_none().text_color(tint));
        }
        body.child(meta(tag.0.into()).flex_none().text_color(tag.1))
            .on_click(
                cx.listener(move |app, event: &gpui_kit::ClickEvent, window, cx| {
                    if app.index() != Some(i) {
                        app.select_index(i, cx);
                    }
                    app.set_inspector(true);
                    cx.notify();
                    if event.click_count() == 2 && app.selected_work() == Some(id) {
                        app.show_graph(id, cx);
                    } else if event.click_count() == 2 && matches!(app.location, Location::Inbox(_))
                    {
                        app.file_item(window, cx);
                    }
                }),
            )
            .into_any_element()
    }

    pub(super) fn agenda(&self, cx: &mut Context<Self>) -> AnyElement {
        let work = matches!(self.location, Location::Work(_));
        let inbox = matches!(self.location, Location::Inbox(_));
        let review = matches!(self.location, Location::Review(_));
        let n = self.len();
        let mut list = column().flex_1().h_full().overflow_hidden();
        let error = if review {
            self.review_error.as_ref()
        } else if inbox {
            self.inbox_error.as_ref()
        } else {
            None
        };
        if let Some(error) = error {
            let label = if inbox {
                "收件箱读取失败"
            } else {
                "读取失败"
            };
            list = list.child(
                div()
                    .flex_none()
                    .px(px(17.))
                    .py_1()
                    .text_size(px(12.))
                    .text_color(self.palette.error.gpui())
                    .child(format!("{label} · {error}")),
            );
        }
        if n > 0 {
            // The list can have less space after a wider window adds a pane.
            let width = self.content_width();
            let mut room = width;
            if self.inspector_visible() && self.can_dock() {
                room -= px(self.inspector_width());
            }
            list = list.child(
                uniform_list(
                    "entries",
                    n,
                    cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                        range.map(|i| app.list_row(i, room, cx)).collect()
                    }),
                )
                .flex_1()
                .min_h_0()
                .track_scroll(&self.list_scroll),
            );
        } else {
            let prompt = if self.pending
                || (inbox && self.inbox_task.is_some())
                || (review && self.review_task.is_some())
            {
                "正在读取…"
            } else if self.load_error.is_some()
                || (inbox && self.inbox_error.is_some())
                || (review && self.review_error.is_some())
            {
                "无法读取，请刷新"
            } else if inbox {
                "收件箱已清空"
            } else if review {
                "没有待重新安排的工作"
            } else if self.cache.graph().is_empty() {
                "从第一项工作开始"
            } else if work {
                "暂无工作项"
            } else {
                "当天没有日程"
            };
            let mut empty = column()
                .items_center()
                .justify_center()
                .flex_1()
                .min_h_0()
                .gap_2()
                .child(title(prompt).text_size(px(14.)));
            if self.load_error.is_none() && !self.pending {
                if review {
                    empty = empty.child(
                        button("return-agenda", "查看日程    F7", Agenda).bg(rgb(colors().card)),
                    );
                } else if inbox {
                    if self.inbox_task.is_none() && self.inbox_error.is_none() {
                        empty = empty.child(
                            button("empty-capture", "收集想法    C", Capture)
                                .bg(rgb(colors().card))
                                .text_color(self.palette.accent.gpui()),
                        );
                    }
                } else {
                    if !work && !self.cache.graph().is_empty() {
                        empty = empty.child(
                            button(
                                "review-unscheduled",
                                "继续昨日工作或安排未排期任务    V",
                                Review,
                            )
                            .bg(rgb(colors().card)),
                        );
                    }
                    empty = empty
                        .child(primary_action("first-add", "＋  新建工作项    A", Add).h(px(36.)))
                        .child(
                            button("quick-capture", "先记到收件箱    C", Capture)
                                .text_color(self.palette.muted.gpui()),
                        );
                }
            }
            list = list.child(empty);
        }
        if !review && !inbox {
            return list.into_any_element();
        }
        let note = if review && error.is_none() && n > 0 {
            let [overdue, yesterday, unscheduled] = self.review_counts;
            format!(
                "{}    过期 {overdue}    昨日未完成 {yesterday}    未排期 {unscheduled}    ·    可同时符合多项",
                self.workspace_zone.name()
            )
        } else if review {
            self.workspace_zone.name().to_owned()
        } else {
            format!("{}    转为工作项后可以排期", self.timezone.name())
        };
        list.child(
            row().flex_none().px(px(12.)).h(px(39.)).child(
                self.muted(note)
                    .flex_1()
                    .min_w_0()
                    .pl(px(5.))
                    .text_size(px(11.)),
            ),
        )
        .into_any_element()
    }
}
