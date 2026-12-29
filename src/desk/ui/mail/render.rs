use super::*;
use crate::components::pane::{self, Role};
use crate::private_mail::Delivery;
use Intent::*;
use gpui_kit::{component::input::Textarea, prelude::FluentBuilder as _};

fn act(
    id: impl Into<ElementId>,
    label: impl Into<String>,
    action: Intent,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    let primary = matches!(action, Ask | Commit | Capture | Browse | Keep | Paste);
    action_button(id, label, primary)
        .px_2()
        .on_click(cx.listener(move |app, _, w, cx| app.mail_intent(action.clone(), w, cx)))
}
// Keep the original row indices for Pick(i). The optional reading view
// is bounded by the same 512 nonempty lines, including any intervening
// whitespace needed to preserve fences, paragraphs and list nesting.
fn source_rows(text: &str) -> (Vec<(usize, &str)>, bool) {
    let mut rows = text
        .lines()
        .enumerate()
        .filter(|(_, s)| !s.trim().is_empty());
    let visible = rows.by_ref().take(512).collect();
    (visible, rows.next().is_some())
}

fn source_text<'a>(text: &'a str, rows: &[(usize, &str)], more: bool) -> &'a str {
    if more && let Some((last, _)) = rows.last() {
        let end: usize = text
            .split_inclusive('\n')
            .take(*last + 1)
            .map(str::len)
            .sum();
        &text[..end]
    } else {
        text
    }
}

