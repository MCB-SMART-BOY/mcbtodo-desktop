//! Compact, in-place waiting list. A separate editor prevents the current draft
//! from becoming a different queued question when a turn completes.
use super::*;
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
        let field = cx.new(|cx| {
            let mut f = TextareaState::new(w, cx)
                .auto_grow(1, 4)
                .submit_on_enter(false);
            f.set_value(text.as_str().to_owned(), w, cx);
            f.set_selected_range(text.len()..text.len(), cx);
            f.focus(w, cx);
            f
        });
        self.writing_mut().edit = Some(Edit {
            id,
            field,
            discard: false,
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
        } else if !e.discard && t.waiting.find(id).is_some_and(|row| row.text != text) {
            e.discard = true;
            cx.notify();
            return;
        }
        t.edit = None;
        t.expanded = false;
        self.input.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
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
        if entry.stage
            != if checked {
                Stage::Check
            } else {
                Stage::Waiting
            }
        {
            return;
        }
        let original = self.input.read(cx).value();
        if original.trim_start().starts_with('/')
            || self.chat_share.is_some()
            || !self.materials.is_empty()
        {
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
                        .child(if edit.discard {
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
                    .on_click(cx.listener(move |app, _, w, cx| {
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
                    Textarea::new(&edit.field)
                        .aria_label("编辑待发消息")
                        .appearance(false)
                        .min_h(px(44.))
                        .max_h(px(86.))
                        .w_full(),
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
        let check = first.stage == Stage::Check;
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
                    .child(caption(format!("待手动发送 {count}")).text_color(rgb(colors().accent)))
                    .child(
                        caption(if t.expanded {
                            "收起列表".into()
                        } else if check {
                            "本轮结果需核对".into()
                        } else {
                            first.text.clone()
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
                let check = r.stage == Stage::Check;
                let mut line = row().min_w_0().gap_1().flex_none().h(px(height)).child(
                    control(format!("pending-{id}"))
                        .h_full()
                        .flex_1()
                        .min_w_0()
                        .justify_start()
                        .child(caption(if check {
                            "需核对"
                        } else if first.id == id {
                            "下一条"
                        } else {
                            "编辑"
                        }))
                        .child(caption(r.text.clone()).flex_1().min_w_0().truncate())
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.edit_waiting(key, id, w, cx)),
                        ),
                );
                if !check && first.id != id {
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
                            .child(if check {
                                "已核对，移回草稿"
                            } else {
                                "撤回"
                            })
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.withdraw(key, id, check, w, cx)
                            })),
                    ),
                );
            }
            panel = panel.child(list);
        }
        Some(panel)
    }
}
