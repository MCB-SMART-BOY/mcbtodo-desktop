//! The review area is read-only until the user explicitly files or schedules.
//! Matching a phrase suggests checking a task, never a dependency or update.
use super::*;

/// Match adjacent characters in CJK phrases and words of at least three
/// letters elsewhere. Dates and punctuation alone never imply a connection.
fn matches_material(title: &str, original: &str) -> bool {
    let title = title.to_lowercase();
    let mut prev: Option<usize> = None;
    let mut first: Option<usize> = None;
    for (i, ch) in title.char_indices() {
        if !ch.is_alphabetic() {
            prev = None;
            first = None;
            continue;
        }
        let end = i + ch.len_utf8();
        if let Some(start) = first
            && original.contains(&title[start..end])
        {
            return true;
        }
        if let Some(start) = prev
            && ('一'..='鿿').contains(&ch)
            && !matches!(
                &title[start..end],
                "时间" | "调整" | "工作" | "原文" | "更新"
            )
            && original.contains(&title[start..end])
        {
            return true;
        }
        first = prev;
        prev = Some(i);
    }
    false
}

impl Workbench {
    pub(super) fn inbox_suggestions(&self, item: &WorkItem, cx: &mut Context<Self>) -> Div {
        let id = item.id;
        let sources = self.mail.index.sources(id);
        let mut area = column().gap_2().flex_none();
        if self.nav.compact_details {
            area = area.child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(item.title.clone()),
            );
        }
        let reported = sources.iter().any(|e| e.reported);
        let detail = if self.mail.index.failed.contains(&id) {
            "本机依据读取失败，请检查状态目录。"
        } else if sources.first().is_some_and(|e| e.example) {
            "场地改为二号厅。通知与日历均保留 14:00 开幕。"
        } else if reported {
            "包含未核实的转述，建议先对照来源。"
        } else if sources.len() > 1 {
            "有多份依据，请核对原文是否一致。"
        } else if sources.is_empty() {
            "可直接转为工作。需要跟进时，先起草回复或补充依据。"
        } else {
            "请先核对来源，再决定是否调整工作。"
        };
        area = area
            .child(
                row()
                    .child(icon(Icon::Plan, colors().accent))
                    .child(
                        caption("整理建议")
                            .text_color(rgb(colors().accent))
                            .text_size(px(12.)),
                    )
                    .child(div().flex_1())
                    .child(caption(short_code(id)).text_size(px(11.))),
            )
            .child(div().text_size(px(13.)).line_height(px(22.)).child(detail));
        if reported && sources.iter().any(|e| !e.reported) {
            area = area.child(
                caption("转述尚未核实，建议暂不据此改期。")
                    .text_color(rgb(colors().amber))
                    .line_height(px(20.)),
            );
        }
        let label = if sources.is_empty() {
            "原始来源".into()
        } else {
            format!("原始来源 · {}", sources.len())
        };
        area = area.child(
            row()
                .flex_wrap()
                .gap_1()
                .child(
                    control("citation")
                        .px_1()
                        .child(icon(Icon::File, colors().muted))
                        .child(label)
                        .on_click(cx.listener(move |a, _, w, cx| a.view_evidence(id, w, cx))),
                )
                .child(
                    control("reply")
                        .px_1()
                        .child(icon(Icon::Edit, colors().muted))
                        .child(if self.mail.index.has_reply(id) {
                            "继续草稿"
                        } else {
                            "起草回复"
                        })
                        .on_click(cx.listener(move |a, _, w, cx| a.edit_reply(id, w, cx))),
                ),
        );
        if let Some(original) = self.inbox_reference(id) {
            let query = original.to_lowercase();
            let mut matched = self
                .shown
                .view
                .rows
                .iter()
                .filter(|r| {
                    r.item.status.is_active()
                        && !r.item.inbox
                        && matches_material(&r.item.title, &query)
                })
                .take(3)
                .peekable();
            if matched.peek().is_some() {
                area = area.child(caption("可能相关 · 按原文匹配").text_size(px(11.)).mt_2());
                for r in matched {
                    let target = r.item.id;
                    area = area.child(
                        control(format!("verify-{target}"))
                            .w_full()
                            .justify_start()
                            .px_1()
                            .h(px(29.))
                            .child(state(r))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(r.item.title.clone()),
                            )
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(move |a, _, w, cx| {
                                if a.inbox_selected(id) {
                                    a.inspect_visible_work(target, w, cx)
                                }
                            })),
                    );
                }
            }
        }
        let view = cx.weak_entity();
        area = area.child(
            row()
                .flex_wrap()
                .gap_1()
                .child(
                    Button::new("check-message-work")
                        .small()
                        .ghost()
                        .label("核对其他工作")
                        .dropdown_caret(true)
                        .dropdown_menu(move |mut menu, w, cx| {
                            menu = menu
                                .scrollable(true)
                                .max_h(w.viewport_size().height - px(60.));
                            let Some(app) = view.upgrade() else {
                                return menu;
                            };
                            let desk = app.read(cx);
                            let mut empty = true;
                            for work in desk.shown.view.rows.iter().filter(|r| !r.item.inbox) {
                                let view = view.clone();
                                let target = work.item.id;
                                let label = format!("{}  {}", short_code(target), work.item.title);
                                menu = menu.item(PopupMenuItem::new(label).on_click(
                                    move |_, w, cx| {
                                        let _ = view.update(cx, |a, cx| {
                                            if a.inbox_selected(id) {
                                                a.inspect_visible_work(target, w, cx)
                                            }
                                        });
                                    },
                                ));
                                empty = false;
                            }
                            if empty {
                                menu = menu.item(
                                    PopupMenuItem::new("当前范围没有可见工作").disabled(true),
                                );
                            }
                            menu
                        }),
                )
                .when(
                    self.inbox_ready()
                        && self
                            .shown
                            .view
                            .rows
                            .iter()
                            .any(|r| r.item.status.is_active() && !r.item.inbox),
                    |row| {
                        row.child(
                            control("draft-change")
                                .h(px(28.))
                                .child("拟定变更")
                                .text_color(rgb(colors().accent))
                                .on_click(
                                    cx.listener(move |a, _, w, cx| a.draft_change(id, w, cx)),
                                ),
                        )
                    },
                ),
        );
        area = area.child(
            outline("discuss-receipt")
                .w_full()
                .justify_start()
                .child(icon(Icon::Chat, colors().muted))
                .child("在会话中讨论")
                .child(div().flex_1())
                .child(icon(Icon::Right, colors().subtle))
                .on_click(cx.listener(move |a, _, w, cx| {
                    if a.inbox_selected(id) {
                        a.attach_inbox(id, w, cx)
                    }
                })),
        );
        if self.nav.compact_details {
            area = area.child(self.work_resource_links(id, cx));
        }
        area.child(
            row()
                .pt_3()
                .mt_1()
                .border_t_1()
                .border_color(rgb(colors().rule))
                .child(icon(Icon::Folder, colors().muted))
                .child(
                    caption(scope_caption(&self.shown, item.home))
                        .text_size(px(12.))
                        .line_height(px(18.)),
                ),
        )
    }

    pub(super) fn inbox_receipt(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (scope, action) = self.mail.receipt.as_ref()?;
        if *scope != self.shown.scope {
            return None;
        }
        let link = match action {
            InboxAction::File { id, .. }
                if self
                    .shown
                    .view
                    .rows
                    .iter()
                    .any(|r| r.item.id == *id && !r.item.inbox) =>
            {
                let id = *id;
                control("go-work")
                    .child("查看工作")
                    .on_click(cx.listener(move |a, _, w, cx| a.inspect_visible_work(id, w, cx)))
            }
            InboxAction::Move { home, id }
                if *home != *scope && self.shown.scopes.iter().any(|s| s.id == *home) =>
            {
                let home = *home;
                let id = *id;
                control("go-moved")
                    .child("到目标范围查看")
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if !a.inbox_ready() {
                            return;
                        }
                        a.room.moved_inbox = Some((home, id));
                        a.choose_scope(home, Page::Board, w, cx)
                    }))
            }
            _ => return None,
        };
        Some(
            row()
                .h(px(35.))
                .flex_none()
                .px_3()
                .bg(rgb(colors().soft))
                .child(icon(Icon::Check, colors().positive))
                .child(caption("已整理").text_size(px(12.)))
                .child(link.text_color(rgb(colors().accent)).text_size(px(12.)))
                .child(div().flex_1())
                .child(
                    control("dismiss-inbox-receipt")
                        .aria_label("关闭回执")
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.mail.receipt = None;
                            cx.notify();
                        })),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_title_hints_require_real_words() {
        assert!(matches_material("协调入场指引", "请更新入场指引和相关资料"));
        assert!(matches_material("制作主视觉海报", "请更新宣传海报"));
        assert!(matches_material("Review SDK", "review sdk release"));
        assert!(!matches_material("只有时间 14:00", "原时间 14:00"));
        assert!(!matches_material("发布文档", "请更新海报和入场指引"));
    }
}
