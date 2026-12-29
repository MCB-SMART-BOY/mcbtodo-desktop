//! Earlier text is a private, read-only reference. Quoting it is explicit.
use super::*;
use composer::state::Key;
use mcbtodo_client::desk::{EarlierChange, EarlierLine, EarlierText};

const PER_PAGE: usize = 6;
const MAX_QUERY: usize = 512;

fn matches(lines: &[EarlierLine], query: &str) -> Vec<usize> {
    let query = query.trim().to_ascii_lowercase();
    if query.len() > MAX_QUERY {
        return Vec::new();
    }
    let fold = query.bytes().any(|b| b.is_ascii_lowercase());
    lines
        .iter()
        .enumerate()
        .rev()
        .filter_map(|(i, l)| {
            (query.is_empty()
                || if fold {
                    l.text.to_ascii_lowercase().contains(&query)
                } else {
                    l.text.contains(&query)
                })
            .then_some(i)
        })
        .collect()
}

fn preview(text: &str, query: &str) -> String {
    let at = if query.is_empty() {
        0
    } else {
        text.to_ascii_lowercase()
            .find(&query.trim().to_ascii_lowercase())
            .unwrap_or_default()
    };
    transcript::excerpt(text, at)
}

// EarlierLine holds just the original text and speaker. Never reconstruct a
// tool or an action from this archive. Keep command parameters, handoff
// receipts and explicit attachment records as literal text.
fn prose(line: &EarlierLine) -> Option<&str> {
    let source = line.text.as_str();
    if source.trim_start().starts_with('/')
        && !(line.user && source.split_whitespace().next() == Some("/ask"))
    {
        return None;
    }
    let text = if line.user {
        prompt_text(source)
    } else {
        source
    };
    if !crate::reading::has_markup(text)
        || text.lines().any(|s| {
            let s = s.trim_start();
            s.starts_with("〔本轮附件 · ")
                || s.strip_prefix('>').is_some_and(|quote| {
                    let heading = quote.trim_start();
                    heading.starts_with("工作交接 ·") || recap::excerpt_heading(heading)
                })
        })
    {
        return None;
    }
    Some(text)
}

fn summary(line: &EarlierLine, query: &str) -> String {
    // A match can be inside the destination of a link or a markup delimiter.
    // Always cut search excerpts at the original source offsets.
    if query.trim().is_empty()
        && line.text.len() <= 4096
        && let Some(text) = prose(line)
    {
        return preview(&crate::reading::plain(text), "");
    }
    preview(&line.text, query)
}

fn slice(indices: &[usize], page: usize) -> &[usize] {
    let start = page.min(indices.len().saturating_sub(1) / PER_PAGE) * PER_PAGE;
    &indices[start..(start + PER_PAGE).min(indices.len())]
}

pub(super) struct Reader {
    key: Key,
    job: Id,
    data: Option<Arc<EarlierText>>,
    busy: bool,
    confirm: bool,
    warning: Option<&'static str>,
    field: Entity<InputState>,
    filtered: Vec<usize>,
    page: usize,
    inspect: Option<usize>,
    raw: bool,
}

impl Reader {
    pub(super) fn current(&self, app: &Workbench) -> bool {
        self.key == Key::of(&app.shown)
            && app.page == Page::Chat
            && !app.parked()
            && !app.read_denied
            && app.offline.is_none()
            && !app.routing_chat()
    }
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.field.read(cx).is_composing()
    }
    fn search(&mut self, cx: &App) {
        self.confirm = false;
        self.page = 0;
        self.inspect = None;
        self.raw = false;
        self.filtered = self
            .data
            .as_ref()
            .map(|h| matches(h.lines(), &self.field.read(cx).value()))
            .unwrap_or_default();
    }
}

impl Workbench {
    pub(super) fn earlier_toggle(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("earlier-toggle")
            .child(icon(Icon::History, colors().muted))
            .child(if self.shown.earlier_warning() {
                "往期文字 · 有遗漏"
            } else {
                "往期文字"
            })
            .on_click(cx.listener(|app, _, w, cx| app.open_earlier("", w, cx)))
    }

    pub(in crate::desk::ui::chat) fn earlier_command(
        &mut self,
        line: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(term) = line.trim().strip_prefix("/earlier") else {
            return;
        };
        if self.chat_input_composing(cx)
            || self.session_composing(cx)
            || term.trim().len() > MAX_QUERY
        {
            self.error = Some("请先结束输入法预编辑，关键词限 512 个 UTF-8 字节。".into());
            cx.notify();
            return;
        }
        if !self.chat_panels.visible(false, self.viewport_width()) {
            self.toggle_chat_panel(false, w, cx);
        }
        self.open_earlier(term.trim(), w, cx);
        if self.chat_panels.earlier.is_some() {
            self.input
                .update(cx, |input, cx| input.set_value("", w, cx));
        }
    }

