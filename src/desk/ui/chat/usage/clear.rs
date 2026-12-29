//! Clear only the exact list the user reviewed. The bounded ledger can evict
//! an older turn as a new one settles, so matching a count is insufficient.
use super::*;
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Pending(Arc<[Id]>);

impl Pending {
    pub(super) fn capture(ids: impl Iterator<Item = Id>) -> Self {
        Self(ids.collect())
    }

    fn unchanged(&self, now: impl Iterator<Item = Id>) -> bool {
        !self.0.is_empty() && self.0.iter().copied().eq(now)
    }

    fn permits(&self, shown: Option<&Self>, now: impl Iterator<Item = Id>) -> bool {
        shown.is_some_and(|p| Arc::ptr_eq(&p.0, &self.0)) && self.unchanged(now)
    }
}

impl Workbench {
    fn window_receipts(&self) -> impl Iterator<Item = Id> + '_ {
        // Same visibility predicate as Ledger::clear, including other chats.
        self.turns.ledger.recent(&self.shown).map(|e| e.id)
    }

    fn confirm_usage_clear(&mut self, pending: &Pending, cx: &mut Context<Self>) {
        if !self.meter_allowed() {
            return;
        }
        let shown = self
            .chat_panels
            .usage
            .as_ref()
            .filter(|s| s.matches(&self.shown))
            .and_then(|s| s.clear.as_ref());
        if !pending.permits(shown, self.window_receipts()) {
            cx.notify();
            return;
        }
        // This only forgets numeric samples in this window. No SDK write,
        // current report, saved conversation or other window is affected.
        self.turns.ledger.clear(&self.shown);
        self.usage_change(cx, |s| s.go_to(0));
    }

    pub(super) fn usage_footer(&self, sheet: &Sheet, empty: bool, cx: &mut Context<Self>) -> Div {
        let mut footer = column().flex_none().gap_2();
        let mut buttons = row().justify_end().flex_none().gap_2();
        if let Some(request) = &sheet.clear {
            let ready = request.unchanged(self.window_receipts());
            if ready {
                let pending = request.clone();
                footer = footer
                    .child(
                        caption(format!(
                            "清除本窗口同范围、同项目的 {} 轮统计？",
                            pending.0.len()
                        ))
                        .whitespace_normal(),
                    )
                    .child(caption("涉及各会话，原文和当前程序回报保留。").whitespace_normal());
                buttons = buttons.child(
                    control("confirm-clear-stats")
                        .child("确认清除")
                        .text_color(rgb(colors().red))
                        .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, _, cx| {
                            if ev.click_count() == 1 {
                                app.confirm_usage_clear(&pending, cx);
                            }
                        })),
                );
            } else {
                footer = footer.child(
                    caption("记录已更新，未清除统计。请重新核对。")
                        .whitespace_normal()
                        .text_color(rgb(colors().amber)),
                );
            }
            // Cancel stays where the first click landed.
            buttons = buttons.child(
                control("cancel-clear-stats")
                    .w(px(82.))
                    .child(if ready { "取消" } else { "返回核对" })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.usage_change(cx, |s| {
                            if !ready {
                                s.go_to(0);
                            }
                        });
                    })),
            );
        } else {
            footer = footer
                .child(caption("每轮取末次回报，缺项不计。耗时可重叠。").whitespace_normal())
                .child(
                    caption(format!("仅留本窗口最近 {LIMIT} 轮，关窗清空。")).whitespace_normal(),
                );
            if empty {
                return footer;
            }
            let recipient = Recipient::current(&self.shown);
            buttons = buttons.child(
                control("clear-stats")
                    .w(px(82.))
                    .child("清除统计…")
                    .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, _, cx| {
                        if ev.click_count() == 1
                            && app.meter_allowed()
                            && app.chat_panels.usage.as_ref().is_some_and(|s| {
                                s.clear.is_none()
                                    && s.recipient == recipient
                                    && s.matches(&app.shown)
                            })
                        {
                            let pending = Pending::capture(app.window_receipts());
                            app.usage_change(cx, |s| s.clear = Some(pending));
                        }
                    })),
            );
        }
        footer.child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipts_that_arrive_during_confirmation_are_never_cleared() {
        let [a, b, c] = [Id::new_v4(), Id::new_v4(), Id::new_v4()];
        let pending = Pending::capture([b, a].into_iter());
        let current = pending.clone();
        assert!(pending.permits(Some(&current), [b, a].into_iter()));
        assert!(!pending.permits(Some(&current), [c, b, a].into_iter()));
        assert!(!pending.permits(Some(&current), [c, b].into_iter()));
        assert!(!pending.permits(Some(&current), [b].into_iter()));
        assert!(!pending.permits(None, [b, a].into_iter()));
        let second = Pending::capture([b, a].into_iter());
        assert!(!pending.permits(Some(&second), [b, a].into_iter()));
    }
}
