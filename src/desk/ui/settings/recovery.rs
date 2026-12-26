//! This is an inventory of what this window actually loaded. An archive cannot
//! safely be deleted while other windows and the external clients can write it.
use super::*;

impl Workbench {
    pub(in crate::desk::ui) fn open_recovery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_preferences(w, cx);
        if self.settings.is_some() {
            self.select_settings(Tab::Recovery, w, cx);
        }
    }

    pub(super) fn recovery_page(&self, cx: &mut Context<Self>) -> Div {
        let threads = self.shown.conversations();
        let messages = threads.iter().map(|c| c.count).sum::<usize>();
        let desk = &self.shown;
        let drafts = self.unsaved_labels(cx);
        let entry = |name: &'static str, note: String| {
            column()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .child(section(name))
                .child(caption(note).whitespace_normal().line_height(px(20.)))
        };
        let expanded = self.settings.as_ref().is_some_and(|s| s.drafts_expanded);
        let mut pending = row().flex_wrap().flex_none().child(entry(
            "本窗口未提交的输入",
            if drafts.is_empty() {
                "没有待处理草稿。".into()
            } else {
                format!("有 {} 组输入需要核对。", drafts.len())
            },
        ));
        if !drafts.is_empty() {
            pending = pending.child(
                button(
                    "draft-inventory",
                    if expanded {
                        "收起清单"
                    } else {
                        "检查草稿"
                    },
                )
                .on_click(cx.listener(|app, _, _, cx| {
                    if let Some(s) = app.settings.as_mut() {
                        s.drafts_expanded = !s.drafts_expanded;
                        cx.notify();
                    }
                })),
            );
        }
        let activity =
            button("recovery-activity", "查看活动").on_click(cx.listener(|app, _, w, cx| {
                if app.sending || app.read_denied {
                    return;
                }
                app.close_settings(w, cx);
                if app.settings.is_none() {
                    app.open_activity(w, cx);
                }
            }));
        let back = button("recovery-return", "返回原页")
            .on_click(cx.listener(|app, _, w, cx| app.close_settings(w, cx)));
        let mut pane = column()
            .gap_4()
            .flex_none()
            .child(
                row()
                    .flex_wrap()
                    .child(
                        caption(format!(
                            "{}　/　账号 {:.8}",
                            desk.user_name(),
                            desk.user_id().to_string()
                        ))
                        .min_w_0()
                        .flex_1()
                        .truncate(),
                    )
                    .child(activity),
            )
            .child(self.recovery_signals(cx))
            .child(rule())
            .child(entry(
                "当前范围的个人会话",
                format!(
                    "已加载 {} 个会话、{} 条消息。会话记录与共享执行分开保存。",
                    threads.len(),
                    messages
                ),
            ))
            .child(rule())
            .child(pending);
        if expanded && !drafts.is_empty() {
            pane = pane.child(
                column()
                    .gap_2()
                    .pl_3()
                    .border_l_2()
                    .border_color(rgb(colors().event_edge))
                    .children(drafts.into_iter().map(|d| caption(d).whitespace_normal())),
            );
        }
        pane.child(rule()).child(
            row()
                .flex_wrap()
                .child(
                    caption("草稿仅在当前窗口中保留。查看活动不会重发原请求。")
                        .min_w_0()
                        .flex_1()
                        .whitespace_normal()
                        .line_height(px(21.)),
                )
                .child(back),
        )
    }
}
