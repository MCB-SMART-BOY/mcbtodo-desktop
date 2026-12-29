//! Compact, in-place waiting list. A separate editor prevents the current draft
//! from becoming a different queued question when a turn completes.
use super::*;
use crate::desk::ui::materials::Recipient;
use queue::Stage;
use state::{Edit, Key};

impl Workbench {
    fn edit_waiting(&mut self, key: Key, id: u64, w: &mut Window, cx: &mut Context<Self>) {
        if key != Key::of(&self.shown) || !self.can_take_input(cx) {
            return;
        }
        let Some(thread) = self.writing() else { return };
        if thread.edit.is_some() {
            return;
        }
        let Some(entry) = thread.waiting.find(id) else {
            return;
        };
        if entry.stage != Stage::Waiting {
            return;
        }
        let text = entry.text.clone();
        self.disarm_continuation();
        let field = cx.new(|cx| {
            let mut f = TextareaState::new(w, cx)
                .auto_grow(1, 4)
                .submit_on_enter(false);
            f.set_value(text.as_str().to_owned(), w, cx);
            f.set_selected_range(text.len()..text.len(), cx);
            f.focus(w, cx);
            f
        });
        // Repaint the live projection even when this separate editor crosses
        // the empty / nonempty boundary. It must never drive draft history.
        cx.subscribe(&field, move |app, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && key == Key::of(&app.shown)
                && let Some(edit) = app.writing_mut().edit.as_mut()
                && edit.field == field
            {
                edit.discard = None;
                cx.notify();
            }
        })
        .detach();
        self.writing_mut().edit = Some(Edit {
            id,
            field,
            markdown: Default::default(),
            discard: None,
        });
        cx.notify();
    }

    fn finish_edit(
        &mut self,
        key: Key,
        id: u64,
        save: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key != Key::of(&self.shown) || !self.can_take_input(cx) {
            return;
        }
        let t = self.writing_mut();
        let Some(e) = t.edit.as_mut().filter(|e| e.id == id) else {
            return;
        };
        if e.field.read(cx).is_composing() {
            return;
        }
        let text = e.field.read(cx).value().to_string();
        if save {
            if let Err(reason) = t.waiting.save(id, text) {
                self.error = Some(reason.into());
                cx.notify();
                return;
            }
        } else if e.discard.as_ref() != Some(&text)
            && t.waiting.find(id).is_some_and(|row| row.text != text)
        {
            e.discard = Some(text);
            cx.notify();
            return;
        }
        t.edit = None;
        t.expanded = false;
        self.input.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }

    fn must_check_receipt(&self) -> bool {
        self.sending
            || self.live.is_some()
            || self.queued.is_some()
            || self.shown.confirm
            || self.shown.write_status() != WriteStatus::Ready
            || self
                .last_turn
                .as_ref()
                .is_some_and(TurnReceipt::needs_check)
    }

    fn withdraw(
        &mut self,
        key: Key,
        id: u64,
        checked: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if key != Key::of(&self.shown) || !self.can_take_input(cx) {
            return;
        }
        let Some(thread) = self.writing() else { return };
        let Some(entry) = thread.waiting.find(id) else {
            return;
        };
        if !matches!(
            (checked, entry.stage),
            (true, Stage::Check(_)) | (false, Stage::Waiting)
        ) {
            return;
        }
        if self.shown.agent_approval().is_some() || (checked && self.must_check_receipt()) {
            self.error = Some("请先在会话中核对执行结果和审批，再移回草稿。".into());
            cx.notify();
            return;
        }
        if !checked && entry.route.recipient != Recipient::current(&self.shown) {
            self.error = Some("接收方已变化，请打开这条消息核对后再撤回。".into());
            self.edit_waiting(key, id, w, cx);
            cx.notify();
            return;
        }
        let original = self.input.read(cx).value();
        if original.trim_start().starts_with('/') || !self.unadorned() {
            self.error = Some("请先整理当前命令或附件，再把待发内容移回草稿。".into());
            cx.notify();
            return;
        }
        let mut restored = entry.text.clone();
        if let Some(edit) = &thread.edit {
            if edit.id != id || edit.field.read(cx).is_composing() {
                return;
            }
            let edited = edit.field.read(cx).value();
            if !edited.trim().is_empty() {
                if let Err(reason) = queue::ordinary(&edited) {
                    self.error = Some(reason.into());
                    cx.notify();
                    return;
                }
                restored = edited.to_string();
            }
        }
        if self.writing_mut().waiting.take(id, checked).is_none() {
            return;
        }
        self.writing_mut().edit = None;
        self.writing_mut().expanded = false;
        let end = original.len();
        if end > 0 && !original.ends_with('\n') {
            restored.insert(0, '\n');
        }
        self.input.update(cx, |s, cx| {
            s.set_selected_range(end..end, cx);
            s.insert(restored, w, cx);
            s.focus(w, cx);
        });
        self.chat_panels.cancel_timing();
        self.notice = Some("已移回草稿，请核对接收方及全文。".into());
        cx.notify();
    }

    fn waiting_editor(&self, key: Key, edit: &Edit, cx: &mut Context<Self>) -> Option<Div> {
        let id = edit.id;
        let entry = self.writing()?.waiting.find(id)?;
        let old = &entry.route.label;
        let current = self.route_label();
        let shown_route = Recipient::current(&self.shown);
        let ready = self.safe_for_entry(&entry.route, cx);
        let info = if ready {
            format!("发给 {current}")
        } else if self.sending {
            format!("原接收方 · {old}　等本轮结束后再发送")
        } else {
            format!("原接收方 · {old}　当前 · {current}")
        };
        let mut actions =
            row()
                .gap_1()
                .flex_wrap()
                .child(
                    control("waiting-cancel")
                        .child(if edit.discard.is_some() {
                            "放弃修改"
                        } else {
                            "取消"
                        })
                        .on_click(
                            cx.listener(move |app, _, w, cx| {
                                app.finish_edit(key, id, false, w, cx)
                            }),
                        ),
                )
                .child(control("waiting-return").child("撤回").on_click(
                    cx.listener(move |app, _, w, cx| app.withdraw(key, id, false, w, cx)),
                ))
                .child(control("waiting-save").child("保存").on_click(
                    cx.listener(move |app, _, w, cx| app.finish_edit(key, id, true, w, cx)),
                ));
        if !self.sending {
            actions = actions.child(
                outline("waiting-submit")
                    .text_color(rgb(if ready {
                        colors().accent
                    } else {
                        colors().amber
                    }))
                    .child(if ready {
                        "发送这条"
                    } else {
                        "核对新接收方"
                    })
                    .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                        if ev.click_count() != 1
                            || shown_route != Recipient::current(&app.shown)
                            || app
                                .writing()
                                .and_then(|t| t.edit.as_ref())
                                .is_none_or(|e| e.id != id || e.field.read(cx).is_composing())
                        {
                            return;
                        }
                        if !ready {
                            app.review_route(key, id, cx);
                        } else if let Some(edit) = app
                            .writing()
                            .and_then(|t| t.edit.as_ref())
                            .filter(|e| e.id == id)
                        {
                            let text = edit.field.read(cx).value().to_string();
                            app.send_entry(key, id, text, w, cx);
                        }
                    })),
            );
        }
        Some(
            column()
                .min_w_0()
                .gap_1()
                .p_2()
                .rounded_md()
                .bg(rgb(colors().panel))
                .child(caption(info).min_w_0().whitespace_normal())
                .child(
                    self.message_editor(
                        Some(edit),
                        Textarea::new(&edit.field)
                            .aria_label("编辑待发消息")
                            .appearance(false)
                            .min_h(px(44.))
                            .max_h(px(86.))
                            .w_full(),
                        cx,
                    ),
                )
                .child(actions.justify_end()),
        )
    }

    pub(super) fn waiting_strip(&self, short: bool, cx: &mut Context<Self>) -> Option<Div> {
        if self.read_denied {
            return None;
        }
        let t = self.writing()?;
        let key = Key::of(&self.shown);
        let mut entries = t
            .waiting
            .rows
            .iter()
            .filter(|r| !matches!(r.stage, Stage::Accepted(_)));
        let first = entries.next()?;
        let count = entries.count() + 1;
        let height = if short { 44. } else { 32. };
        let mut panel = column().min_w_0().flex_none().gap_1().text_size(px(12.));
        if self.shown.agent_approval().is_some() {
            // Reserve the available height and keyboard focus for the approval.
            return Some(panel.child(caption(format!(
                "待手动发送 {count} 条 · 完成本轮确认后可编辑"
            ))));
        }
        if let Some(edit) = &t.edit {
            return self.waiting_editor(key, edit, cx);
        }
        let id = first.id;
        let check = matches!(first.stage, Stage::Check(_));
        let armed = t.waiting.armed().is_some_and(|(_, entry)| entry == id);
        let follow = self
            .live
            .as_ref()
            .filter(|live| !live.stopping && !live.quit_when_done)
            .filter(|_| {
                !t.expanded
                    && !check
                    && first.route.seal.is_some()
                    && first.route.recipient == Recipient::current(&self.shown)
            })
            .map(|live| live.id);
        let header = row()
            .min_w_0()
            .h(px(height))
            .gap_1()
            .child(
                control("waiting-open")
                    .flex_1()
                    .min_w_0()
                    .justify_start()
                    .h_full()
                    .child(
                        caption(if check {
                            format!("待核对 · 共 {count} 条")
                        } else if armed {
                            "结束后发 1 条".to_owned()
                        } else {
                            format!("待手动发送 {count}")
                        })
                        .text_color(rgb(if check {
                            colors().amber
                        } else {
                            colors().accent
                        })),
                    )
                    .child(
                        caption(if t.expanded {
                            "收起列表".into()
                        } else if check {
                            "本轮结果需核对".into()
                        } else {
                            crate::reading::preview(&first.text)
                        })
                        .truncate()
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(icon(Icon::Down, colors().muted))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if key != Key::of(&app.shown) {
                            return;
                        }
                        if count == 1 && !check {
                            app.edit_waiting(key, id, w, cx);
                        } else {
                            let t = app.writing_mut();
                            t.expanded = !t.expanded;
                            cx.notify();
                        }
                    })),
            )
            .children(follow.map(|turn| {
                let label = if armed {
                    "改为手动"
                } else {
                    "结束后发"
                };
                let hint = if armed {
                    "取消本次续发，消息保留在列表"
                } else {
                    "仅本轮正常结束时发送下一条。切换会话或编辑会取消续发。"
                };
                control("waiting-follow")
                    .h_full()
                    .child(label)
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, _, cx| {
                        if ev.click_count() != 1
                            || key != Key::of(&app.shown)
                            || app.running_turn() != Some(turn)
                            || !app.can_take_input(cx)
                        {
                            return;
                        }
                        if armed {
                            app.disarm_continuation();
                        } else if app.plain_question(cx)
                            && app.shown.agent_approval().is_none()
                            && app.writing().is_some_and(|t| {
                                t.edit.is_none()
                                    && t.waiting.find(id).is_some_and(|e| {
                                        e.route.seal.is_some()
                                            && e.route.recipient == Recipient::current(&app.shown)
                                    })
                            })
                        {
                            if !app.writing_mut().waiting.arm(id, turn) {
                                return;
                            }
                        } else {
                            app.notice = Some("当前接收方、附件或队列已变化，请手动发送。".into());
                        }
                        cx.notify();
                    }))
            }))
            .children((!check && !t.expanded).then(|| {
                control("waiting-undo")
                    .h_full()
                    .child("撤回")
                    .on_click(cx.listener(move |app, _, w, cx| app.withdraw(key, id, false, w, cx)))
            }));
        panel = panel.child(header);
        if t.expanded {
            let mut list = column()
                .id("pending-list")
                .max_h(px(if short { 112. } else { 156. }))
                .overflow_y_scroll();
            for r in &t.waiting.rows {
                if matches!(r.stage, Stage::Accepted(_)) {
                    continue;
                }
                let id = r.id;
                if matches!(r.stage, Stage::Check(_)) {
                    let mut details = column()
                        .flex_none()
                        .min_w_0()
                        .gap_1()
                        .p_1()
                        .child(
                            caption(format!(
                                "上次发给 {} · 请核对结果，勿重复发送",
                                r.route.label
                            ))
                            .text_color(rgb(colors().amber)),
                        )
                        .child(div().whitespace_normal().child(r.text.clone()));
                    if self.must_check_receipt() {
                        details = details.child(caption("先核对本轮结果和共享记录。"));
                    } else {
                        details = details.child(
                            control(format!("checked-{id}"))
                                .child("已核对，仅移回草稿")
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    app.withdraw(key, id, true, w, cx)
                                })),
                        );
                    }
                    list = list.child(details);
                    continue;
                }
                let mut line = row().min_w_0().gap_1().flex_none().h(px(height)).child(
                    control(format!("pending-{id}"))
                        .h_full()
                        .flex_1()
                        .min_w_0()
                        .justify_start()
                        .child(caption(if first.id == id {
                            "下一条"
                        } else {
                            "编辑"
                        }))
                        .child(
                            caption(crate::reading::preview(&r.text))
                                .flex_1()
                                .min_w_0()
                                .truncate(),
                        )
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.edit_waiting(key, id, w, cx)),
                        ),
                );
                if first.id != id {
                    line = line.child(
                        control(format!("priority-{id}"))
                            .h_full()
                            .child("排到最前")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                if key == Key::of(&app.shown) {
                                    app.writing_mut().waiting.first(id);
                                    cx.notify();
                                }
                            })),
                    );
                }
                list = list.child(
                    line.child(
                        control(format!("withdraw-{id}"))
                            .h_full()
                            .child("撤回")
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.withdraw(key, id, false, w, cx)
                            })),
                    ),
                );
            }
            panel = panel.child(list);
        }
        Some(panel)
    }
}
