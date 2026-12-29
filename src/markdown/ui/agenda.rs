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
        let Some(target) = self.list_location(i) else {
            return div().into_any_element();
        };
        let day = matches!(target, Location::Day(_));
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
                let id = entry.id;
                let at = entry
                    .captured_at
                    .with_timezone(&self.timezone)
                    .format("%m-%d %H:%M");
                return pane::entry_inline(
                    format!("capture-{id}"),
                    Icon::Book,
                    entry.title.clone(),
                    Some(format!("{at}   ·   {}", abbreviated(id))),
                    current == Some(id),
                )
                .on_click(
                    cx.listener(move |app, event: &gpui_kit::ClickEvent, w, cx| {
                        if !matches!(app.location, Location::Inbox(_))
                            || !app.inbox.iter().any(|r| r.id == id)
                        {
                            return;
                        }
                        app.locate(Location::Inbox(Some(id)), cx);
                        if event.click_count() == 2 {
                            app.file_item(w, cx);
                        }
                    }),
                )
                .into_any_element();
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
        if (!day && room >= px(520.)) || matches!(self.location, Location::Work(_)) {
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
                    .child(crate::reading::inline(label)),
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
                cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                    if app.list_location(i) != Some(target) {
                        return;
                    }
                    if app.index() != Some(i) {
                        app.select_index(i, cx);
                    }
                    if event.click_count() == 2 && app.selected_work() == Some(id) {
                        app.show_graph(id, cx);
                    }
                }),
            )
            .into_any_element()
    }

    pub(super) fn read_capture(&self) -> Div {
        let paper = column().min_h_0().flex_1().px_6().py_5().gap_3();
        if let Some(i) = self.index() {
            let row = &self.inbox[i];
            paper.child(caption(format!("收件  ·  {}", row.id))).child(
                column()
                    .id(format!("read-{}", row.id))
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .text_size(px(17.))
                            .line_height(px(29.))
                            .child(crate::reading::inline(&row.title)),
                    ),
            )
        } else if self.inbox_task.is_some() {
            paper.child(caption("正在读取…"))
        } else if let Some(e) = &self.inbox_error {
            paper.child(caption(e.clone()))
        } else if matches!(self.location, Location::Inbox(Some(_))) {
            paper
                .child(title("这条收件已整理或移出"))
                .child(caption("请重新选择。"))
        } else {
            paper
                .child(title("收件箱已清空"))
                .child(caption("按 C 收集一条想法。"))
        }
    }

    pub(super) fn agenda(&self, width: f32, cx: &mut Context<Self>) -> AnyElement {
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
        if inbox
            && self.layout().list.is_none()
            && matches!(self.location, Location::Inbox(Some(_)))
            && self.index().is_none()
            && self.inbox_task.is_none()
            && error.is_none()
        {
            list = list.child(caption("这条收件已整理或移出，请重新选择。").p_2());
        }
        if n > 0 {
            let room = px(width);
            list = list.child(
                uniform_list(
                    "entries",
                    n,
                    cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                        range
                            .take_while(|i| *i < app.len())
                            .map(|i| app.list_row(i, room, cx))
                            .collect()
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
        if !review {
            return list.into_any_element();
        }
        let note = if error.is_none() && n > 0 {
            let [overdue, yesterday, unscheduled] = self.review_counts;
            format!(
                "{}    过期 {overdue}    昨日未完成 {yesterday}    未排期 {unscheduled}    ·    可同时符合多项",
                self.workspace_zone.name()
            )
        } else {
            self.workspace_zone.name().to_owned()
        };
        list.child(self.page_footer(self.muted(note).text_size(px(11.)).truncate()))
            .into_any_element()
    }
}
