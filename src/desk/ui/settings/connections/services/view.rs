use super::*;

impl Workbench {
    pub(in super::super) fn test_button(
        &self,
        form: &Connection,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let label = if form.lookup.is_some() {
            "检测中…"
        } else if form.local_probe() {
            "测试连接"
        } else {
            "核对配置"
        };
        let hint = if form.local_probe() {
            "读取本机服务的 /models 列表，不发送提问或密钥"
        } else {
            "检查原程序配置是否可用，不访问远程服务"
        };
        control("test-service")
            .child(icon(Icon::Activity, colors().muted))
            .child(label)
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx))
            .on_click(cx.listener(|app, _, w, cx| app.test_connection(w, cx)))
    }

    pub(in super::super) fn local_fields(
        &self,
        form: &Connection,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let protocol = if form.provider.name == "codex" {
            "Responses"
        } else {
            "Chat Completions"
        };
        let editor = &form.editor;
        let unbound = editor.original.as_ref().is_some_and(|s| s.model.is_empty());
        let shared = !form.peers().is_empty();
        let selected = editor.original.as_ref().map(|s| s.id);
        let editing = selected.is_none() || editor.editing;
        let mut card = column().flex_none().gap_2();
        let mut heading = row().child(
            section(if selected.is_none() {
                "新服务"
            } else {
                "服务"
            })
            .flex_1(),
        );
        if selected.is_some() {
            if !unbound && !editing {
                heading = heading.child(
                    control("edit-service")
                        .child(icon(Icon::Edit, colors().muted))
                        .child("编辑")
                        .on_click(cx.listener(|app, _, w, cx| {
                            if let Some(f) = app.connection_mut() {
                                f.editor.editing = true;
                                f.editor.name.update(cx, |s, cx| s.focus(w, cx));
                                cx.notify();
                            }
                        })),
                );
            }
            heading = heading.child(
                control("add-service")
                    .child(icon(Icon::Plus, colors().muted))
                    .child("新增")
                    .on_click(cx.listener(|app, _, w, cx| app.switch_service(None, w, cx))),
            );
        }
        card = card.child(heading);
        if !form.provider.services.is_empty() {
            let mut list = column()
                .id("service-list")
                .flex_none()
                .max_h(px(156.))
                .overflow_y_scroll();
            let multiple = form.provider.services.len() > 1 || selected.is_none();
            for (index, service) in form.provider.services.iter().enumerate() {
                let chosen = Some(service.id) == selected;
                if !multiple && editing {
                    continue;
                }
                let next = service.clone();
                let hint = format!("{}\n{}", service.name, service.endpoint);
                let text = column()
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .line_height(px(22.))
                            .truncate()
                            .child(service.name.clone()),
                    )
                    .child(
                        caption(service.endpoint.clone())
                            .line_height(px(18.))
                            .truncate(),
                    );
                if multiple {
                    list = list.child(
                        control(("open-service", index))
                            .justify_start()
                            .h(px(52.))
                            .aria_label(hint.clone())
                            .aria_selected(chosen)
                            .text_color(rgb(if chosen {
                                colors().text
                            } else {
                                colors().subtle
                            }))
                            .when(chosen, |s| s.bg(rgb(colors().hover)))
                            .child(text)
                            .children(chosen.then(|| icon(Icon::Check, colors().text)))
                            .children((!chosen && service.default).then(|| caption("默认")))
                            .tooltip(move |w, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(hint.clone())
                                    .build(w, cx)
                            })
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if !chosen {
                                    app.switch_service(Some(next.clone()), w, cx);
                                }
                            })),
                    );
                } else {
                    card = card.child(
                        row()
                            .flex_none()
                            .child(icon(Icon::Link, colors().muted).mr_1())
                            .child(text)
                            .child(self.test_button(form, cx)),
                    );
                }
            }
            if multiple {
                card = card.child(list);
            }
        }
        let input = |entry: &Entity<InputState>, label: &'static str, tab| {
            Input::new(entry)
                .aria_label(label)
                .tab_index(tab)
                .w_full()
                .h(px(36.))
                .bg(rgb(colors().field))
        };
        if editing {
            card = card
                .child(caption("服务名称"))
                .child(input(&editor.name, "服务名称", 0))
                .child(caption("服务地址").mt_1())
                .child(
                    row()
                        .flex_none()
                        .child(div().min_w_0().flex_1().child(input(
                            &editor.endpoint,
                            "服务地址",
                            1,
                        )))
                        .child(self.test_button(form, cx)),
                );
        }
        let mut details = row().min_w_0().flex_none();
        if shared {
            let people = form
                .peers()
                .iter()
                .map(|p| agent_label(p))
                .collect::<Vec<_>>()
                .join("、");
            details = details.child(
                caption(if unbound {
                    format!("{people} 在用 · 可单独选模型")
                } else {
                    format!("与 {people} 共用 · 模型分别保存")
                })
                .flex_1()
                .min_w_0()
                .whitespace_normal()
                .line_height(px(20.)),
            );
        } else {
            details = details.child(div().flex_1());
        }
        if !editing && form.provider.services.len() > 1 {
            details = details.child(self.test_button(form, cx));
        }
        if shared || (!editing && form.provider.services.len() > 1) {
            card = card.child(details);
        }
        let value = editor.model.read(cx).value();
        let choice = form.choices.iter().position(|id| id == value.as_str());
        let manual =
            editor.manual || form.choices.is_empty() || (choice.is_none() && !value.is_empty());
        let mut model = row()
            .flex_none()
            .mt(px(if width > 390. { 20. } else { 12. }))
            .child(section("模型"))
            .child(caption(protocol).flex_1().min_w_0().truncate());
        if !manual {
            model = model.child(control("manual-id").child("手动输入").on_click(cx.listener(
                |app, _, w, cx| {
                    if let Some(f) = app.connection_mut() {
                        f.editor.manual = true;
                        f.editor.model.update(cx, |s, cx| {
                            s.focus(w, cx);
                            s.select_all(w, cx);
                        });
                        cx.notify();
                    }
                },
            )));
        }
        card = card.child(model);
        if manual {
            card = card.child(input(&editor.model, "模型 ID", 2));
        }
        if !form.choices.is_empty() {
            card = card.child(self.model_list(&form.choices, choice, false, form, cx));
        }
        if form
            .editor
            .original
            .as_ref()
            .is_some_and(|saved| saved.endpoint != editor.values(cx).1)
        {
            card = card.child(
                caption("改址会断开旧会话，并取消其他程序对此服务的默认选择。")
                    .text_color(rgb(colors().amber)),
            );
        }
        if !editing && !editor.dirty(cx) {
            return card;
        }
        let mut actions = row().flex_none().flex_wrap().gap_1();
        if selected.is_some() && !unbound {
            if editing {
                actions = actions.child(
                    control("delete-service")
                        .text_color(rgb(colors().red))
                        .child(if shared {
                            "解除绑定"
                        } else {
                            "删除服务"
                        })
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(form) = app.connection_mut() {
                                form.reset_status();
                                form.editor.confirmation = Some(Confirmation::Delete);
                                cx.notify();
                            }
                        })),
                );
            }
            actions = actions.child(div().flex_1()).child(
                control("cancel-edit")
                    .child(if editor.dirty(cx) {
                        "撤销更改"
                    } else {
                        "完成编辑"
                    })
                    .on_click(cx.listener(|app, _, w, cx| {
                        if let Some(form) = app.connection_mut() {
                            let old = form.editor.original.clone();
                            if form.editor.dirty(cx) {
                                form.editor.confirmation = Some(Confirmation::Restore);
                            } else {
                                form.load(old, w, cx);
                            }
                            cx.notify();
                        }
                    })),
            );
        } else {
            actions = actions.child(div().flex_1());
        }
        if form.lookup.is_none() && (editor.dirty(cx) || selected.is_none()) {
            actions = actions.child(
                outline("save-service")
                    .child(if unbound {
                        "绑定服务"
                    } else if selected.is_some() {
                        "保存修改"
                    } else {
                        "保存服务"
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.save_local_service(false, w, cx))),
            );
        }
        card.child(actions)
    }

    pub(in super::super) fn connection_footer(
        &self,
        form: &Connection,
        short: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut footer = column()
            .flex_none()
            .py(px(if short { 8. } else { 16. }))
            .gap_2();
        if let Some(confirm) = &form.editor.confirmation {
            let (question, action) = match confirm {
                Confirmation::Shared
                    if form
                        .editor
                        .original
                        .as_ref()
                        .is_some_and(|old| old.endpoint != form.editor.values(cx).1) =>
                {
                    (
                        "所有绑定都会改用新地址。旧会话需重选，其他程序需重设默认。",
                        "确认改址",
                    )
                }
                Confirmation::Shared => (
                    "所有绑定都将显示新名称。地址和其他程序的模型保持不变。",
                    "确认改名",
                ),
                Confirmation::Delete if !form.peers().is_empty() => {
                    ("仅解除当前程序的绑定，其他程序可继续使用。", "确认解除")
                }
                Confirmation::Delete => (
                    "这是最后一个绑定。删除本机服务后，使用它的会话需重新选择。",
                    "确认删除",
                ),
                Confirmation::Replace(_) => ("切换服务会丢弃尚未保存的修改。", "放弃修改"),
                Confirmation::Restore => ("撤销此次编辑，恢复之前保存的服务和模型。", "确认撤销"),
            };
            return footer.child(caption(question).line_height(px(21.))).child(
                row()
                    .justify_end()
                    .child(outline("keep-service").child("取消").on_click(cx.listener(
                        |app, _, _, cx| {
                            if let Some(form) = app.connection_mut() {
                                form.editor.confirmation = None;
                                cx.notify();
                            }
                        },
                    )))
                    .child(
                        button("confirm-service", action)
                            .text_color(rgb(colors().red))
                            .on_click(
                                cx.listener(|app, _, w, cx| app.confirm_service_action(w, cx)),
                            ),
                    ),
            );
        }
        let ready = !self.sending && self.offline.is_none() && form.selection(cx).is_some();
        let saved = form.personal || (form.editor.original.is_some() && !form.editor.dirty(cx));
        let (text, ink) = if let Some(message) = &form.problem {
            (message.as_str(), colors().red)
        } else if let Some(status) = &form.status {
            (status.as_str(), colors().info)
        } else if form.lookup.is_some() {
            ("正在读取模型信息…", colors().muted)
        } else if ready && !saved {
            ("可仅用于当前会话，保存服务后可设为默认。", colors().muted)
        } else if ready {
            (
                "默认设置仅在当前工作区对你生效。切换不会发送草稿。",
                colors().muted,
            )
        } else {
            ("", colors().muted)
        };
        let mut actions = row().flex_wrap().gap_1();
        if ready && saved {
            actions = actions.child(
                control("default-connection")
                    .children(form.is_default().then(|| icon(Icon::Check, colors().muted)))
                    .child(if form.is_default() {
                        "取消默认"
                    } else {
                        "设为默认"
                    })
                    .on_click(cx.listener(|app, _, _, cx| app.toggle_default_connection(cx))),
            );
        }
        actions = actions.child(div().flex_1());
        if ready {
            actions = actions.child(
                primary_button(
                    "model-use",
                    format!("使用 {}", agent_label(form.provider.name)),
                )
                .h(px(36.))
                .on_click(cx.listener(|app, _, w, cx| app.use_model(w, cx))),
            );
        }
        if ready {
            footer = footer.child(actions);
        }
        if !text.is_empty() {
            footer = footer.child(caption(text).line_height(px(21.)).text_color(rgb(ink)));
        }
        footer
    }
}
