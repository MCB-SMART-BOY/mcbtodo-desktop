//! Current-window signals have different authority and lifetimes. In particular
//! a request receipt never identifies a specific run or tool permission.
use super::*;

fn block(name: &str, note: impl Into<String>) -> Div {
    column()
        .gap_1()
        .flex_none()
        .py_3()
        .border_t_1()
        .border_color(rgb(colors().rule))
        .child(title(name).text_size(px(14.)))
        .child(caption(note).line_height(px(21.)).whitespace_normal())
}

impl Workbench {
    pub(super) fn activity_button(&self, tiny: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let blocked = self.offline.is_some() || self.shown.pending_write().is_some();
        let attention = blocked
            || self
                .last_turn
                .as_ref()
                .is_some_and(TurnReceipt::needs_check)
            || self.shown.write_needs_refresh()
            || self.shown.conversation_warning().is_some()
            || self.live.is_some() && self.shown.agent_approval().is_some();
        #[cfg(all(feature = "team", target_os = "linux"))]
        let attention = attention || self.device_attention_pending();
        let mut button = control("window-activity")
            .px_1()
            .gap_1()
            .child(icon(Icon::Activity, colors().subtle))
            .aria_label("活动与恢复")
            .tooltip(|w, cx| gpui_kit::component::tooltip::Tooltip::new("活动与恢复").build(w, cx))
            .on_click(cx.listener(|app, _, w, cx| app.open_activity(w, cx)));
        if !tiny {
            button = button.child("活动");
        }
        if attention {
            button = button
                .child(div().size(px(6.)).rounded_full().bg(rgb(if blocked {
                    colors().red
                } else {
                    colors().amber
                })))
                .aria_label(if blocked {
                    "活动与恢复，写入暂不可用"
                } else {
                    "活动与恢复，有待核对事项"
                });
        }
        button
    }

    pub(super) fn open_activity(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.read_denied || self.lookup.is_some() || self.nav.shift.is_some() {
            return;
        }
        if !self.begin_shell_navigation(w, cx) {
            return;
        }
        self.activity_focus = Some(w.focused(cx).unwrap_or_else(|| self.focus.clone()));
        w.focus(&self.focus, cx);
        cx.notify();
    }
    fn close_activity(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.activity_focus.take() {
            w.focus(&focus, cx);
            cx.notify();
        }
    }

    pub(super) fn recovery_signals(&self, cx: &mut Context<Self>) -> Div {
        self.activity_signals(false, cx)
    }

    fn refresh_activity(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("activity-refresh")
            .gap_1()
            .px_1()
            .child(icon(Icon::Refresh, colors().subtle))
            .child(if self.offline.is_some() {
                "重新连接"
            } else {
                "刷新状态"
            })
            .on_click(cx.listener(|app, _, w, cx| {
                if app.sending {
                    return;
                }
                if app.offline.is_some() {
                    app.reconnect(w, cx);
                } else {
                    app.request(None, w, cx);
                }
            }))
    }

