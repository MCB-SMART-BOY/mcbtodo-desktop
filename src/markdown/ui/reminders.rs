use super::super::reminders::{Inbox as ReminderInbox, State};
use super::*;
use chrono::{DateTime, FixedOffset, Timelike};
use gpui_kit::component::input::Input;
use mcbtodo_client::daemon_client::WriteFailure;

// The preview is a commitment to one instant. Preserve the offset of
// repeated wall-clock times and any seconds entered via RFC 3339.
fn preview_time(at: DateTime<FixedOffset>, zone: Tz) -> String {
    let local = at.with_timezone(&zone);
    let format = if local.second() == 0 && local.nanosecond() == 0 {
        "%Y 年 %-m 月 %-d 日  %H:%M"
    } else {
        "%Y 年 %-m 月 %-d 日  %H:%M:%S%.f"
    };
    if zone == Tz::UTC {
        format!("{}  UTC", local.format(format))
    } else {
        format!(
            "{}  {}  {}",
            local.format(format),
            zone,
            local.format("%:z")
        )
    }
}

impl WorkspaceApp {
    pub(super) fn reminder_panel(&self, inbox: &ReminderInbox, cx: &mut Context<Self>) -> Div {
        let palette = self.palette;
        let c = colors();
        let review = matches!(inbox.state, State::Review(..));
        let compact = self.viewport.width < px(560.) || self.viewport.height < px(465.);
        let mut header = row()
            .flex_none()
            .child(caption("Markdown  /  独立模式").font_weight(FontWeight::MEDIUM))
            .child(div().flex_1());
        if !review && !compact {
            header = header.child(
                self.muted(format!("工作区时间 · {}", self.workspace_zone))
                    .text_size(px(12.)),
            );
        }
        if !matches!(inbox.state, State::Sending(..)) {
            let label = match inbox.state {
                State::Review(..)
                | State::Receipt(
                    _,
                    Err(WriteFailure::Rejected(_) | WriteFailure::StaleRevision),
                    _,
                ) => "返回修改  Esc",
                State::Edit(_) => "取消编辑  Esc",
                _ => "关闭提醒  Esc",
            };
            header = header.child(
                control("reminder-back")
                    .size(px(24.))
                    .px_0()
                    .aria_label(label)
                    .child(icon(Icon::Close, c.subtle))
                    .on_click(|_, window, cx| {
                        window.dispatch_action(ReminderClose.boxed_clone(), cx)
                    }),
            );
        }
        let mut pane = column()
            .id("markdown-reminder-sheet")
            .w(px(if matches!(inbox.state, State::List) {
                594.
            } else {
                486.
            }))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .px(px(if compact { 18. } else { 30. }))
            .pt(px(if compact { 14. } else { 22. }))
            .pb(px(if compact { 16. } else { 30. }))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(c.rule))
            .bg(frosted_surface())
            .gap(px(if review && !compact { 18. } else { 12. }))
            .shadow(crate::components::flyout_shadow())
            .child(header);
        if !review && compact {
            pane = pane.child(caption(format!("工作区时间 · {}", self.workspace_zone)));
        }
        let mut footer = row()
            .flex_wrap()
            .flex_none()
            .pt(px(if review && !compact { 23. } else { 14. }))
            .mt(px(if review && !compact { 17. } else { 4. }))
            .border_t_1()
            .border_color(rgb(c.rule));
        let back = |name| {
            button("reminder-close", name, ReminderClose)
                .h(px(30.))
                .border_1()
                .border_color(rgb(c.rule))
                .text_color(rgb(c.text))
        };
        match &inbox.state {
            State::List => {
                pane = pane
                    .child(
                        row()
                            .flex_wrap()
                            .flex_none()
                            .child(title("提醒收件").flex_1())
                            .child(button("reminder-refresh", "刷新  R", ReminderRefresh))
                            .child(primary_action("reminder-new", "新建提醒  A", ReminderNew)),
                    )
                    .child(caption(
                        "这里显示本地服务已记录的到期提醒。系统通知由设备权限决定。",
                    ));
                if inbox.loading.is_some() {
                    pane = pane.child(caption("正在读取提醒…"));
                }
                if let Some(page) = &inbox.page {
                    if page.notifications.is_empty()
                        && inbox.error.is_none()
                        && inbox.loading.is_none()
                    {
                        pane = pane.child(caption("暂无已到期的提醒。").py_1());
                    }
                    let mut list = column()
                        .id(("reminder-list", inbox.previous.len()))
                        .max_h(px(338.))
                        .overflow_y_scroll();
                    for notice in &page.notifications {
                        let at = notice.scheduled_at.with_timezone(&self.workspace_zone);
                        let seen = notice.created_at.with_timezone(&self.workspace_zone);
                        let mut entry = column()
                            .flex_none()
                            .gap_1()
                            .py_3()
                            .border_t_1()
                            .border_color(rgb(colors().rule))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(notice.title.clone()),
                            )
                            .child(caption(format!(
                                "计划 {}   ·   记录 {}",
                                at.format("%Y-%m-%d %H:%M %:z"),
                                seen.format("%m-%d %H:%M")
                            )));
                        if let Some(target) = notice.target_id {
                            entry = entry
                                .child(self.muted(format!("关联对象 {}", abbreviated(target))));
                        }
                        list = list.child(entry);
                    }
                    pane = pane.child(list);
                    if inbox.loading.is_none() {
                        if !inbox.previous.is_empty() {
                            footer =
                                footer.child(button("newer-reminders", "‹  较新", ReminderPrev));
                        }
                        if page.next_before.is_some() {
                            footer =
                                footer.child(button("older-reminders", "较早  ›", ReminderNext));
                        }
                    }
                }
                footer = footer.child(div().flex_1()).child(back("关闭  Esc"));
            }
            State::Edit(fields) => {
                pane = pane
                    .child(title("新建一次性提醒"))
                    .child(caption(
                        "仅写入当前 Markdown 工作区。不会修改工作、专注计时或日程。",
                    ))
                    .child(self.muted("提醒内容"))
                    .child(
                        Input::new(&fields.title)
                            .bg(gpui_kit::rgb(crate::appearance::colors().field))
                            .aria_label("提醒内容")
                            .tab_index(0)
                            .h(px(39.))
                            .w_full(),
                    )
                    .child(self.muted("提醒时间"))
                    .child(
                        Input::new(&fields.date)
                            .bg(gpui_kit::rgb(crate::appearance::colors().field))
                            .aria_label("提醒时间")
                            .tab_index(1)
                            .h(px(39.))
                            .w_full(),
                    )
                    .child(caption(
                        "输入 YYYY-MM-DD HH:MM。当地重复时刻请填写带时差的 RFC 3339 时间。",
                    ));
                footer = footer
                    .child(back("取消  Esc"))
                    .child(div().flex_1())
                    .child(primary_action("reminder-review", "核对  ↵", ReminderReview));
            }
            State::Review(_, request) => {
                pane = pane
                    .child(title("确认新建提醒").flex_none())
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(15.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(request.title.clone()),
                    )
                    .child(
                        row()
                            .flex_none()
                            .text_color(palette.accent.gpui())
                            .child(icon(Icon::Clock, c.muted))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .child(preview_time(request.at, self.workspace_zone)),
                            ),
                    )
                    .child(
                        caption("到期后由本机服务处理。系统能否显示通知取决于设备状态和权限。")
                            .flex_none(),
                    );
                footer = footer
                    .child(back("返回修改  Esc").min_w(px(108.)))
                    .child(div().flex_1())
                    .child(
                        primary_action("reminder-save", "确认新建  Ctrl ↵", ReminderSave)
                            .min_w(px(122.))
                            .h(px(30.)),
                    );
            }
            State::Sending(..) => pane = pane.child(title("正在提交提醒…")),
            State::Receipt(id, result, fields) => {
                let (label, extra, tint) = match result {
                    Ok(true) => (
                        "提醒已保存",
                        "到期后可在提醒收件中核对。".to_owned(),
                        palette.success,
                    ),
                    Ok(false) => (
                        "已写入，目录同步未确认",
                        "请用编号核对，避免重复创建。".into(),
                        palette.warning,
                    ),
                    Err(WriteFailure::Unknown) => (
                        "未收到确定回执",
                        "请先按编号核对 Markdown 工作区中的提醒，避免重复创建。".into(),
                        palette.warning,
                    ),
                    Err(WriteFailure::Rejected(reason)) => {
                        ("新建提醒被拒绝", reason.clone(), palette.error)
                    }
                    Err(WriteFailure::StaleRevision) => (
                        "工作区已变化",
                        "请先刷新并重新核对。".into(),
                        palette.warning,
                    ),
                };
                let value = id.to_string();
                pane = pane
                    .child(title(label).text_color(tint.gpui()))
                    .child(div().child(extra))
                    .child(mono(value.clone()).text_size(px(12.)));
                footer = footer
                    .child(
                        control("copy-reminder-id")
                            .child("复制编号")
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    value.clone(),
                                ))
                            })),
                    )
                    .child(div().flex_1())
                    .child(back(
                        if matches!(
                            result,
                            Err(WriteFailure::Rejected(_) | WriteFailure::StaleRevision)
                        ) {
                            "返回修改  Esc"
                        } else {
                            "关闭  Esc"
                        },
                    ));
                if matches!(result, Err(WriteFailure::Unknown) | Ok(false)) {
                    let text = format!(
                        "{}  {}  {}",
                        fields.date.read(cx).value(),
                        fields.title.read(cx).value(),
                        id
                    );
                    footer =
                        footer.child(control("copy-reminder-receipt").child("复制详情").on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    text.clone(),
                                ));
                            }),
                        ));
                }
            }
        }
        if let Some(error) = &inbox.error {
            pane = pane.child(
                caption(error.clone())
                    .flex_none()
                    .text_color(palette.error.gpui()),
            );
        }
        if !matches!(inbox.state, State::Sending(..)) {
            pane = pane.child(footer);
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(gpui_kit::rgba(colors().scrim))
            .child(pane)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn review_keeps_distinct_instants_for_a_repeated_hour_and_utc_subseconds() {
        let render =
            |text: &str, zone| preview_time(DateTime::parse_from_rfc3339(text).unwrap(), zone);
        let zone = chrono_tz::America::New_York;
        let early = render("2026-11-01T05:30:00Z", zone);
        let late = render("2026-11-01T06:30:00Z", zone);
        assert!(early.contains("01:30") && early.ends_with("America/New_York  -04:00"));
        assert!(late.contains("01:30") && late.ends_with("America/New_York  -05:00"));
        assert!(render("2026-12-19T08:30:15.125Z", Tz::UTC).ends_with("08:30:15.125  UTC"));
    }
}
