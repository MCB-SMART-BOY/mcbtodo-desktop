use super::*;

fn bar() -> Div {
    row()
        .px_4()
        .py_2()
        .flex_wrap()
        .flex_none()
        .border_b_1()
        .border_color(rgb(colors().border))
}

fn plain(text: &str) -> Div {
    // Display untrusted resources and model output as text.
    div()
        .w_full()
        .flex_none()
        .text_size(px(15.))
        .line_height(px(26.))
        .child(text.to_owned())
}

impl Workbench {
    fn source_button(
        &self,
        key: &'static str,
        label: &'static str,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ticket = self.room.sources.request;
        action_button(key, label, primary)
            .aria_label(label)
            .on_click(cx.listener(move |app, _, w, cx| {
                if ticket == app.room.sources.request {
                    app.source_key(key, w, cx);
                }
            }))
    }

    pub(in crate::desk::ui::scopes) fn source_view(
        &self,
        env: &Environment,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let state = &self.room.sources;
        let mut pane = column().flex_1().bg(rgb(colors().panel));
        if self.source_access().is_none() || self.source_access() != state.access {
            return pane.child(caption("连接后可重新核对来源。").p_5());
        }
        if let Some(message) = &state.notice {
            pane = pane.child(bar().child(caption(message).text_color(rgb(colors().amber))));
        }
        if let Screen::Busy(label) = state.screen {
            return pane.child(bar().child(caption(label)).child(self.source_button(
                "back",
                "返回  Esc",
                false,
                cx,
            )));
        }
        if matches!(state.screen, Screen::List) && !state.saved {
            let mut sources = row()
                .id("vault-providers")
                .overflow_x_scroll()
                .flex_1()
                .min_w_0();
            for (i, provider) in state.providers.iter().enumerate() {
                let ticket = state.request;
                let name = provider.name();
                let active = i == state.active;
                sources = sources.child(
                    row()
                        .id(("source-provider", i))
                        .h(px(34.))
                        .px_3()
                        .flex_none()
                        .rounded_md()
                        .cursor_pointer()
                        .aria_label(name.to_owned())
                        .bg(rgb(if active {
                            colors().select
                        } else {
                            colors().panel
                        }))
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(icon(
                            if active { Icon::Check } else { Icon::Layers },
                            if active {
                                colors().accent
                            } else {
                                colors().muted
                            },
                        ))
                        .child(div().max_w(px(200.)).truncate().child(name.to_owned()))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app.room.sources.request == ticket {
                                app.select_provider(i, cx);
                            }
                        })),
                );
            }
            let mut header = bar().child(sources);
            if state.providers.len() > 1 && width >= 700. {
                header = header.child(caption("H / L 切换"));
            }
            pane = pane.child(header.child(self.source_button("r", "刷新  R", false, cx)));
        }
        match &state.screen {
            Screen::List | Screen::Replace => pane.child(self.source_list(env, width, cx)),
            _ => pane.child(self.source_details(env, width, cx)),
        }
    }

    fn source_list(&self, env: &Environment, width: f32, cx: &mut Context<Self>) -> Div {
        let state = &self.room.sources;
        let replacing = matches!(state.screen, Screen::Replace);
        let links = state.links();
        let mut toolbar = bar();
        if replacing {
            toolbar = toolbar
                .child(self.source_button("back", "返回  Esc", false, cx))
                .child(caption("选择要替换的引用，原关联对象不变。"));
        } else {
            let count = saved(env, self.shown.scope).count();
            toolbar = toolbar
                .child(
                    title(if links {
                        format!("当前范围的引用 · {count}")
                    } else {
                        format!("来源资料 · {}", state.rows.len())
                    })
                    .text_size(px(14.)),
                )
                .child(self.source_button(
                    "t",
                    if links {
                        "看资料  T"
                    } else {
                        "已关联  T"
                    },
                    false,
                    cx,
                ));
            if width > 680. && (links || state.readable) {
                toolbar = toolbar
                    .child(div().flex_1())
                    .child(caption("↑ ↓ 选择    ↵ 打开"));
            }
        }
        let mut list = column()
            .flex_1()
            .w_full()
            .id("source-rows")
            .overflow_y_scroll()
            .track_scroll(&state.scroll);
        if links {
            for (index, relation) in saved(env, self.shown.scope).enumerate() {
                let target = relation.target.to_string();
                let mode = if relation.binding.as_ref().is_some_and(|b| b.pin.is_some()) {
                    "固定版本"
                } else {
                    "跟随来源"
                };
                let visibility = if !env.editable {
                    "获准查看"
                } else if shared(env, relation) {
                    "范围内共享"
                } else {
                    "管理者可见"
                };
                let source = relation
                    .binding
                    .as_ref()
                    .and_then(|b| {
                        route(
                            state.providers.iter().map(Provider::expected_vault),
                            state.active,
                            b.vault,
                        )
                        .ok()
                    })
                    .map_or("待选择连接", |i| state.providers[i].name());
                list = list.child(self.source_row(
                    index,
                    origin_name(env, relation.source),
                    format!(
                        "{source}  ·  {visibility}  ·  {mode}  ·  {}  ·  {}",
                        &target[..8],
                        if replacing {
                            "选择替换"
                        } else {
                            "重新核对"
                        }
                    ),
                    cx,
                ));
            }
            if saved(env, self.shown.scope).next().is_none() {
                list = list.child(caption("当前范围没有可见的跨库引用。").p_5());
            }
        } else {
            for (i, resource) in state.rows.iter().enumerate() {
                list = list.child(self.source_row(
                    i,
                    resource.label.clone(),
                    resource.media.clone(),
                    cx,
                ));
            }
            if state.rows.is_empty() && state.notice.is_none() {
                list = list.child(caption("当前来源没有可显示的资料。").p_5());
            }
        }
        let mut footer = bar().border_t_1();
        if links {
            if !replacing
                && env.editable
                && self.can_write()
                && let Some(relation) = saved(env, self.shown.scope).nth(state.index)
            {
                if shared(env, relation) {
                    footer = footer.child(self.source_button("g", "停止共享  G", false, cx));
                } else {
                    footer = footer
                        .child(self.source_button("g", "共享引用  G", false, cx))
                        .child(self.source_button("x", "解除引用  X", false, cx));
                }
            }
            footer = footer.child(caption("按引用所属库核对，读取内容需单独授权。"));
        } else {
            if state.page.offset() > 0 {
                footer = footer.child(self.source_button("p", "上一页  P", false, cx));
            }
            if state.next.is_some() {
                footer = footer.child(self.source_button("n", "下一页  N", false, cx));
            }
            if state.omitted > 0 {
                footer = footer.child(caption(format!("另有 {} 条未列出", state.omitted)));
            }
            if !state.readable && !state.rows.is_empty() {
                footer = footer.child(caption("此来源仅允许查看目录。"));
            } else if state.providers.len() <= 1 {
                footer = footer.child(caption("可在本机为当前账号配置其他来源。"));
            } else {
                footer = footer.child(caption("按需读取正文，提问前可预览。"));
            }
        }
        column().flex_1().child(toolbar).child(list).child(footer)
    }

    fn source_row(
        &self,
        index: usize,
        label: String,
        detail: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let state = &self.room.sources;
        let ticket = state.request;
        let selected = index == state.index;
        let links = state.links();
        let label = if label.trim().is_empty() {
            "无标题".to_owned()
        } else {
            label
        };
        work_line(("source-entry", index), selected)
            .h(px(64.))
            .aria_label(label.clone())
            .child(icon(
                if links { Icon::Graph } else { Icon::Book },
                if selected {
                    colors().accent
                } else {
                    colors().muted
                },
            ))
            .child(
                column()
                    .flex_1()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(label),
                    )
                    .child(caption(detail).truncate()),
            )
            .child(icon(Icon::Right, colors().muted))
            .on_click(cx.listener(move |app, _, w, cx| {
                let state = &mut app.room.sources;
                if state.request == ticket
                    && state.links() == links
                    && matches!(state.screen, Screen::List | Screen::Replace)
                {
                    state.index = index;
                    app.source_key("enter", w, cx);
                }
            }))
    }

    fn source_details(&self, env: &Environment, width: f32, cx: &mut Context<Self>) -> Div {
        let state = &self.room.sources;
        let mut tools = bar().child(self.source_button("back", "返回  Esc", false, cx));
        let mut body = column()
            .id("source-text")
            .overflow_y_scroll()
            .track_scroll(&state.scroll)
            .w_full()
            .flex_1()
            .px(px(page_inset(width)))
            .pt_5()
            .pb_8()
            .gap_3();
        let reading = state.reading.as_ref();
        if let Some(source) = state.providers.get(state.active) {
            body = body.child(caption(source.name()).flex_none());
        }
        if let Some(item) = reading {
            body = body.child(
                note_title(width)
                    .flex_none()
                    .child(item.resource.label.clone()),
            );
        }
        match &state.screen {
            Screen::Read => {
                if state.can_ask() {
                    if self.shown.agent_project().is_some() {
                        body = body.child(caption("资料提问需使用受限连接。回到会话，点项目路径，再点「改用受限连接…」。").flex_none());
                    } else if self.shown.agent_name() == "local" {
                        body = body.child(caption("在会话页选择受限连接后可以提问。").flex_none());
                    } else {
                        tools = tools.child(self.source_button("q", "提问  Q", true, cx));
                    }
                }
                if self.can_write() && env.editable && state.can_cite() {
                    tools = tools.child(self.source_button("s", "关联范围  S", false, cx));
                    if let Some(work) = self.selected().filter(|r| {
                        env.items
                            .iter()
                            .any(|i| i.id == r.item.id && i.home == self.shown.scope && !i.inbox)
                    }) {
                        tools = tools.child(self.source_button("w", "关联工作  W", false, cx));
                        body = body
                            .child(caption(format!("选中工作 · {}", work.item.title)).flex_none());
                    }
                    if saved(env, self.shown.scope).next().is_some() {
                        tools = tools.child(self.source_button("e", "替换引用  E", false, cx));
                    }
                }
            }
            Screen::Compose(field) => {
                tools = tools.child(self.source_button("preview", "预览  Ctrl ↵", true, cx));
                body = body
                    .child(caption("本次只使用下方正文和你的问题。预览不会发送。").flex_none())
                    .child(
                        Input::new(field)
                            .aria_label("本次提问")
                            .w_full()
                            .h(px(38.))
                            .bg(rgb(colors().field)),
                    );
            }
            Screen::Preview(review) => {
                let dest = &review.recipient;
                let model = dest.model.as_ref().map_or_else(
                    || "默认模型".to_owned(),
                    |(name, account)| {
                        format!(
                            "{} · {}",
                            name,
                            if *account {
                                "个人账号"
                            } else {
                                "已配置服务"
                            }
                        )
                    },
                );
                tools = tools.child(self.source_button("send", "确认发送给 Agent  F10", true, cx));
                body = body
                    .child(title("本次发送预览").text_size(px(17.)).flex_none())
                    .child(plain(&format!("{} · {model}", dest.agent)))
                    .child(plain(
                        dest.endpoint
                            .as_deref()
                            .unwrap_or("由当前 Agent 的配置决定服务地址"),
                    ))
                    .child(
                        caption("仅发送问题与正文。工作台不保存问答，服务方可能保留输入。")
                            .flex_none(),
                    )
                    .child(caption("你的问题").flex_none())
                    .child(plain(&review.question))
                    .child(caption(format!("正文 · {} 字节", review.body.len())).flex_none());
            }
            Screen::Answer(answer) => {
                body = body
                    .child(caption("本次回复 · 离开后不保留").flex_none())
                    .child(plain(answer))
                    .child(caption("原始正文").flex_none());
            }
            Screen::Confirm(label, _) => {
                if env.editable && self.can_write() {
                    tools = tools.child(self.source_button("confirm", "确认变更  ↵", true, cx));
                }
                body = body
                    .child(title("确认引用变更").text_size(px(17.)).flex_none())
                    .child(plain(label))
                    .child(caption("新增引用仅管理者可见。共享标识不会授权读取正文。").flex_none());
            }
            _ => {}
        }
        if let Some(item) = reading {
            body = body.child(plain(&item.text));
        }
        column().flex_1().child(tools).child(body)
    }
}
