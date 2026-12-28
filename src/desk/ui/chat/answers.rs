//! A transient question over the exact hits selected in local search.
//! Only an explicit handoff can put text in the normal conversation editor.
use super::*;
use materials::{Material, Recipient, SearchSource, citations};
use std::sync::atomic::{AtomicBool, Ordering};

const CANCELLED: &str = "已停止等待。已发出的内容无法撤回，没有自动重发。";

pub(in crate::desk::ui) struct Search {
    id: Id,
    seen: Observation,
    recipient: Recipient,
    question: String,
    hits: Vec<Material>,
    phase: Phase,
    selected: Option<Action>,
    scroll: ScrollHandle,
}

pub(super) struct Running {
    id: Id,
    desk: Arc<Desk>,
    cancelled: Arc<AtomicBool>,
}

impl Running {
    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        self.desk.cancel_agent();
    }
}

enum Phase {
    Reading,
    Review,
    Waiting,
    Answer(String),
    Problem(&'static str),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Action {
    Back,
    Source(SearchSource),
    Connect,
    Ask,
    Stop,
    Continue,
    Copy,
}

impl Search {
    fn current(&self, desk: &Desk) -> bool {
        self.seen == Observation::capture(desk) && self.recipient == Recipient::current(desk)
    }

    fn draft(&self) -> String {
        let mut text = format!("搜索问题\n{}", self.question.trim());
        if let Phase::Answer(answer) = &self.phase {
            text.push_str("\n\n只读回答\n");
            text.push_str(answer);
            text.push_str("\n\n参考来源");
            for (i, hit) in self.hits.iter().enumerate() {
                text.push_str(&format!("\n[{}] {}", i + 1, hit.target.title));
            }
        }
        // Do not let a trailing @ in the user query or a source title
        // become an implicit material-picker command.
        text.push('\n');
        text
    }
}

impl Workbench {
    pub(in crate::desk) fn ai_search_open(&self) -> bool {
        self.ai_review().is_some()
    }

    fn ai_review(&self) -> Option<&Search> {
        self.lookup.as_ref()?.answer.as_deref()
    }

    fn ai_review_mut(&mut self) -> Option<&mut Search> {
        self.lookup.as_mut()?.answer.as_deref_mut()
    }

    pub(in crate::desk) fn ai_search_busy(&self) -> bool {
        self.chat_panels.question.is_some()
    }

