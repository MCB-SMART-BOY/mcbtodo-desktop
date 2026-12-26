//! Day workspace. One service observation supplies all three independently
//! scrollable lists. The same work can be both overdue and ready to start.
use super::*;

const LANES: [&str; 3] = ["待处理", "可执行", "时间轴"];

impl WorkspaceApp {
    fn lane_color(&self, lane: usize) -> Rgba {
        let p = self.palette;
        [p.warning, p.success, p.block][lane].gpui()
    }

    fn board_entry(&self, lane: usize, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = self.palette;
        let Some(data) = self.board.data.as_ref() else {
            return div().into_any_element();
        };
        let slot = self.board.slot(lane, i);
        let selected = self.location == Location::Board(lane, slot);
        // Link repeated work by UUID without confusing another occurrence
        // with the exact time block targeted by the current selection.
        let linked = !selected && slot.is_some_and(|s| Some(s.work_id()) == self.location.id());
        let active = if selected {
            rgb(colors().select)
        } else if linked {
            p.accent.gpui_alpha(0.075)
        } else {
            rgb(colors().card)
        };
        let c = colors();
        let mut body = row()
            .id(ElementId::named_usize(
                ["pending-row", "ready-row", "timeline-row"][lane],
                i,
            ))
            .w_full()
            .min_w_0()
            .h(px(50.))
            .px(px(15.))
            .gap(px(11.))
            .cursor_pointer()
            .bg(active)
            .border_b_1()
            .border_color(rgb(c.rule))
            .hover(move |s| if selected { s } else { s.bg(rgb(c.hover)) })
            .on_click(
                cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                    app.select_board(lane, i, cx);
                    if event.click_count() == 2
                        && let Some(id) = app.selected_work()
                    {
                        app.show_graph(id, cx)
                    }
                }),
            );

        let mut text = column().flex_1().gap(px(2.));
        let label = |name: &str| {
            title(name.to_owned())
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
        };
        let linked_mark = || {
            caption("同一工作")
                .text_color(p.accent.gpui())
                .text_size(px(11.))
                .flex_none()
        };
        if lane == 2 {
            let item = &data.timeline[i];
            let (kind, tint) = self.kind(item.kind);
            body = body.child(
                column()
                    .items_center()
                    .gap_1()
                    .w(px(13.))
                    .h_full()
                    .child(div().w(px(1.)).flex_1().bg(rgb(colors().border)))
                    .child(div().size_2().rounded_full().bg(tint))
                    .child(div().w(px(1.)).flex_1().bg(rgb(colors().border))),
            );
            let mut stamp = row().child(
                mono(time_text(item, self.workspace_zone))
                    .flex_1()
                    .text_size(px(11.))
                    .text_color(tint),
            );
            if linked {
                stamp = stamp.child(linked_mark());
            } else {
                stamp = stamp.child(caption(kind).text_size(px(11.)));
            }
            text = text.child(label(&item.title)).child(stamp);
        } else {
            let (item, subtitle) = if lane == 0 {
                let r = &data.pending[i];
                let mut labels = Vec::new();
                if r.overdue
                    && let Some(day) = r
                        .item
                        .deadline
                        .and_then(|d| d.local_date(self.workspace_zone))
                {
                    labels.push(format!("逾期 {}", day.format("%m-%d")));
                }
                if let Some(previous) = r.previous {
                    labels.push(format!(
                        "昨日 {}",
                        previous
                            .start()
                            .with_timezone(&self.workspace_zone)
                            .format("%H:%M")
                    ));
                }
                if r.unscheduled {
                    labels.push("未排期".into());
                }
                (&r.item, labels.join(" · "))
            } else {
                let item = &data.ready[i];
                (item, format!("{}  /  {}", item.project, item.task))
            };
            body = body.child(super::agenda::progress_mark(
                Some(item.status),
                item.blocked,
            ));
            let mut top = row().min_w_0().child(label(&item.title).flex_1());
            if linked {
                top = top.child(linked_mark());
            }
            let mut meta = row().min_w_0().child(
                caption(subtitle)
                    .text_size(px(11.))
                    .min_w_0()
                    .truncate()
                    .flex_1()
                    .when(lane == 0 && data.pending[i].overdue, |d| {
                        d.text_color(p.error.gpui())
                    }),
            );
            let tag = if item.blocked {
                Some(("受阻".into(), p.warning))
            } else if lane == 1 && item.status == WorkUnitStatus::InProgress {
                Some(("进行中".into(), p.success))
            } else if lane == 1 {
                item.deadline
                    .and_then(|d| d.local_date(self.workspace_zone))
                    .map(|day| {
                        (
                            format!("{} 截止", day.format("%m-%d")),
                            if day < self.day { p.error } else { p.muted },
                        )
                    })
            } else {
                None
            };
            if let Some((name, ink)) = tag {
                meta = meta.child(
                    caption(name)
                        .text_size(px(11.))
                        .flex_none()
                        .text_color(ink.gpui()),
                );
            }
            text = text.child(top).child(meta);
        }
        body.child(text).into_any_element()
    }

    fn lane(&self, lane: usize, active: usize, cx: &mut Context<Self>) -> Div {
        let c = colors();
        let n = self.board.len(lane);
        let header = row()
            .id(ElementId::named_usize("lane", lane))
            .h(px(38.))
            .flex_none()
            .gap(px(8.))
            .px(px(17.))
            .cursor_pointer()
            .border_b_1()
            .border_color(rgb(c.rule))
            .when(active == lane, |t| t.bg(rgb(c.hover)))
            .hover(move |s| s.bg(rgb(c.hover)))
            .child(div().size(px(6.)).rounded_full().bg(self.lane_color(lane)))
            .child(title(LANES[lane]).text_size(px(12.)))
            .child(caption(n.to_string()).text_size(px(11.)))
            .on_click(cx.listener(move |app, _, _, cx| {
                if lane != active {
                    app.locate(Location::Board(lane, app.board.slot(lane, 0)), cx);
                }
            }));
        let mut list = column()
            .flex_1()
            .min_w(px(244.))
            .h_full()
            .overflow_hidden()
            .when(lane > 0, |s| s.border_l_1().border_color(rgb(c.border)))
            .child(header);
        if n > 0 {
            list = list.child(
                uniform_list(
                    ["pending", "ready", "timeline"][lane],
                    n,
                    cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                        range
                            .filter(|i| *i < app.board.len(lane))
                            .map(|i| app.board_entry(lane, i, cx))
                            .collect::<Vec<_>>()
                    }),
                )
                .w_full()
                .flex_1()
                .track_scroll(&self.board.scroll[lane]),
            );
        } else {
            let hint = if self.board.loading.is_some() {
                "正在读取…"
            } else if self.board.error.is_some() {
                "未能读取"
            } else {
                ["已整理完毕", "暂无可执行工作", "当天还没有安排"][lane]
            };
            list = list.child(self.muted(hint).p_4().text_center());
            if lane == 1 && self.board.error.is_none() && self.board.loading.is_none() {
                list = list.child(
                    button("create-first", "新建工作  A", Add)
                        .text_color(self.palette.accent.gpui()),
                );
            }
        }
        list
    }

    pub(super) fn render_board(&self, lane: usize, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let mut outer = column().flex_1().min_h_0().gap_0();
        if let Some(err) = &self.board.error {
            outer = outer.child(
                div()
                    .text_color(p.error.gpui())
                    .child(format!("工作台读取失败 · {err}    R 重试")),
            );
        }
        let c = colors();
        let lanes = row()
            .id("board-columns")
            .flex_1()
            .min_h_0()
            .min_w_0()
            .gap_0()
            .overflow_x_scroll()
            .track_scroll(&self.board.columns)
            .children((0..LANES.len()).map(|i| self.lane(i, lane, cx)));
        outer = outer.child(lanes);
        let mut selection = row()
            .h(px(42.))
            .flex_none()
            .px(px(16.))
            .gap_1()
            .border_t_1()
            .border_color(rgb(c.border));
        if let Some(item) = self.selected_summary() {
            let closed = matches!(
                item.status,
                WorkUnitStatus::Completed | WorkUnitStatus::Cancelled
            );
            let tip = format!("{} · {}", item.title, item.id);
            selection = selection.child(
                title(item.title.clone())
                    .id("board-selection")
                    .text_size(px(12.))
                    .flex_1()
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx)),
            );
            if item.blocked {
                selection = selection.child(self.muted("有前置").flex_none().text_size(px(11.)));
            }
            selection = selection.child(
                control("board-graph")
                    .px_1p5()
                    .child(icon(Icon::Graph, c.subtle))
                    .aria_label("关系图")
                    .tooltip(|w, cx| Tooltip::new("关系图    F9").build(w, cx))
                    .on_click(|_, w, cx| w.dispatch_action(Graph.boxed_clone(), cx)),
            );
            if closed {
                selection = selection.child(button("board-reopen", "重开  O", Reopen));
            } else {
                if self.selected_span().is_some()
                    || self.review_row().is_some_and(|r| r.previous.is_some())
                {
                    selection = selection.child(button("carry", "移动  M", MoveBlock).px_1p5());
                }
                selection =
                    selection.child(button("board-schedule", "排期  S", ScheduleBlock).px_1p5());
                if !item.blocked {
                    selection = selection.child(
                        button("board-done", "完成  X", Done)
                            .px_1p5()
                            .text_color(p.success.gpui())
                            .bg(p.success.gpui_alpha(0.1)),
                    );
                }
            }
        } else {
            selection = selection.child(
                self.muted(
                    self.detail_error
                        .as_deref()
                        .unwrap_or("选择工作项后可调整时间、检查依赖或起草计划"),
                )
                .flex_1(),
            );
        }
        selection = selection.child(
            button("new-plan", "起草  Z", PlanNew)
                .px_1p5()
                .text_color(rgb(c.accent)),
        );
        outer.child(selection)
    }
}