fn lines(text: &str, formatted: bool, cx: &mut Context<Workbench>) -> Div {
    let mut panel = column().min_w_0().flex_none().gap_1();
    let marked = crate::reading::has_markup(text);
    let formatted = formatted && marked;
    if marked {
        panel = panel.child(
            row().flex_none().child(
                control("private-read-mode")
                    .px_1()
                    .text_color(rgb(colors().info))
                    .child(if formatted {
                        "返回原文选段"
                    } else {
                        "阅读排版"
                    })
                    .on_click(cx.listener(move |a, _, _, cx| {
                        if let Some(m) = a.private_mail.as_mut()
                            && m.busy.is_none()
                            && m.confirm.is_none()
                        {
                            m.read_formatted = !formatted;
                            cx.notify();
                        }
                    })),
            ),
        );
    }
    let mut list = column()
        .id("source-text")
        .max_h(px(185.))
        .overflow_y_scroll()
        .bg(rgb(colors().soft))
        .p_2()
        .rounded_md()
        .flex_none();
    let (rows, more) = source_rows(text);
    if formatted {
        list = list.child(
            crate::reading::body("private-source-preview", source_text(text, &rows, more))
                .flex_none(),
        );
    } else {
        for (i, s) in rows {
            list = list.child(
                div()
                    .id(("mail-line", i))
                    .flex_none()
                    .w_full()
                    .cursor_pointer()
                    .line_height(px(22.))
                    .p_1()
                    .rounded_sm()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .child(s.to_string())
                    .on_click(cx.listener(move |app, _, w, cx| app.mail_intent(Pick(i), w, cx))),
            );
        }
    }
    if more {
        list = list.child(caption("已显示前 512 个非空行，请到原来源核对完整内容。"));
    }
    panel.child(list)
}
fn section_box() -> Div {
    column().p_4().gap_2().flex_none()
}
fn mark(s: Status) -> &'static str {
    match s {
        Status::New => "待处理",
        Status::Archived => "已归档",
        Status::History => "回顾",
        Status::Later => "稍后",
    }
}
impl Mail {
    fn sidebar(&self, width: f32, cx: &mut Context<Workbench>) -> Div {
        let mut side = column()
            .id("private-sidebar")
            .flex_1()
            .p_2()
            .overflow_y_scroll();
        if self.items.is_empty() {
            side = side.child(caption("没有已保留的摘录").p_3());
        }
        for e in &self.items {
            let (id, rev) = (e.id, e.message.revision);
            let subtitle = format!(
                "{} · 修订 {} · {} 条记录",
                mark(e.status),
                rev,
                e.decisions.len()
            );
            side = side.child(
                pane::entry_inline(
                    format!("private-entry-{id}"),
                    Icon::File,
                    &e.message.subject,
                    Some(subtitle),
                    self.selected == Some(id),
                )
                .on_click(cx.listener(move |a, _, w, cx| a.mail_intent(View(id, rev), w, cx))),
            );
        }
        pane::frame(Role::List, width)
            .child(pane::header(format!("本机摘录 · {}", self.items.len())))
            .child(side)
            .child(
                pane::footer()
                    .child(list_button(true, cx))
                    .child(div().flex_1())
                    .child(act("reload-private", "刷新列表", Library, cx)),
            )
    }
    fn box_text(&self) -> Div {
        column().flex_none().child(
            Textarea::new(&self.text)
                .aria_label("私人选段")
                .h(px(74.))
                .bg(rgb(colors().field)),
        )
    }
    fn archive(&self, live: &Live, desk: &Desk, cx: &mut Context<Workbench>) -> Div {
        let mut pane = section_box()
            .child(title(&live.source.name).text_size(px(16.)))
            .child(caption(&live.list.hint))
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(caption(format!(
                        "第 {} 页 · {} 项",
                        live.list.page.offset() / 8 + 1,
                        live.list.rows.len()
                    )))
                    .when(live.list.page.offset() > 0, |r| {
                        r.child(act("previous-private", "上一页", Prev, cx))
                    })
                    .when(live.list.next.is_some(), |r| {
                        r.child(act("next-private", "下一页", Next, cx))
                    })
                    .child(act("disconnect-private", "断开并清除", Library, cx)),
            );
        let Some((choice, body)) = &live.opened else {
            if !live.list.readable {
                pane = pane.child(caption("当前授权仅可看目录，不能打开正文。"));
            }
            for (i, pick) in live.list.rows.iter().enumerate() {
                pane = pane.child(
                    row()
                        .items_center()
                        .gap_2()
                        .min_h(px(37.))
                        .border_b_1()
                        .border_color(rgb(colors().rule))
                        .child(div().truncate().flex_1().child(pick.label.clone()))
                        .when(live.list.readable, |row| {
                            row.child(act(("open-resource", i), "打开纯文本", Read(i), cx))
                        }),
                );
            }
            return pane;
        };
        pane = pane.child(title(&choice.label).text_size(px(16.)));
        if let Some(review) = &live.review {
            return pane.child(caption("仅向下列程序发送问题和选段。程序可能留存内容。没有历史、技能、工作附件或工作区工具。"))
                .child(div().child(review.target.clone())).child(caption("问题")).child(div().child(review.question.clone()))
                .child(caption(format!("实际选段 · {} 字节",review.excerpt.len())))
                .child(div().bg(rgb(colors().soft)).p_3().child(review.excerpt.clone()))
                .child(row().gap_2().child(act("cancel-private-agent","取消",Intent::Back,cx)).child(act("send-private","确认本次发送",Ask,cx)));
        }
        pane = pane
            .child(caption(
                "点击原文选段，可在下方缩短。只保留或发送你核对过的连续原文。",
            ))
            .child(lines(body, self.read_formatted, cx))
            .child(self.box_text())
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.subject).aria_label("私人标题").w_full()),
                    )
                    .child(act("keep-source", "保留选段到本机", Keep, cx)),
            );
        if desk.agent_project().is_some() {
            return pane.child(caption("一次性问答不使用工具，不写入会话。需要提问时，请回到会话，点项目路径，选择「改用受限连接…」。"))
                .child(act("source-list", "返回目录", ReturnList, cx));
        }
        pane = pane
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Input::new(&self.question).aria_label("本次问题").w_full()),
                    )
                    .child(act("preview-source", "预览一次性提问", Preview, cx)),
            )
            .child(caption(
                "如需提问，请先在会话中选择受限连接。只读问答不会发布工作或计划。",
            ))
            .child(act("source-list", "返回目录", ReturnList, cx));
        if let Some(text) = &live.answer {
            pane = pane
                .child(caption("本次回答 · 关闭即清除"))
                .child(crate::reading::body("private-reply", text).flex_none());
        }
        pane
    }
    fn local_item(
        &self,
        entry: &Entry,
        desk: &Desk,
        connected: bool,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let online = connected && desk.write_status() == WriteStatus::Ready;
        let msg = &entry.message;
        let mut pane = section_box()
            .child(crate::components::title_inline(&msg.subject))
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(caption(format!(
                        "{} · 修订 {} · {}",
                        msg.source,
                        msg.revision,
                        mark(entry.status)
                    )))
                    .child(act("edit-excerpt", "记更正", Update, cx))
                    .child(act("private-later", "稍后", Mark(Status::Later), cx))
                    .child(act(
                        "private-archive",
                        if entry.status == Status::Archived {
                            "恢复待处理"
                        } else {
                            "归档"
                        },
                        Mark(if entry.status == Status::Archived {
                            Status::New
                        } else {
                            Status::Archived
                        }),
                        cx,
                    ))
                    .child(act("private-forget", "清除…", Forget, cx)),
            );
        match &self.confirm {
            Some(Confirm::Share {
                seen,
                excerpt,
                title: label,
                link,
            }) => {
                let valid = online && *seen == Observation::capture(desk);
                pane = pane
                    .child(caption("私人依据 · 下面的选段不会进入共享工作"))
                    .child(div().child(excerpt.clone()));
                if let Some(id) = link {
                    pane = pane.child(caption("仅在本机建立关联。不会写入工作区。"));
                    if valid && let Some(r) = desk.view.rows.iter().find(|r| r.item.id == *id) {
                        pane = pane.child(div().child(format!("{} · {id}", r.item.title)));
                    }
                } else {
                    pane = pane
                        .child(caption(
                            "将创建一项工作收件。以下标题对有权查看这项工作的成员可见。",
                        ))
                        .child(title(label).text_size(px(16.)))
                        .child(caption(format!(
                            "范围 {} · {}",
                            desk.scope_label(),
                            desk.scope
                        )));
                }
                if valid && link.is_none() {
                    let same = desk
                        .view
                        .rows
                        .iter()
                        .filter(|r| r.item.title == *label)
                        .count();
                    if same > 0 {
                        pane = pane.child(
                            caption(format!("当前视图已有 {same} 项同名工作，确认将另建一项。"))
                                .text_color(rgb(colors().amber)),
                        );
                    }
                }
                return pane.child(
                    row()
                        .gap_2()
                        .child(act("cancel-decision", "返回", Intent::Back, cx))
                        .when(valid, |r| {
                            r.child(act(
                                "confirm-decision",
                                if link.is_some() {
                                    "确认关联"
                                } else {
                                    "确认记入工作收件"
                                },
                                Commit,
                                cx,
                            ))
                        })
                        .when(!valid, |r| {
                            r.child(caption("连接或工作版本已变，请返回重新核对。"))
                        }),
                );
            }
            Some(Confirm::Forget) => {
                return pane
                    .child(caption(
                        "将删除本机摘录、草稿与私人记录。原件、已导出的副本及已发布工作保留。",
                    ))
                    .child(
                        row()
                            .gap_2()
                            .child(act("cancel-remove", "返回", Intent::Back, cx))
                            .child(act("remove-excerpt", "确认清除本机记录", Erase, cx)),
                    );
            }
            _ => {}
        }
        pane = pane
            .child(lines(&msg.body, self.read_formatted, cx))
            .child(caption("选择处理依据 · 只在本机保存"))
            .child(self.box_text())
            .child(
                row()
                    .gap_2()
                    .flex_wrap()
                    .child(act("suggest", "本机提取建议", Analyze, cx))
                    .when(online && desk.focus.is_some(), |r| {
                        r.child(act("link-work", "关联当前工作…", Link, cx))
                    }),
            )
            .child(caption("私人草稿 · 请先保存再离开"))
            .when(
                entry.draft_revision.is_some_and(|r| r != msg.revision),
                |p| {
                    p.child(
                        caption("草稿基于旧版，请核对更正后再用。").text_color(rgb(colors().amber)),
                    )
                },
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .child(Textarea::new(&self.draft).aria_label("私人草稿").h(px(60.))),
                    )
                    .child(act("save-draft", "保存草稿", KeepDraft, cx)),
            );
        if entry.decisions.iter().any(|d| d.state == Delivery::Pending) {
            pane = pane
                .child(caption("有一项工作收件结果未知，请勿重复提交。"))
                .when(connected, |p| {
                    p.child(act("recover-private", "核对原回执", Reconcile, cx))
                });
        } else if !online {
            pane = pane.child(caption("离线或正在核对写入 · 已隐藏工作信息"));
        } else if desk.can_write_work()
            && !entry
                .decisions
                .iter()
                .any(|d| d.state == Delivery::Shared && d.revision == msg.revision)
        {
            pane = pane
                .child(caption(
                    "只共享你另外填写的工作标题，私人选段和草稿留在本机。",
                ))
                .child(
                    row()
                        .gap_2()
                        .child(
                            div().flex_1().child(
                                Input::new(&self.subject)
                                    .aria_label("拟共享工作标题")
                                    .w_full(),
                            ),
                        )
                        .child(act("capture-private", "预览工作收件", Capture, cx)),
                );
        }
        for (i, d) in entry.decisions.iter().enumerate() {
            let verb = match d.state {
                Delivery::Pending => "待核对",
                Delivery::Rejected => "已拒绝",
                Delivery::Shared => "已记工作收件",
                Delivery::Linked => "私人关联",
            };
            let visible = online
                .then(|| desk.view.rows.iter().find(|r| r.item.id == d.work))
                .flatten();
            let target = visible.map_or_else(
                || {
                    if online && d.state == Delivery::Shared {
                        format!("收件回执 · {}", d.work)
                    } else {
                        "当前无可核对的工作".into()
                    }
                },
                |r| format!("{} · {}", crate::reading::plain(&r.item.title), d.work),
            );
            pane = pane
                .child(
                    row()
                        .gap_2()
                        .child(caption(format!("修订 {} · {verb} · {target}", d.revision)))
                        .when(d.state == Delivery::Linked, |r| {
                            r.child(act(("unlink-private", i), "取消关联", Unlink(i), cx))
                        }),
                )
                .child(crate::reading::compact(("private-decision", i), &d.excerpt).flex_none());
        }
        for (i, old) in entry.previous.iter().rev().enumerate() {
            pane = pane
                .child(caption(format!(
                    "原修订 {} · {}",
                    old.revision,
                    crate::reading::plain(&old.subject)
                )))
                .child(crate::reading::body(("private-old", i), &old.body).flex_none());
        }
        pane
    }
    fn content(&self, desk: &Desk, connected: bool, cx: &mut Context<Workbench>) -> Div {
        if matches!(self.confirm, Some(Confirm::Discard)) {
            return section_box().child(title("还有未保存的私人输入")).child(
                row()
                    .gap_2()
                    .child(act("continue-mail", "继续编辑", Intent::Back, cx))
                    .child(act("discard-mail", "放弃并关闭", Discard, cx)),
            );
        }
        match &self.page{
            PageState::Library=>match self.entry(){
                Ok(e)=>self.local_item(e,desk,connected,cx),
                Err(_)=>section_box().child(title("先阅读，再决定留下什么"))
                    .child(div().line_height(px(24.)).child("从当前范围查阅资料，或连接本机的邮件归档。浏览与问答只在本次窗口中使用。"))
                    .child(caption("选中原文并填写自己的标题，才能在本机保留摘录。把标题记入工作收件需要另行确认。")),
            },
            PageState::Connect=>section_box().child(title("连接本机 msgvault"))
                .child(caption("使用只授权一个来源的委托文件。工作台仅读取目录和你打开的纯文本，关闭时释放连接。"))
                .child(caption("请选择本人独有的文件（0600），不要粘贴令牌或邮箱密码。"))
                .child(Input::new(&self.path).aria_label("委托文件路径").w_full())
                .child(row().gap_2().child(act("load-source","打开目录",Browse,cx)).child(act("cancel-source","取消",Library,cx))),
            PageState::Paste(old)=>section_box()
                .child(title(if old.is_some(){"记录更正"}else{"保留一份私人摘录"}))
                .child(caption("粘贴要保留的邮件或聊天选段。请不要放入密码、令牌或不需要的个人信息。"))
                .child(self.box_text()).child(Input::new(&self.subject).aria_label("私人标题").w_full())
                .child(row().gap_2().child(act("save-paste","只存到本机",Keep,cx)).child(act("cancel-paste","取消",Library,cx))),
            PageState::Source(live)=>self.archive(live,desk,cx)
        }
    }
}
fn list_button(open: bool, cx: &mut Context<Workbench>) -> Stateful<Div> {
    pane::toggle("private-list", Role::List, open, "本机摘录")
        .on_click(cx.listener(|app, _, w, cx| app.toggle_private_list(w, cx)))
}
impl Workbench {
    fn toggle_private_list(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let wide = self.viewport_width() >= pane::LIST_SPLIT;
        if let Some(mail) = &mut self.private_mail
            && !mail.blocks_lookup(cx)
        {
            if !wide && mail.editing(cx) {
                mail.notice = "请先处理私人输入或关闭原文，再查看摘录列表。".into();
            } else {
                mail.list_open = Some(!mail.list_open.unwrap_or(wide));
                w.focus(&self.focus, cx);
            }
            cx.notify();
        }
    }