    pub(in crate::desk) fn stop_ai_search(&mut self, cx: &mut Context<Self>) -> bool {
        if let Some(running) = &self.chat_panels.question {
            running.cancel();
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(in crate::desk) fn close_ai_search(&mut self, cx: &mut Context<Self>) {
        if self.clear_review() {
            cx.notify();
        }
    }

    fn clear_review(&mut self) -> bool {
        let Some(review) = self.lookup.as_mut().and_then(|p| p.answer.take()) else {
            return false;
        };
        if let Some(running) = self
            .chat_panels
            .question
            .as_ref()
            .filter(|q| q.id == review.id)
        {
            running.cancel();
        }
        true
    }

    pub(in crate::desk) fn guard_ai_search(&mut self) {
        if self.ai_review().is_some_and(|s| {
            self.offline.is_some()
                || self.read_denied
                || !s.current(&self.shown)
                || matches!(s.phase, Phase::Waiting | Phase::Answer(_))
                    && !self.shown.agent_access().focus
        }) {
            self.clear_review();
        }
    }

    pub(in crate::desk) fn open_ai_search(
        &mut self,
        query: String,
        sources: Vec<SearchSource>,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.ai_search_open() || !self.lookup_matches(&query, cx) {
            return;
        }
        let id = Id::new_v4();
        let desk = self.shown.clone();
        let phase = if query.trim().is_empty() {
            Phase::Problem("先输入要查的内容，再选择来源。")
        } else if sources.len() > lookup::MAX_SOURCES {
            Phase::Problem("一次最多选取 6 项。请返回结果减少选项。")
        } else if sources.is_empty() {
            Phase::Problem(
                "还没有来源。返回结果，换个关键词或加入工作、资料、收件。也可以把问题带到会话。",
            )
        } else {
            Phase::Reading
        };
        let loading = matches!(phase, Phase::Reading);
        let Some(lookup) = self.lookup.as_mut() else {
            return;
        };
        lookup.answer = Some(Box::new(Search {
            id,
            seen: Observation::capture(&desk),
            recipient: Recipient::current(&desk),
            question: query.clone(),
            phase,
            hits: vec![],
            selected: None,
            scroll: ScrollHandle::new(),
        }));
        cx.notify();
        if !loading {
            return;
        }
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { citations(&desk, query.trim(), &sources) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.guard_ai_search();
                if let Some(p) = &mut app.lookup
                    && let Some(s) = p.answer.as_mut().filter(|s| s.id == id)
                {
                    match result {
                        Ok(hits) => {
                            s.hits = hits;
                            s.phase = Phase::Review;
                        }
                        Err(_) => p.invalidate_with("无法核对来源或权限。请刷新工作区后重新查找。"),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ask_search(&mut self, cx: &mut Context<Self>) {
        if self.ai_search_busy() {
            return;
        }
        let Some(s) = self
            .ai_review_mut()
            .filter(|s| matches!(s.phase, Phase::Review) && !s.hits.is_empty())
        else {
            return;
        };
        let id = s.id;
        let question = s.question.trim().to_string();
        let hits = s.hits.clone();
        s.selected = None;
        s.phase = Phase::Waiting;
        let desk = self.shown.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.chat_panels.question = Some(Running {
            id,
            desk: desk.clone(),
            cancelled: stop.clone(),
        });
        cx.spawn(async move |this, cx| {
            let (result, stale) = cx
                .background_spawn(async move {
                    let result = ask(desk.clone(), id, question, hits, stop);
                    // The SDK revalidates a successful answer. A failed turn may
                    // precede the normal workspace poll that clears old results.
                    let stale = result.is_err() && desk.environment().is_err();
                    (result, stale)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.guard_ai_search();
                if app.chat_panels.question.as_ref().is_none_or(|r| r.id != id) {
                    return;
                }
                let cancelled = app
                    .chat_panels
                    .question
                    .take()
                    .is_some_and(|r| r.cancelled.load(Ordering::Acquire));
                if let Some(p) = &mut app.lookup
                    && let Some(s) = p.answer.as_mut().filter(|s| s.id == id)
                {
                    let result = if cancelled { Err(CANCELLED) } else { result };
                    match result {
                        Err(message) if stale => p.invalidate_with(message),
                        _ => {
                            s.phase = result.map_or_else(Phase::Problem, Phase::Answer);
                            s.selected = None;
                            s.scroll.set_offset(Default::default());
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

// A live projection must have a real reader. Validate every selected object
// and revision on every SDK read, including the check after the model returns.
#[cfg(target_os = "linux")]
fn ask(
    desk: Arc<Desk>,
    id: Id,
    query: String,
    hits: Vec<Material>,
    stop: Arc<AtomicBool>,
) -> Result<String, &'static str> {
    use mcbtodo_client::vault::{Resource, Selection};
    if hits.is_empty() || stop.load(Ordering::Acquire) {
        return Err(CANCELLED);
    }
    let sources: Vec<_> = hits.iter().map(|hit| hit.target.source).collect();
    let origin = desk.clone();
    let question = query.clone();
    let cancelled = stop.clone();
    let projection = Resource::new(
        Selection::Live {
            mount: id,
            key: "lookup".into(),
        },
        "本次选取的搜索结果".into(),
        "text/plain".into(),
        move || {
            anyhow::ensure!(!cancelled.load(Ordering::Acquire), "已停止");
            let current = citations(&origin, &question, &sources)?;
            anyhow::ensure!(
                hits == current && !cancelled.load(Ordering::Acquire),
                "来源已变化"
            );
            Ok(source_text(&current))
        },
    );
    let turn = desk
        .review_for_agent(&projection)
        .map_err(|_| "未发送。请确认受限连接、当前范围的发送和附件权限，再核对来源。")?;
    if stop.load(Ordering::Acquire) {
        return Err(CANCELLED);
    }
    let reply = turn
        .ask(&query)
        .map_err(|_| "未取得可核对的回答。内容可能已发出，请先核对服务、来源和权限。")?;
    if reply.trim().is_empty() {
        return Err("服务返回了空回答。请核对所选连接。");
    }
    Ok(reply)
}

#[cfg(not(target_os = "linux"))]
fn ask(
    _: Arc<Desk>,
    _: Id,
    _: String,
    _: Vec<Material>,
    _: Arc<AtomicBool>,
) -> Result<String, &'static str> {
    Err("此平台支持本地查找。外部问答需要 Linux。")
}

#[cfg(any(target_os = "linux", test))]
fn source_text(hits: &[Material]) -> String {
    hits.iter()
        .enumerate()
        .map(|(i, hit)| {
            format!(
                "[{}] {} · {}\n{}",
                i + 1,
                hit.target.source.label().0,
                hit.target.title,
                hit.excerpt
            )
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

impl Workbench {
    fn search_blocker(&self) -> Option<&'static str> {
        if !cfg!(target_os = "linux") {
            Some("此平台可使用本地查找。外部问答需要 Linux。")
        } else if self.shown.agent_project().is_some() {
            Some("本机项目可执行操作。请先选择受限连接，再回来检索。")
        } else if self.shown.agent_name() == "local" {
            Some("本机记录不连接模型。请先选择受限连接，再回来检索。")
        } else if self.ai_search_busy() || self.sending || self.shown.agent_running() {
            Some("请先等待上一轮结束。")
        } else if self
            .last_turn
            .as_ref()
            .is_some_and(TurnReceipt::needs_check)
        {
            Some("请先在会话中核对上一轮结果。")
        } else {
            self.shown.agent_access().blocked(true)
        }
    }

    fn handoff_blocker(&self, s: &Search, cx: &App) -> Option<&'static str> {
        let input = self.input.read(cx);
        if !input.value().is_empty()
            || input.is_composing()
            || !self.materials.is_empty()
            || self.chat_share.is_some()
        {
            return Some("会话有草稿或附件。已保留，请先处理后再带入，或复制回答。");
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if !self.agents.chat.is_empty() {
            return Some("会话已选择技能。请先处理后再带入。");
        }
        if self.form.is_some() || self.room.editing() || self.shown.confirm {
            return Some("请先完成当前编辑或确认。");
        }
        if s.draft().len() > 4096 {
            return Some("内容超过会话输入上限。请复制并选用需要的部分。");
        }
        None
    }

    fn answer_actions(&self, s: &Search, cx: &App) -> Vec<Action> {
        let mut actions = vec![Action::Back];
        if matches!(s.phase, Phase::Waiting) {
            actions.push(Action::Stop);
            return actions;
        }
        if matches!(s.phase, Phase::Reading) || self.sending || self.ai_search_busy() {
            return actions;
        }
        if matches!(s.phase, Phase::Review) && self.search_blocker().is_none() {
            actions.push(Action::Ask);
        } else if matches!(s.phase, Phase::Answer(_)) {
            actions.push(Action::Copy);
        } else if cfg!(target_os = "linux")
            && !s.hits.is_empty()
            && (self.shown.agent_project().is_some()
                || self.shown.agent_name() == "local"
                || matches!(s.phase, Phase::Problem(_)))
        {
            actions.push(Action::Connect);
        }
        if !s.question.trim().is_empty()
            && self.handoff_blocker(s, cx).is_none()
            && (s.hits.is_empty() || matches!(s.phase, Phase::Answer(_)))
        {
            actions.push(Action::Continue);
        }
        actions.extend(s.hits.iter().map(|hit| Action::Source(hit.target.source)));
        actions
    }

    pub(in crate::desk::ui) fn scroll_answer(&self, step: isize, cx: &mut Context<Self>) {
        if let Some(review) = self.ai_review() {
            let scroll = &review.scroll;
            let mut offset = scroll.offset();
            offset.y = (offset.y - px(step as f32 * 48.))
                .clamp(-scroll.max_offset().y.max(px(0.)), px(0.));
            scroll.set_offset(offset);
            cx.notify();
        }
    }

    pub(in crate::desk) fn cycle_ai_search(&mut self, reverse: bool, cx: &mut Context<Self>) {
        let Some(s) = self.ai_review() else {
            return;
        };
        let actions = self.answer_actions(s, cx);
        let n = actions.len();
        let i = match actions.iter().position(|a| Some(*a) == s.selected) {
            Some(i) if reverse => (i + n - 1) % n,
            Some(i) => (i + 1) % n,
            None if reverse => n - 1,
            None => 0,
        };
        if let Some(s) = self.ai_review_mut() {
            s.selected = Some(actions[i]);
            if let Action::Source(source) = actions[i]
                && let Some(index) = s.hits.iter().position(|hit| hit.target.source == source)
            {
                let from_end = (s.hits.len() - index) * 2;
                let count = s.scroll.children_count();
                s.scroll.scroll_to_item(count.saturating_sub(from_end));
            }
        }
        cx.notify();
    }

    pub(in crate::desk) fn accept_ai_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.ai_review()
            && let Some(action) = s.selected
        {
            self.answer_action(s.id, action, w, cx)
        }
    }

    fn answer_action(&mut self, id: Id, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        let Some(s) = self.ai_review() else {
            return;
        };
        if s.id != id
            || !self.lookup_matches(&s.question, cx)
            || !s.current(&self.shown)
            || !self.answer_actions(s, cx).contains(&action)
        {
            return;
        }
        match action {
            Action::Back => self.close_ai_search(cx),
            Action::Stop => {
                self.stop_ai_search(cx);
            }
            Action::Ask => self.ask_search(cx),
            Action::Copy => {
                if let Phase::Answer(text) = &s.phase {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
                }
            }
            Action::Connect => {
                self.close_lookup(w, cx);
                if self.begin_shell_navigation(w, cx) {
                    self.open_agent_settings(w, cx)
                }
            }
            Action::Continue => {
                let draft = s.draft();
                self.close_lookup(w, cx);
                if !self.begin_shell_navigation(w, cx) {
                    return;
                }
                self.navigate(Page::Chat, w, cx);
                if self.page == Page::Chat && self.input.read(cx).value().is_empty() {
                    self.complete(&draft, w, cx);
                    self.draft = Some(DraftContext::new(&self.shown));
                    self.notice = Some("已带入会话草稿。核对接收方和内容后再发送。".into());
                }
            }
            Action::Source(source) => self.visit_citation(source, w, cx),
        }
    }

    pub(in crate::desk::ui) fn ai_search_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let s = self.ai_review()?;
        let id = s.id;
        let actions = self.answer_actions(s, cx);
        let selected = s.selected;
        let bind = |b: Stateful<Div>, a: Action, cx: &mut Context<Self>| {
            b.when(Some(a) == selected, |b| {
                b.border_2().border_color(rgb(colors().focus))
            })
            .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                if e.click_count() == 1 {
                    app.answer_action(id, a, w, cx);
                }
            }))
        };
        let mut body = column()
            .id(format!("answer-{id}"))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&s.scroll)
            .gap_2()
            .px_3()
            .py_2()
            .text_size(px(13.))
            .line_height(px(20.))
            .child(section("问题"))
            .child(
                div()
                    .w_full()
                    .flex_none()
                    .whitespace_normal()
                    .child(s.question.trim().to_owned()),
            )
            .child(pane::fact("范围", self.shown.scope_label()));
        let desk = &self.shown;
        if !s.hits.is_empty() {
            body = body.child(pane::fact("接收方", agent_label(desk.agent_name())));
            if let Some((model, personal)) = desk.active_model() {
                body = body.child(pane::fact(
                    if personal { "已有配置" } else { "模型" },
                    model,
                ));
            }
            if let Some(url) = desk.active_endpoint() {
                body = body.child(pane::fact("服务", url));
            }
        }
        let stopping = self
            .chat_panels
            .question
            .as_ref()
            .is_some_and(|r| r.cancelled.load(Ordering::Acquire));
        let note = match &s.phase {
            Phase::Reading => Some("正在本地核对来源和修订…"),
            Phase::Review => self.search_blocker().or(Some(
                "只发送本次问题和下列选段。服务可能联网、计费或保留内容。不读取旧会话，不启用工具。",
            )),
            Phase::Waiting if stopping => Some("正在停止…"),
            Phase::Waiting => Some("正在等待回答。离开本页会停止等待。"),
            Phase::Problem(message) => Some(*message),
            Phase::Answer(text) => {
                let answer = rich_text::render(format!("answer-text-{id}"), text);
                body = body
                    .child(section("回答"))
                    .child(div().w_full().flex_none().min_w_0().child(answer));
                None
            }
        };
        if let Some(note) = note {
            body = body.child(caption(note).whitespace_normal().flex_none());
        }
        if !s.hits.is_empty() {
            body = body.child(section("本次选取的来源"));
            for (i, hit) in s.hits.iter().enumerate() {
                let source = hit.target.source;
                let action = Action::Source(source);
                let title = format!("[{}] {} · 查看原件", i + 1, source.label().0);
                let button = pane::entry(
                    format!("search-source-{i}"),
                    source.label().1,
                    title,
                    None,
                    false,
                )
                .child(icon(Icon::Right, colors().subtle));
                if actions.contains(&action) {
                    body = body.child(bind(button, action, cx));
                } else {
                    body = body.child(section(source.label().0));
                }
                body = body.child(
                    div()
                        .w_full()
                        .flex_none()
                        .whitespace_normal()
                        .px_2()
                        .child(format!("{}\n{}", hit.target.title, hit.excerpt)),
                );
            }
        }
        if (s.hits.is_empty() || matches!(s.phase, Phase::Answer(_)))
            && let Some(reason) = self.handoff_blocker(s, cx)
        {
            body = body.child(caption(reason).whitespace_normal().flex_none());
        }
        let mut footer = pane::footer().flex_wrap();
        for action in actions {
            let (key, label) = match action {
                Action::Back => ("back", "返回结果"),
                Action::Source(_) => continue,
                Action::Ask => ("ask", "确认提问"),
                Action::Continue => ("chat", "带到会话"),
                Action::Stop => ("stop", "停止"),
                Action::Connect => ("connect", "选择受限连接"),
                Action::Copy => ("copy", "复制回答"),
            };
            let b = action_button(format!("ai-{key}"), label, action == Action::Ask).px_2();
            footer = footer.child(bind(b, action, cx));
        }
        Some(
            column()
                .flex_1()
                .child(pane::header("AI 搜索 · 只读"))
                .child(body)
                .child(footer),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_hits_are_numbered_without_private_keys_or_command_replay() {
        let desk = crate::desk::tests::desk();
        let hits = vec![
            Material {
                target: materials::Target {
                    source: SearchSource::Work {
                        id: Id::new_v4(),
                        rev: 9,
                    },
                    title: "安排".into(),
                },
                excerpt: "待处理".into(),
            },
            Material {
                target: materials::Target {
                    source: SearchSource::Note {
                        id: Id::new_v4(),
                        revision: Id::new_v4(),
                    },
                    title: "合计 @".into(),
                },
                excerpt: "蓝 8".into(),
            },
        ];
        assert_eq!(
            source_text(&hits),
            "[1] 工作 · 安排\n待处理\n\n[2] 资料 · 合计 @\n蓝 8"
        );
        let s = Search {
            id: Id::new_v4(),
            seen: Observation::capture(&desk),
            recipient: Recipient::current(&desk),
            question: "/done".into(),
            hits,
            phase: Phase::Answer("/ask --focus".into()),
            selected: None,
            scroll: ScrollHandle::new(),
        };
        assert!(s.current(&desk));
        let mut changed = desk.clone();
        changed.scope = Id::new_v4();
        assert!(!s.current(&changed));
        let draft = s.draft();
        assert!(draft.starts_with("搜索问题\n/done") && draft.ends_with("[2] 合计 @\n"));
        assert!(!draft.contains("蓝 8"));
        assert!(!Desk::shares_focus(&draft));
    }
}