    fn open_earlier(&mut self, term: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat
            || self.parked()
            || self.read_denied
            || self.offline.is_some()
            || self.routing_chat()
            || self.session_composing(cx)
            || self.chat_input_composing(cx)
        {
            return;
        }
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("查找往期文字"));
        field.update(cx, |f, cx| {
            f.set_value(term.to_string(), w, cx);
            f.focus(w, cx);
        });
        cx.subscribe_in(&field, w, |app, field, evt: &InputEvent, _, cx| {
            if let Some(r) = app
                .chat_panels
                .earlier
                .as_mut()
                .filter(|r| &r.field == field)
                && matches!(evt, InputEvent::Change)
                && !field.read(cx).is_composing()
            {
                r.search(cx);
                cx.notify();
            }
        })
        .detach();
        self.chat_panels.usage = None;
        self.chat_panels.earlier = Some(Reader {
            key: Key::of(&self.shown),
            job: Id::new_v4(),
            data: None,
            busy: false,
            confirm: false,
            warning: None,
            field,
            filtered: Vec::new(),
            page: 0,
            inspect: None,
            raw: false,
        });
        self.request_earlier(None, cx);
    }

    fn request_earlier(&mut self, change: Option<EarlierChange>, cx: &mut Context<Self>) {
        let Some(r) = self
            .chat_panels
            .earlier
            .as_ref()
            .filter(|r| r.current(self) && !r.busy && !r.composing(cx))
        else {
            return;
        };
        if change.is_some() && (self.sending || r.data.is_none()) {
            return;
        }
        if matches!(change, Some(EarlierChange::Clear)) && !r.confirm {
            return;
        }
        let previous = r.data.clone();
        let job = Id::new_v4();
        let r = self.chat_panels.earlier.as_mut().unwrap();
        r.job = job;
        r.busy = true;
        r.confirm = false;
        r.warning = None;
        let desk = Arc::clone(&self.shown);
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    match (change, previous) {
                        (Some(change), Some(old)) => desk.change_earlier(&old, change),
                        _ => desk.earlier_text(),
                    }
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if !app
                    .chat_panels
                    .earlier
                    .as_ref()
                    .is_some_and(|r| r.job == job && r.current(app))
                {
                    return;
                }
                let r = app.chat_panels.earlier.as_mut().unwrap();
                r.busy = false;
                match result {
                    Ok(data) => r.data = Some(Arc::new(data)),
                    Err(_) => {
                        r.data = None;
                        r.warning =
                            Some("往期文字不可用或已变化。请核对权限和本机记录，再重新读取。");
                    }
                }
                r.search(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn adjust_earlier(&mut self, edit: impl FnOnce(&mut Reader), cx: &mut Context<Self>) {
        if self
            .chat_panels
            .earlier
            .as_ref()
            .is_some_and(|r| r.current(self) && !r.busy && !r.composing(cx))
        {
            edit(self.chat_panels.earlier.as_mut().unwrap());
            cx.notify();
        }
    }

    pub(super) fn earlier_panel(&self, short: bool, cx: &mut Context<Self>) -> Option<Div> {
        let r = self
            .chat_panels
            .earlier
            .as_ref()
            .filter(|r| r.current(self))?;
        let header = pane::bar()
            .pl(px(8.))
            .child(
                control("earlier-back")
                    .child(icon(Icon::Left, colors().subtle))
                    .child("往期文字")
                    .on_click(cx.listener(|app, _, w, cx| {
                        if app.session_composing(cx) {
                            return;
                        }
                        if let Some(r) = app.chat_panels.earlier.as_mut()
                            && r.inspect.take().is_none()
                        {
                            app.chat_panels.earlier = None;
                            w.focus(&app.focus, cx);
                        }
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                control("earlier-refresh")
                    .child(icon(Icon::Refresh, colors().muted))
                    .aria_label("重新读取")
                    .on_click(cx.listener(|app, _, _, cx| app.request_earlier(None, cx))),
            );
        let panel = column().flex_1().min_h_0().child(header);
        if r.busy || r.warning.is_some() {
            return Some(
                panel.child(
                    caption(r.warning.unwrap_or("正在读取…"))
                        .p_3()
                        .whitespace_normal(),
                ),
            );
        }
        let h = r.data.as_ref()?;
        if let Some(index) = r.inspect
            && let Some(line) = h.lines().get(index)
        {
            return Some(panel.child(self.earlier_detail(r, index, line, cx)));
        }
        Some(panel.child(self.earlier_list(r, h, short, cx)))
    }

    fn earlier_detail(
        &self,
        reader: &Reader,
        index: usize,
        line: &EarlierLine,
        cx: &mut Context<Self>,
    ) -> Div {
        let job = reader.job;
        let raw = reader.raw;
        let formatted = prose(line);
        let toggle = formatted.map(|_| {
            control("earlier-read-mode")
                .child(if raw { "阅读排版" } else { "核对原文" })
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.adjust_earlier(
                        |r| {
                            if r.job == job && r.inspect == Some(index) {
                                r.raw = !raw;
                            }
                        },
                        cx,
                    )
                }))
        });
        let body = if let Some(value) = formatted.filter(|_| !raw) {
            let id = format!("past-message-{job}-{index}");
            if line.user {
                crate::reading::written(id, value)
            } else {
                crate::reading::compact(id, value)
            }
        } else {
            div()
                .text_size(px(13.))
                .line_height(px(22.))
                .whitespace_normal()
                .child(line.text.clone())
        };
        let text = Arc::new(line.text.clone());
        let copy = text.clone();
        column()
            .flex_1()
            .min_h_0()
            .p_3()
            .gap_2()
            .child(
                row()
                    .flex_none()
                    .flex_wrap()
                    .child(caption(if line.user { "我" } else { "回复" }))
                    .child(div().flex_1())
                    .children(toggle)
                    .child(control("earlier-copy").child("复制").on_click(cx.listener(
                        move |app, _, _, cx| {
                            if app.chat_panels.earlier.as_ref().is_some_and(|r| {
                                r.job == job && r.inspect == Some(index) && r.current(app)
                            }) {
                                cx.write_to_clipboard(ClipboardItem::new_string((*copy).clone()));
                            }
                        },
                    )))
                    .children((text.len() <= 4000).then(|| {
                        control("earlier-quote").child("引用").on_click(cx.listener(
                            move |app, _, w, cx| {
                                if app.chat_panels.earlier.as_ref().is_some_and(|r| {
                                    r.job == job
                                        && r.inspect == Some(index)
                                        && r.current(app)
                                        && !r.composing(cx)
                                }) {
                                    app.quote_chat(&text, None, w, cx);
                                }
                            },
                        ))
                    })),
            )
            .child(
                div()
                    .id(("past-line", index))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .min_w_0()
                    .child(body),
            )
    }

    fn earlier_list(
        &self,
        r: &Reader,
        h: &EarlierText,
        short: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let mut info = column().flex_none().gap_1();
        let count = h.lines().len();
        if self.shown.earlier_warning() || h.skipped() > 0 {
            info = info.child(
                caption(format!(
                    "记录可能不完整，容量限制已略过 {} 条。",
                    h.skipped()
                ))
                .whitespace_normal()
                .text_color(rgb(colors().amber)),
            );
        }
        if r.confirm {
            info = info
                .child(
                    caption(format!(
                        "清除本机这 {count} 条往期文字并停止留存？最近 100 条不受影响。"
                    ))
                    .whitespace_normal(),
                )
                .child(
                    row()
                        .child(control("cancel-clear").child("取消").on_click(cx.listener(
                            |app, _, _, cx| app.adjust_earlier(|r| r.confirm = false, cx),
                        )))
                        .child(
                            control("clear-past")
                                .child("确认清除")
                                .text_color(rgb(colors().red))
                                .on_click(cx.listener(|app, _, _, cx| {
                                    app.request_earlier(Some(EarlierChange::Clear), cx)
                                })),
                        ),
                );
        } else {
            let active = h.enabled();
            let mut actions = row()
                .flex_none()
                .child(caption(format!("{count} 条")))
                .child(div().flex_1());
            if !self.sending {
                actions = actions.child(
                    control("retain-past")
                        .child(if active {
                            "暂停留存"
                        } else {
                            "开启留存"
                        })
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.request_earlier(
                                Some(if active {
                                    EarlierChange::Pause
                                } else {
                                    EarlierChange::Enable
                                }),
                                cx,
                            )
                        })),
                );
                if count > 0 {
                    actions = actions.child(control("ask-clear").child("清除…").on_click(
                        cx.listener(|app, _, _, cx| app.adjust_earlier(|r| r.confirm = true, cx)),
                    ));
                }
            }
            info = info.child(actions);
            let hint = if active {
                "已开启 · 仅本机会话。超过 2,048 条或 4 MiB 后移除最早文字。"
            } else {
                "开启后，在本机保留移出最近 100 条的对话文字，最多 2,048 条或 4 MiB。可能包含隐私内容。"
            };
            if !active || !short {
                info = info.child(caption(hint).whitespace_normal().line_height(px(19.)));
            }
        }
        let mut body = column()
            .id(("older-page", r.page))
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .gap_1();
        let term = r.field.read(cx).value();
        let total = r.filtered.len();
        let selected = slice(&r.filtered, r.page);
        if selected.is_empty() {
            body = body.child(
                caption(if term.trim().len() > MAX_QUERY {
                    "关键词过长"
                } else if count == 0 {
                    "暂无往期文字"
                } else {
                    "没有匹配的文字"
                })
                .py_2(),
            );
        }
        for &idx in selected {
            let entry = &h.lines()[idx];
            let note = if self.chat_details {
                preview(&entry.text, &term)
            } else {
                summary(entry, &term)
            };
            let who = if entry.user { "我" } else { "回复" };
            let open = control(("earlier-open", idx))
                .flex_none()
                .gap_1()
                .on_click(cx.listener(move |app, _, _, cx| {
                    let raw = app.chat_details;
                    app.adjust_earlier(
                        |r| {
                            r.inspect = Some(idx);
                            r.raw = raw;
                        },
                        cx,
                    )
                }));
            body = body.child(if short {
                open.justify_start()
                    .px_1()
                    .child(caption(who).flex_none())
                    .child(div().flex_1().min_w_0().truncate().child(note))
            } else {
                open.flex_col()
                    .items_start()
                    .h_auto()
                    .py_2()
                    .px_2()
                    .child(caption(who))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(19.))
                            .whitespace_normal()
                            .child(note),
                    )
            });
        }
        let pages = total.div_ceil(PER_PAGE);
        let mut list = column()
            .id("earlier-contents")
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .gap_2()
            .px_3()
            .py(px(if short { 3. } else { 12. }))
            .child(info)
            .child(Input::new(&r.field))
            .child(body.min_h(px(36.)));
        if pages > 1 {
            list = list.child(
                row()
                    .flex_none()
                    .justify_between()
                    .child(control("past-newer").child("较新").on_click(cx.listener(
                        |app, _, _, cx| {
                            app.adjust_earlier(|r| r.page = r.page.saturating_sub(1), cx)
                        },
                    )))
                    .child(caption(format!("{} / {pages}", r.page + 1)))
                    .child(control("past-older").child("更早").on_click(cx.listener(
                        move |app, _, _, cx| {
                            app.adjust_earlier(|r| r.page = (r.page + 1).min(pages - 1), cx)
                        },
                    ))),
            );
        }
        list
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reading_keeps_the_searchable_source_for_copy_and_quotation() {
        let source = "/ask **片尾** [原件](file:///missing)";
        let lines = [EarlierLine {
            user: true,
            text: source.into(),
        }];
        let line = &lines[0];
        assert_eq!(prose(line), Some("**片尾** [原件](file:///missing)"));
        assert_eq!(summary(line, ""), "片尾 原件");
        assert_eq!(matches(&lines, "file:///missing"), [0]);
        assert!(summary(line, "missing").contains("file:///missing"));
        assert_eq!(line.text, source);

        let reply = EarlierLine {
            user: false,
            text: "## 片尾\n\n```sh\n/done\n```".into(),
        };
        assert_eq!(prose(&reply), Some(reply.text.as_str()));
        let quote = EarlierLine {
            user: true,
            text: "> **片尾**\r\n请复核".into(),
        };
        assert_eq!(prose(&quote), Some(quote.text.as_str()));
    }

    #[test]
    fn command_parameters_and_attached_evidence_stay_literal() {
        for text in [
            " /focus **字幕**",
            "/asker _参数_",
            "/done #42",
            "> 工作交接 · **片尾**   #00000001 · 修订 1\n> 共享成果",
            "请看 [片名](file:///missing)\n〔本轮附件 · 原件不随消息保存〕",
        ] {
            let line = EarlierLine {
                user: true,
                text: text.into(),
            };
            assert_eq!(prose(&line), None, "{text}");
            assert_eq!(summary(&line, ""), preview(text, ""));
        }
    }

    #[test]
    fn matches_are_newest_first_and_paging_never_duplicate_or_drop_a_match() {
        let lines = (0..43)
            .map(|i| EarlierLine {
                user: true,
                text: format!("场景 {i} · 镜头 MOV"),
            })
            .collect::<Vec<_>>();
        let filtered = matches(&lines, "镜头 mov");
        assert_eq!(filtered, (0..43).rev().collect::<Vec<_>>());
        assert_eq!(matches(&lines, "场景 41 "), [41]);
        assert_eq!(slice(&filtered, 0), [42, 41, 40, 39, 38, 37]);
        assert_eq!(slice(&filtered, 7), [0]);
        assert_eq!(slice(&filtered, usize::MAX), [0]);
        assert!(slice(&[], usize::MAX).is_empty());
    }
    #[test]
    fn a_query_can_jump_deep_into_multibyte_text() {
        let long = format!(
            "{}请核对这个位置。{}",
            "旧段落".repeat(300),
            "新段落".repeat(300)
        );
        let text = preview(&long, "核对这个位置");
        assert!(text.contains("请核对这个位置。"));
        assert!(text.chars().count() < 116);
    }
}
