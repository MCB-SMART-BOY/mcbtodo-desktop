use super::*;

#[derive(Default)]
struct Choice {
    selected: Option<usize>,
    free: Option<Entity<InputState>>,
    typing: bool,
}
impl Choice {
    fn prepare(&mut self, w: &mut Window, cx: &mut Context<Workbench>) -> &Entity<InputState> {
        self.typing = true;
        self.free.get_or_insert_with(|| {
            let field =
                cx.new(|cx| InputState::new(w, cx).placeholder("输入回答，不要填写密码或密钥"));
            cx.subscribe_in(&field, w, |_, _, _: &InputEvent, _, cx| cx.notify())
                .detach();
            field
        })
    }

    fn value(&self, q: &AgentQuestion, cx: &App) -> Option<String> {
        let typed = if self.typing {
            let field = self.free.as_ref()?.read(cx);
            if field.is_composing() {
                return None;
            }
            Some(field.value())
        } else {
            None
        };
        literal(q, self.selected, typed.as_deref())
    }
}

pub(super) struct Paper {
    pub(super) source: Arc<AgentQuestions>,
    page: usize,
    answers: Vec<Choice>,
}
impl Paper {
    pub(super) fn new(
        source: Arc<AgentQuestions>,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> Self {
        Self {
            // Mount plain text fields without stealing focus from another tab.
            answers: source
                .questions
                .iter()
                .map(|q| {
                    let mut a = Choice::default();
                    if q.options.is_none() {
                        a.prepare(w, cx);
                    }
                    a
                })
                .collect(),
            source,
            page: 0,
        }
    }

    fn complete(&self, cx: &App) -> Option<Vec<String>> {
        self.source
            .questions
            .iter()
            .zip(&self.answers)
            .map(|(q, a)| a.value(q, cx))
            .collect()
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Choose(usize),
    Type,
    Back,
    Next,
    Send,
    Skip,
}

impl Workbench {
    fn respond(
        &mut self,
        id: u64,
        page: usize,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_denied
            || self.page != Page::Chat
            || self.settings.is_some()
            || self.chat_drawer(w).is_some()
            || self.shown.agent_questions().is_none_or(|p| p.id != id)
        {
            return;
        }
        let Some(sheet) = self
            .live
            .as_mut()
            .filter(|l| !l.stopping)
            .and_then(|l| l.dialogue.paper.as_mut())
            .filter(|s| s.source.id == id && s.page == page)
        else {
            return;
        };
        let current = &sheet.source.questions[page];
        let choice = &mut sheet.answers[page];
        if choice
            .free
            .as_ref()
            .is_some_and(|f| f.read(cx).is_composing())
        {
            return;
        }
        match action {
            Action::Choose(index) if current.options.as_ref().is_some_and(|v| index < v.len()) => {
                choice.selected = Some(index);
                choice.typing = false;
                w.focus(&self.focus, cx);
            }
            Action::Type if current.allow_text() => {
                choice.selected = None;
                let field = choice.prepare(w, cx);
                field.update(cx, |s, cx| s.focus(w, cx));
            }
            Action::Back if page > 0 => {
                sheet.page -= 1;
                w.focus(&self.focus, cx);
            }
            Action::Next
                if page + 1 < sheet.answers.len()
                    && sheet.answers[page].value(current, cx).is_some() =>
            {
                sheet.page += 1;
                let answer = &sheet.answers[sheet.page];
                if answer.typing
                    && let Some(field) = &answer.free
                {
                    field.update(cx, |s, cx| s.focus(w, cx));
                } else {
                    w.focus(&self.focus, cx);
                }
            }
            Action::Skip | Action::Send => {
                let values = if action == Action::Skip {
                    None
                } else {
                    let Some(values) = sheet.complete(cx) else {
                        return;
                    };
                    if values.iter().map(String::len).sum::<usize>() > 16384 {
                        self.error = Some("回答合计超过 16 KiB，请缩短后再提交。".into());
                        cx.notify();
                        return;
                    }
                    Some(values)
                };
                if !self.shown.answer_questions(id, values) {
                    self.error = Some("本次追问已失效或填写内容无效，回答未发送。".into());
                } else {
                    if let Some(live) = &mut self.live {
                        live.dialogue.paper = None;
                    }
                    self.input.update(cx, |s, cx| s.focus(w, cx));
                    self.error = None;
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub(in crate::desk::ui::chat::composer) fn questionnaire(
        &self,
        height: f32,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.read_denied {
            return None;
        }
        let sheet = self
            .live
            .as_ref()
            .filter(|l| !l.stopping)?
            .dialogue
            .paper
            .as_ref()?;
        let id = sheet.source.id;
        if self.shown.agent_questions()?.id != id {
            return None;
        }
        let page = sheet.page;
        let n = sheet.answers.len();
        let q = &sheet.source.questions[page];
        let choice = &sheet.answers[page];
        let c = colors();
        let size = if compact { 44. } else { 32. };
        let action = |next: Action| {
            cx.listener(move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                if ev.click_count() == 1 {
                    app.respond(id, page, next, w, cx);
                }
            })
        };
        let title = format!(
            "{} 提问 · {} / {}",
            agent_label(self.shown.agent_name()),
            page + 1,
            n
        );
        let mut body = column()
            .id(format!("questions-{id}-{page}"))
            .min_h_0()
            .flex_none()
            .max_h(px((height - 148.).clamp(82., 345.)))
            .overflow_y_scroll()
            .gap_1()
            .pr_2()
            .text_size(px(14.))
            .line_height(px(21.))
            .when(!q.header.is_empty(), |el| {
                el.child(caption(q.header.clone()).flex_none())
            })
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(q.question.clone()),
            );
        for (index, value) in q.options.iter().flatten().enumerate() {
            let picked = choice.selected == Some(index);
            let ink = if picked { c.accent } else { c.muted };
            let mark = div()
                .flex_none()
                .size(px(14.))
                .border_1()
                .border_color(rgb(ink))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(picked, |el| {
                    el.child(div().size(px(8.)).bg(rgb(ink)).rounded_full())
                });
            let text = column()
                .flex_1()
                .min_w_0()
                .child(div().child(value.label.clone()))
                .when(!value.description.is_empty(), |el| {
                    el.child(caption(value.description.clone()).line_height(px(18.)))
                });
            body = body.child(
                clickable(("user-answer", index))
                    .flex_none()
                    .w_full()
                    .rounded(px(6.))
                    .min_h(px(44.))
                    .py(px(6.))
                    .px_2()
                    .gap_2()
                    .justify_start()
                    .when(picked, |el| el.bg(rgb(c.select)))
                    .child(mark)
                    .child(text)
                    .on_click(action(Action::Choose(index))),
            );
        }
        if q.allow_text() {
            if choice.typing
                && let Some(field) = &choice.free
            {
                body = body.child(div().flex_none().p_1().child(Input::new(field)));
                if field.read(cx).value().len() > 4096 {
                    body =
                        body.child(caption("每题最多 4096 个 UTF-8 字节。").text_color(rgb(c.red)));
                }
            } else {
                body = body.child(
                    control("user-input-text")
                        .flex_none()
                        .justify_start()
                        .h(px(size))
                        .child(if choice.free.is_some() {
                            "继续填写"
                        } else {
                            "自己填写…"
                        })
                        .on_click(action(Action::Type)),
                );
            }
        }
        let last = page + 1 == n;
        let ready = if last {
            sheet.complete(cx).is_some()
        } else {
            choice.value(q, cx).is_some()
        };
        let mut confirm = action_button(
            "user-answers-submit",
            if last { "提交回答" } else { "下一题" },
            true,
        )
        .h(px(size))
        .px_3();
        if ready {
            confirm = confirm.on_click(action(if last { Action::Send } else { Action::Next }));
        } else {
            confirm = confirm.opacity(0.42).cursor_default();
        }
        let foot = row()
            .flex_none()
            .gap_2()
            .child(
                control("user-answers-skip")
                    .child("跳过全部")
                    .h(px(size))
                    .on_click(action(Action::Skip)),
            )
            .child(div().flex_1())
            .when(page > 0, |e| {
                e.child(
                    control("user-answers-back")
                        .child("上一题")
                        .h(px(size))
                        .on_click(action(Action::Back)),
                )
            })
            .child(confirm);
        Some(
            column()
                .flex_none()
                .rounded_lg()
                .bg(rgb(c.panel))
                .border_1()
                .border_color(rgb(c.border))
                .px_3()
                .py_2()
                .gap_1()
                .child(
                    row()
                        .flex_none()
                        .gap_2()
                        .child(icon(Icon::Chat, c.info))
                        .child(div().flex_1().min_w_0().truncate().child(title))
                        .child(stop_button(cx)),
                )
                .child(body)
                .child(foot),
        )
    }
}