    fn activity_signals(&self, drawer: bool, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let mut list = column().flex_none();
        if !drawer || self.offline.is_some() {
            let mut connection = if self.offline.is_some() {
                block(
                    "连接中断",
                    "以下内容来自上次读取。重连后重新核对，不重发原操作。",
                )
            } else {
                block(
                    "工作区",
                    format!(
                        "{} · {} · 视图版本 {}",
                        desk.scope_label(),
                        desk.zone,
                        desk.view.cursor.seq
                    ),
                )
            };
            if !self.sending {
                connection = connection.child(row().child(self.refresh_activity(cx)));
            }
            list = list.child(connection);
        }
        if let Some(pending) = desk.pending_write() {
            let id = pending.id().to_string();
            list = list.child(
                block(
                    "原请求待核对",
                    format!(
                        "{id}\n{}停止查询不会撤回原请求。",
                        crate::workspace_client::pending_hint(desk.pending_reason())
                    ),
                )
                .child(row().flex_wrap().child(
                    button("copy-request-id", "复制请求编号").on_click(cx.listener(
                        move |app, _, _, cx| {
                            if app.shown.pending_write() == Some(pending) {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    id.clone(),
                                ));
                            }
                        },
                    )),
                )),
            );
        }
        if desk.write_needs_refresh() {
            list = list.child(block("写入已保存", "等待工作台重新读取。无需再次提交。"));
        }
        if !drawer && desk.pending_write().is_none() && !desk.write_needs_refresh() {
            list = list.child(block(
                "写入回执",
                desk.last_acknowledged_write().map_or_else(
                    || "本窗口当前没有待核对提示。其他登录的请求需回原登录核对。".to_owned(),
                    |id| format!("本窗口当前范围最近已确认的请求\n{id}"),
                ),
            ));
        }
        if self
            .last_turn
            .as_ref()
            .is_some_and(TurnReceipt::needs_check)
        {
            let note = if self.last_turn.as_ref().is_some_and(|t| t.plan_unknown) {
                "计划回执待核对。请检查原计划，避免重复提问。"
            } else if self.last_turn.as_ref().is_some_and(|t| t.only_here) {
                "回复可能仅在本窗口可见。请回到原会话复制内容。"
            } else {
                "请核对本轮派发与执行记录，避免重复提问。"
            };
            let mut pending = block("会话待核对", note);
            if drawer {
                pending = pending.child(
                    row().child(
                        control("activity-turn")
                            .text_color(rgb(colors().accent))
                            .child("查看本轮")
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.close_activity(w, cx);
                                if app.page != Page::Chat {
                                    app.navigate(Page::Chat, w, cx);
                                }
                            })),
                    ),
                );
            }
            list = list.child(pending);
        } else if let Some(warning) = desk.conversation_warning() {
            list = list.child(block("个人会话留存", warning));
        }
        list
    }

    pub(super) fn activity_view(&self, body: Div, width: f32, cx: &mut Context<Self>) -> Div {
        let mut list = column().flex_none().gap_2();
        if let Some(live) = &self.live {
            let state = if live.stopping {
                "已请求停止，正在等待程序返回。"
            } else if self.shown.agent_approval().is_some() {
                "有一项工具请求待答复。请返回原会话核对动作和参数。"
            } else {
                "当前会话正在等待程序返回。"
            };
            list = list.child(
                block("本窗口会话", state).child(
                    row().child(
                        button("activity-reply", "回到原会话")
                            .on_click(cx.listener(|app, _, w, cx| app.close_activity(w, cx))),
                    ),
                ),
            );
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        {
            let device = self.device_attention();
            let count = device.len();
            for (item, run, blocked, note) in device.into_iter().take(3) {
                let (glyph, label, ink) = if blocked {
                    (Icon::Alert, "本机记录无法读取", colors().red)
                } else {
                    (Icon::Clock, "本机结果待核对", colors().amber)
                };
                list = list.child(
                    column()
                        .flex_none()
                        .border_t_1()
                        .border_color(rgb(colors().rule))
                        .py_3()
                        .gap_2()
                        .child(
                            row()
                                .child(icon(glyph, ink))
                                .child(title(label).text_size(px(14.)).text_color(rgb(ink))),
                        )
                        .child(
                            caption(note)
                                .whitespace_normal()
                                .line_height(px(22.))
                                .text_color(rgb(colors().subtle)),
                        )
                        .child(
                            control(format!("device-{item}-{run}"))
                                .justify_start()
                                .px_0()
                                .child(icon(Icon::Right, colors().accent))
                                .child("检查本机记录")
                                .text_color(rgb(colors().accent))
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    app.close_activity(w, cx);
                                    app.open_device_result((item, run), w, cx);
                                })),
                        ),
                );
            }
            if count > 3 {
                list = list.child(
                    control("device-all")
                        .child(format!("查看全部 {count} 项本机记录"))
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.close_activity(w, cx);
                            app.open_device_list(w, cx);
                        })),
                );
            }
        }
        list = list.child(self.activity_signals(true, cx));
        if self.shown.pending_write().is_none()
            && !self.shown.write_needs_refresh()
            && let Some(id) = self.shown.last_acknowledged_write()
        {
            list = list.child(block(
                "已确认的写入",
                format!("本窗口当前范围最近一笔\n{id}"),
            ));
        }
        // Status and refresh stay together. Only the rows below this divider
        // leave the activity sheet for another destination.
        list = list.child(div().h(px(1.)).bg(rgb(colors().rule)).flex_none());
        #[cfg(feature = "team")]
        {
            let reviews = self.review_count().map_or_else(
                || "复核数量待核对".to_owned(),
                |n| format!("本人待复核 {n} 项"),
            );
            list = list.child(
                control("activity-work")
                    .px_0()
                    .justify_start()
                    .child(icon(Icon::Run, colors().subtle))
                    .child("任务中心")
                    .child(div().flex_1())
                    .child(caption(reviews))
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.close_activity(w, cx);
                        app.open_my_reviews(w, cx);
                    })),
            );
        }
        if self.enabled(Task::Log) {
            list = list.child(
                column()
                    .flex_none()
                    .child(
                        control("activity-history")
                            .px_0()
                            .justify_start()
                            .child(icon(Icon::History, colors().subtle))
                            .child("本窗口操作历史")
                            .child(div().flex_1())
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.close_activity(w, cx);
                                app.perform(Task::Log, w, cx);
                            })),
                    )
                    .child(
                        control("activity-data")
                            .px_0()
                            .justify_start()
                            .child(icon(Icon::Settings, colors().subtle))
                            .child("数据与恢复")
                            .child(div().flex_1())
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.close_activity(w, cx);
                                app.open_recovery(w, cx);
                            })),
                    ),
            );
        }
        let scope = self.shown.scope_label();
        #[cfg(feature = "team")]
        let scope = self
            .background
            .observed_time(&self.shown)
            .map_or(scope.clone(), |at| format!("{scope}  ·  上次核对 {at}"));
        let mut status = row()
            .flex_none()
            .child(caption(scope).min_w_0().flex_1().truncate());
        if self.offline.is_none() && !self.sending {
            status = status.child(self.refresh_activity(cx));
        }
        let card = dialog_surface("activity-list")
            .child(
                row()
                    .flex_none()
                    .child(title("后台活动").text_size(px(15.)).flex_1())
                    .child(
                        control("dismiss-activity")
                            .px_0()
                            .aria_label("关闭活动")
                            .child(icon(Icon::Close, colors().subtle))
                            .on_click(cx.listener(|app, _, w, cx| app.close_activity(w, cx))),
                    ),
            )
            .child(status)
            .child(list);
        window_content()
            .relative()
            .key_context("DailyPalette")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                cx.stop_propagation();
                app.close_activity(w, cx);
            }))
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .p_4()
                    .bg(gpui_kit::rgba(colors().scrim))
                    .child(
                        div()
                            .id("activity-scrim")
                            .absolute()
                            .inset_0()
                            .on_click(cx.listener(|app, _, w, cx| app.close_activity(w, cx))),
                    )
                    .child(card.occlude()),
            )
    }
}