    pub(in crate::desk::ui) fn mail_view(
        &self,
        m: &Mail,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let wide = width >= pane::LIST_SPLIT;
        let list = m.list_open.unwrap_or(wide) && (wide || !m.editing(cx));
        let available = !self.sending && self.offline.is_none() && !self.read_denied;
        let mut paper = row()
            .gap_0()
            .flex_1()
            .items_stretch()
            .bg(rgb(colors().panel));
        if list {
            paper = paper.child(m.sidebar(pane::list_span(width, width, list), cx));
        }
        if !list || wide {
            let mut scroll = pane::scroll("private-document");
            if !m.notice.is_empty() {
                scroll = scroll.child(
                    caption(&m.notice)
                        .line_height(px(21.))
                        .bg(rgb(colors().info_fill))
                        .p_2(),
                );
            }
            if m.busy.is_none() {
                scroll = scroll.child(m.content(&self.shown, available, cx));
            }
            let mut footer = pane::footer();
            if !list {
                footer = footer.child(list_button(false, cx));
            }
            paper = paper.child(
                column()
                    .flex_1()
                    .child(
                        pane::header("私人摘录")
                            .child(
                                caption(format!(
                                    "{} · {}",
                                    self.shown.user_name(),
                                    self.shown.scope_label()
                                ))
                                .min_w_0()
                                .truncate(),
                            )
                            .when_some(self.shown.remote_address(), |r, a| {
                                r.child(caption(format!("工作区在 {a}")).min_w_0().truncate())
                            })
                            .child(act("exit-mail", "关闭  Esc", Close, cx)),
                    )
                    .child(
                        row()
                            .flex_none()
                            .flex_wrap()
                            .p_2()
                            .child(act("private-paste", "粘贴来件", Paste, cx))
                            .child(act("private-native", "范围资料", Native, cx))
                            .child(act("private-mail", "邮件归档", Connect, cx))
                            .child(act("private-export", "导出私人记录", Export, cx)),
                    )
                    .child(scroll)
                    .child(
                        footer.child(
                            caption("记录按设备、账号与范围隔离，未加密。导出文件请自行保管。")
                                .flex_1()
                                .whitespace_normal(),
                        ),
                    ),
            );
        }
        window_content()
            .key_context("DailyPalette")
            .track_focus(&self.focus)
            .on_action(cx.listener(|app, _: &ToggleList, w, cx| app.toggle_private_list(w, cx)))
            .on_action(cx.listener(|_, _: &SwitchRail, _, cx| cx.stop_propagation()))
            .capture_action(cx.listener(move |app, _: &Dismiss, w, cx| {
                if app.private_mail.as_ref().is_some_and(|m| m.composing(cx)) {
                    cx.propagate();
                } else if list && !wide {
                    app.toggle_private_list(w, cx)
                } else {
                    cx.stop_propagation();
                    app.mail_intent(Close, w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &Exit, w, cx| {
                if app.can_close(w, cx) {
                    w.remove_window()
                }
            }))
            .child(paper)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_reader_keeps_original_indices_and_bounds_both_modes() {
        let text = "\n**标题**\r\n\r\n`/done`\n";
        let (visible, more) = source_rows(text);
        assert_eq!(visible, [(1, "**标题**"), (3, "`/done`")]);
        assert!(!more);
        let full = format!("{}\n越界一行", "内容\n\n".repeat(512));
        let (visible, more) = source_rows(&full);
        assert_eq!(visible.len(), 512);
        assert_eq!(visible.last(), Some(&(1022, "内容")));
        assert!(more);
        let bounded = source_text(&full, &visible, more);
        assert_eq!(
            bounded.lines().filter(|s| !s.trim().is_empty()).count(),
            512
        );
        assert!(!bounded.contains("越界"));
        let (rows, more) = source_rows(text);
        assert_eq!(source_text(text, &rows, more), text);
    }
}
