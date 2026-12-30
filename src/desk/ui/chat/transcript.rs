//! Reading is local to the visible conversation. Never resolve an agent URL, file or command.
use super::*;
use mcbtodo_client::desk::Tool;
mod citations;
mod fence;
mod figure;
mod omp_report;
mod receipt;
pub(super) use citations::Origin;
pub(in crate::desk::ui) use figure::NoteFigure;
mod find;
pub(super) use find::excerpt;
pub(super) mod patch;
mod timeline;
mod tools;
use gpui_kit::base::text::TextViewSelection;
use std::{cell::RefCell, sync::Arc};
pub(super) use timeline::message_count;
#[derive(Default)]
pub(super) struct State {
    find: Option<find::Find>,
    pub(super) access_for: Option<Id>,
    expanded_brief: Option<Arc<Anchor>>,
    views: find::Views,
    streaming: find::Streaming,
    selection: Option<(Arc<Anchor>, TextViewSelection)>,
    flashed: Option<(Id, Entity<gpui_kit::base::text::TextViewState>)>,
    fences: fence::Folds,
    groups: std::collections::HashSet<(usize, String)>,
    rows: RefCell<Vec<(usize, usize)>>,
    preview: Option<(usize, String)>,
}
/// Own the exact source for the action shown on screen. Message indexes
/// alone can be reused when older conversations are pruned.
#[derive(PartialEq)]
pub(in crate::desk::ui) struct Anchor {
    #[cfg(target_os = "linux")]
    pub(in crate::desk::ui) offers: Arc<[materials::Offer]>,
    scope: Id,
    conversation: Id,
    pub(in crate::desk::ui) index: usize,
    raw: bool,
    text: String,
    actor: Option<String>,
    model: Option<String>,
    plan: Option<Id>,
    has_tools: bool,
    refused_write: bool,
    user: bool,
}
fn refused_write(m: &Message) -> bool {
    !m.user
        && m.tools
            .iter()
            .any(|tool| tool.name == "mcbtodo · 变更确认" && tool.status == "denied")
}

// The SDK stores a provisional record before dispatch and a different marker
// on an interrupted stream. Match those envelopes before stripping actor names:
// a normal answer quoting the warning is still a normal answer. Never change
// the underlying record, copy source, or the authority to retry.
fn interruption_text(m: &Message, raw: bool, live: bool) -> Option<std::borrow::Cow<'_, str>> {
    if raw || live || m.user || m.actor.is_none() || m.plan.is_some() {
        return None;
    }
    let (line, body) = m.text.split_once('\n').unwrap_or((&m.text, ""));
    match line {
        "本轮未完成 · 未收到完整结果，请先核对工具和共享计划。" if body.is_empty() =>
            {}
        crate::desk::session::STREAM_INTERRUPTED => {}
        _ => return None,
    }
    let notice = match (m.tools.is_empty(), body.is_empty()) {
        (true, true) => "未收到完整回复。",
        (true, false) => "仅收到部分回复。",
        (false, true) => "未收到完整回复。请先核对工具记录，避免重复执行。",
        (false, false) => "仅收到部分回复。请先核对工具记录，避免重复执行。",
    };
    Some(if body.is_empty() {
        std::borrow::Cow::Borrowed(notice)
    } else {
        std::borrow::Cow::Owned(format!("{notice}\n\n{body}"))
    })
}

/// Presentation and available actions are independent. In particular a
/// rendered local note is never an Agent reply, a file offer or a command.
fn formatted(message: &Message, raw: bool) -> bool {
    if raw || message.plan.is_some() {
        return false;
    }
    if !message.user {
        return message.actor.is_some() || rich_text::has_markup(&message.text);
    }
    let line = message.text.trim_start();
    if line.starts_with('/') && line.split_whitespace().next() != Some("/ask") {
        return false;
    }
    rich_text::has_markup(request_text(line))
}
impl Anchor {
    fn same_message(&self, m: &Message) -> bool {
        self.text == m.text
            && self.actor == m.actor
            && self.user == m.user
            && self.model == m.model
            && self.plan == m.plan
            && self.has_tools != m.tools.is_empty()
            && self.refused_write == refused_write(m)
    }

    pub(in crate::desk::ui) fn matches(&self, app: &Workbench) -> bool {
        app.page == Page::Chat
            && !app.read_denied
            && self.scope == app.shown.scope
            && self.conversation == app.shown.conversation_id()
            && self.raw == app.chat_details
            && app
                .shown
                .messages
                .get(self.index)
                .is_some_and(|m| self.same_message(m))
    }
    fn body(&self) -> &str {
        if self.raw {
            &self.text
        } else if self.user {
            request_text(&self.text)
        } else {
            reply_text(self.actor.as_deref(), &self.text)
        }
    }
}

impl Workbench {
    pub(super) fn inline_receipt(&self, cx: &App) -> bool {
        if self.chat_details
            || !self.follow_latest
            || self.read_denied
            || self.sending
            || self.live.is_some()
            || self.offline.is_some()
            || self.error.is_some()
            || self.chat_panels.transcript.find.is_some()
            || self.shown.drafting()
            || self.shown.confirm
            || !self.input.read(cx).value().is_empty()
            || self.input.read(cx).is_composing()
        {
            return false;
        }
        let Some(last) = &self.last_turn else {
            return false;
        };
        self.finished_turn() == Some((last.id, false))
            && last.matches_plain_interruption(&self.shown)
    }

    fn picked_reply(&self, key: &Anchor) -> Option<&TextViewSelection> {
        self.chat_panels
            .transcript
            .selection
            .as_ref()
            .filter(|(selected, _)| selected.as_ref() == key)
            .map(|(_, s)| s)
    }
    fn note_selection(
        &mut self,
        key: Arc<Anchor>,
        value: Option<&TextViewSelection>,
        cx: &mut Context<Self>,
    ) {
        if !key.matches(self) {
            return;
        }
        if let Some(s) = value.filter(|s| !s.text.is_empty()) {
            self.chat_panels.transcript.selection = Some((key, s.clone()));
        } else if self.picked_reply(&key).is_some() {
            self.chat_panels.transcript.selection = None;
        } else {
            return;
        }
        cx.notify()
    }

    fn reply_actions(&self, key: Arc<Anchor>, rich: bool, cx: &mut Context<Self>) -> Div {
        let small = self.viewport_width() < 700. || cfg!(target_os = "android");
        let height = px(if small { 44. } else { 25. });
        let mut actions = row().flex_none().gap_1();
        let selection = self.picked_reply(&key).cloned();
        let copy = key.clone();
        let selected = selection.clone();
        actions = actions.child(
            control(("copy", key.index))
                .h(height)
                .min_w(height)
                .px_1()
                .child(icon(Icon::Duplicate, colors().muted))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("复制选区或原文").build(w, cx)
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    if copy.matches(app) {
                        cx.write_to_clipboard(ClipboardItem::new_string(
                            selected
                                .as_ref()
                                .map(|s| s.text.clone())
                                .unwrap_or_else(|| copy.body().to_owned()),
                        ));
                        app.flash(
                            FeedbackLine::Done(if selected.is_some() {
                                "已复制选段"
                            } else {
                                "已复制原文"
                            }),
                            cx,
                        );
                    }
                })),
        );
        if rich {
            for (branch, icon_id, label) in [
                (
                    false,
                    Icon::Link,
                    if selection.is_some() {
                        "引用选段"
                    } else {
                        "引用"
                    },
                ),
                (
                    true,
                    Icon::Graph,
                    if selection.is_some() {
                        "引文分支"
                    } else {
                        "从此分支"
                    },
                ),
            ] {
                let key = key.clone();
                let selection = selection.clone();
                actions = actions.child(
                    control((
                        if branch {
                            "branch-reply"
                        } else {
                            "quote-reply"
                        },
                        key.index,
                    ))
                    .h(height)
                    .min_w(height)
                    .px_1p5()
                    .gap_1()
                    .child(icon(icon_id, colors().muted))
                    .child(caption(label))
                    .on_click(cx.listener(
                        move |app, event: &gpui_kit::ClickEvent, w, cx| {
                            if event.click_count() != 1 || !key.matches(app) {
                                return;
                            }
                            let text = selection
                                .as_ref()
                                .map(|s| s.text.as_str())
                                .unwrap_or_else(|| key.body());
                            if branch {
                                if selection.is_none() {
                                    app.fork_history(key.index, w, cx);
                                    return;
                                }
                                app.branch_chat(text, w, cx);
                            } else {
                                let origin =
                                    Origin::capture(app, key.clone(), selection.as_ref(), cx);
                                app.quote_chat(text, Some(origin), w, cx);
                            }
                        },
                    )),
                );
            }
        }
        if rich && self.can_write() && !self.shown.confirm && !self.parked() {
            let original = key.clone();
            let chosen = selection.clone();
            let tooltip = if chosen.is_some() {
                "把选段摘到手帐草稿"
            } else {
                "把这条回复摘到手帐草稿"
            };
            actions = actions.child(
                control(("clip-reply", key.index))
                    .min_w(height)
                    .h(height)
                    .px_1()
                    .aria_label(tooltip)
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tooltip).build(w, cx)
                    })
                    .child(icon(Icon::Book, colors().muted))
                    .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                        if e.click_count() != 1 || !original.matches(app) {
                            return;
                        }
                        let anchor = original.clone();
                        let text = chosen
                            .as_ref()
                            .map(|s| s.text.as_str())
                            .unwrap_or_else(|| original.body());
                        app.excerpt_note("会话摘录", text, move |a| anchor.matches(a), w, cx);
                    })),
            );
        }
        if key.user && !key.raw {
            actions = actions.child(
                control(("branch-question", key.index))
                    .h(height)
                    .px_1p5()
                    .child(icon(Icon::Graph, colors().muted))
                    .child(caption("分支重写"))
                    .on_click(
                        cx.listener(move |app, event: &gpui_kit::ClickEvent, w, cx| {
                            if event.click_count() == 1 && key.matches(app) {
                                app.fork_history(key.index, w, cx);
                            }
                        }),
                    ),
            );
        }
        if !small && selection.is_none() {
            actions = actions
                .invisible()
                .group_hover("chat-message", |s| s.visible());
        }
        actions
    }

    fn chat_message(
        &self,
        i: usize,
        message: &Message,
        live: bool,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let user = message.user;
        let actor = message.actor.as_deref();
        let who = if user {
            self.shown.user_name()
        } else {
            actor.map_or("工作台", agent_label)
        };
        let body = if self.chat_details {
            &message.text
        } else if user {
            request_text(&message.text)
        } else {
            reply_text(actor, &message.text)
        };
        // A refused write has a definitive decision even if the outer
        // command was interrupted. Never extrapolate it to other actions.
        let text = if let Some(text) = interruption_text(message, self.chat_details, live) {
            text
        } else if !self.chat_details
            && !user
            && !live
            && body == "本轮未完成 · 已拒绝写入"
            && refused_write(message)
        {
            std::borrow::Cow::Borrowed("已拒绝这次写入，相应的变更未提交。")
        } else if !self.chat_details
            && message.plan.is_some()
            && actor.is_some()
            && let Some(diff) = body.strip_prefix("共享草稿 · 尚未提交\n")
        {
            std::borrow::Cow::Owned(format!("起草时的建议\n{diff}"))
        } else {
            std::borrow::Cow::Borrowed(body)
        };
        let rich = formatted(message, self.chat_details);
        let agent_reply = rich && !user && actor.is_some();
        // An empty interrupted answer has one diagnostic with recovery
        // actions. Do not display the placeholder as a second Agent reply.
        let inline =
            !user && !live && i + 1 == self.shown.messages.len() && self.inline_receipt(cx);
        let anchor = (!inline && !live && !text.is_empty() && !self.read_denied).then(|| {
            if rich && let Some(key) = self.chat_panels.transcript.views.key(i, self) {
                return key;
            }
            Arc::new(Anchor {
                #[cfg(target_os = "linux")]
                offers: if agent_reply {
                    materials::offers(body)
                } else {
                    Arc::default()
                },
                scope: self.shown.scope,
                conversation: self.shown.conversation_id(),
                index: i,
                raw: self.chat_details,
                text: message.text.clone(),
                actor: message.actor.clone(),
                model: message.model.clone(),
                plan: message.plan,
                has_tools: !message.tools.is_empty(),
                refused_write: refused_write(message),
                user,
            })
        });
        let summary = if live && user && !self.chat_details && !self.read_denied {
            receipt::pending(&text)
        } else {
            anchor
                .as_ref()
                .and_then(|key| receipt::quote(self, key, cx))
        };
        // Longer pasted notes, tables and code need the same line measure as
        // their source. A side column of hover actions wastes that space.
        let actions_below = compact
            || (user
                && summary.is_none()
                && (rich || self.chat_details)
                && body.lines().nth(3).is_some());
        let content = if let Some(summary) = summary {
            summary.into_any_element()
        } else if rich {
            let mut view = if let Some(key) = &anchor {
                self.chat_panels
                    .transcript
                    .views
                    .reader(key, &text, self, cx)
            } else if agent_reply
                && live
                && let Some(turn) = &self.live
            {
                self.chat_panels
                    .transcript
                    .streaming
                    .reader(self, turn.id, &text, cx)
            } else {
                rich_text::prepared(
                    format!("reply-body-{}-{i}-{live}", self.shown.conversation_id()),
                    if user {
                        rich_text::written_source(&text).into()
                    } else {
                        text.into_owned().into()
                    },
                )
            };
            if let Some(key) = anchor.clone() {
                let this = cx.weak_entity();
                view = self.chat_panels.transcript.fences.bind(
                    view,
                    key.clone(),
                    self.viewport_width() < 700.,
                    cx,
                );
                view = view.on_selection_change(move |selection, _window, cx| {
                    let _ =
                        this.update(cx, |app, cx| app.note_selection(key.clone(), selection, cx));
                });
            }
            view.into_any_element()
        } else {
            div()
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(26.6))
                .child(text.into_owned())
                .into_any_element()
        };
        let paused = !self.follow_latest
            && agent_reply
            && (live || (self.live.is_none() && self.shown.messages.len() == i + 1));
        let parsing = paused
            && anchor
                .as_ref()
                .and_then(|key| self.chat_panels.transcript.views.for_reply(key))
                .is_some_and(|v| v.read(cx).is_parsing());
        #[cfg(target_os = "linux")]
        let delivery = anchor.as_ref().and_then(|key| self.delivery_strip(key, cx));
        let mut actions = anchor.map(|key| self.reply_actions(key, agent_reply, cx));
        let ink = if user {
            colors().subtle
        } else {
            colors().accent
        };
        let mut head = row()
            .min_w_0()
            .gap_1p5()
            .child(icon(
                if user || actor.is_none() {
                    Icon::Chat
                } else {
                    Icon::Model
                },
                ink,
            ))
            .child(
                caption(who)
                    .text_color(rgb(colors().text))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate(),
            );
        if !user && let Some(model) = &message.model {
            head = head.child(
                caption(picker::display_name(model).to_owned())
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.)),
            );
        }
        if let Some(id) = message.plan
            && let Some(p) = self.shown.plans.iter().find(|p| p.id == id)
        {
            head = head.child(caption(plan_status(p.status, false)));
        }
        if user && Desk::shares_focus(&message.text) {
            head = head.child(caption("已附工作与日期"));
        }
        if live && !user && self.live.as_ref().is_none_or(|l| l.approval.is_none()) {
            head = head.child(caption("正在回复…"));
        }
        let mut block = column().flex_none().min_w_0().gap(px(10.));
        if self
            .chat_panels
            .transcript
            .find
            .as_ref()
            .and_then(find::Find::index)
            == Some(i)
        {
            block = block.border_l_2().border_color(rgb(colors().accent)).pl_2();
        }
        if user {
            block = block
                .max_w(gpui_kit::relative(if actions_below || actions.is_none() {
                    0.88
                } else {
                    0.70
                }))
                .bg(rgb(colors().hover))
                .px(px(15.))
                .py(px(12.))
                .rounded(px(12.))
                .rounded_br(px(3.));
            // Keep sender details for explicit disclosures and raw history.
            if self.chat_details
                || message.plan.is_some()
                || Desk::shares_focus(&message.text)
                || live
            {
                block = block.child(head);
            }
        } else {
            block = block.group("chat-message").w_full();
            if self.viewport_width() < 460. && rich && actions.is_some() {
                block = block.child(head);
            } else {
                block = block.child(head.child(div().flex_1()).children(actions.take()));
            }
        }
        block = block.children(self.tool_blocks(i, &message.tools, cx));
        if !body.is_empty() && !inline {
            let mut bubble = div()
                .id(format!("bubble-{}-{i}", self.shown.conversation_id()))
                .min_w_0()
                .child(content);
            if paused
                && let Some(turn) = self.running_turn().or_else(|| {
                    self.last_turn
                        .as_ref()
                        .filter(|r| r.delivered)
                        .map(|r| r.id)
                })
            {
                bubble =
                    self.chat_panels
                        .motion
                        .preserve(bubble, &self.history, turn, live, parsing);
            }
            block = block.child(bubble);
        }
        if inline {
            block = block.children(self.turn_receipt_card(cx));
        }
        #[cfg(target_os = "linux")]
        if let Some(strip) = delivery {
            block = block.child(strip);
        }
        if !user {
            block = block.children(actions.take());
        }
        // An older reply may belong to another draft. Reopen by its durable
        // identity, never by the current sidebar selection or by parsing prose.
        if !live
            && !user
            && !self.sending
            && !self.shown.confirm
            && let Some(id) = message.plan
        {
            let scope = self.shown.scope;
            block = block.child(
                row().child(
                    control(("reply-plan", i))
                        .h(px(36.))
                        .px_0()
                        .text_color(rgb(colors().info))
                        .child("查看计划差异")
                        .child(icon(Icon::Right, colors().info))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.page == Page::Chat && app.shown.scope == scope {
                                app.open_plan(id, w, cx);
                            }
                        })),
                ),
            );
        }
        if user && actions_below {
            column()
                .flex_none()
                .group("chat-message")
                .w_full()
                .items_end()
                .gap_1()
                .child(block)
                .children(actions)
        } else if user {
            row()
                .flex_none()
                .group("chat-message")
                .w_full()
                .justify_end()
                .gap(px(4.))
                .children(actions)
                .child(block)
        } else {
            block
        }
    }

    pub(super) fn chat_thread(
        &self,
        compact: bool,
        short: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let desk = &self.shown;
        // The composer, approval panel and streamed Markdown all change height.
        // Follow the new layout until the reader explicitly scrolls away.
        if self.follow_latest && (!desk.messages.is_empty() || self.live.is_some()) {
            self.history.scroll_to_bottom();
        }
        let mut thread = column()
            .id("history")
            .overflow_y_scroll()
            .track_scroll(&self.history)
            .on_any_mouse_down(cx.listener(|app, _, _, _| app.chat_panels.motion.stop()))
            .on_scroll(cx.listener(|app, _, window, cx| {
                app.chat_panels.motion.stop();
                // Read after GPUI has applied the wheel delta, including trackpad steps.
                cx.defer_in(window, |app, _, cx| {
                    let at_end = app.history.max_offset().y + app.history.offset().y <= px(1.);
                    if app.follow_latest != at_end {
                        app.follow_latest = at_end;
                        app.unread_reply &= !at_end;
                        cx.notify();
                    }
                });
            }))
            .flex_1()
            .gap(px(if short { 12. } else { 20. }))
            .pt(px(if short { 10. } else { 24. }))
            .pb(px(if short { 8. } else { 20. }))
            .child(
                row()
                    .flex_none()
                    .gap(px(8.))
                    .child(
                        row()
                            .min_w_0()
                            .h(px(23.))
                            .gap(px(5.))
                            .px(px(7.))
                            .bg(rgb(colors().hover))
                            .rounded(px(5.))
                            .child(icon(Icon::Folder, colors().muted))
                            .child(
                                caption(desk.scope_label())
                                    .truncate()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors().subtle)),
                            ),
                    )
                    .child(
                        caption(agent_label(desk.agent_name()))
                            .flex_none()
                            .text_size(px(11.)),
                    ),
            );
        self.chat_panels.transcript.views.retain(self);
        let mut rows = Vec::new();
        // Scope and provider occupy the first child of the history.
        let mut row_index = 1;
        let mut visible = timeline::rows(&desk.messages, self.chat_details).peekable();
        if visible.peek().is_none() && !desk.confirm && !self.sending && self.model_picker.is_none()
        {
            if let Some(intro) = self.handoff_intro(compact || short, cx) {
                return thread.child(intro);
            }
            let local = desk.agent_name() == "local";
            let attached = self.chat_share.is_some() && !self.attachment_is_stale();
            let mut empty = column()
                .flex_none()
                .items_start()
                .py(px(if short || compact { 8. } else { 55. }))
                .child(
                    row()
                        .size(px(23.))
                        .rounded(px(7.))
                        .justify_center()
                        .bg(rgb(colors().ink))
                        .mb(px(17.))
                        .child(icon(
                            if local { Icon::Book } else { Icon::Model },
                            colors().inverse,
                        )),
                )
                .child(
                    title(if desk.drafting() {
                        "想调整哪些工作？".to_owned()
                    } else if local {
                        "想记录什么？".to_owned()
                    } else {
                        format!("向 {} 提问", agent_label(desk.agent_name()))
                    })
                    .max_w(gpui_kit::relative(0.98))
                    .text_size(px(if compact { 20. } else { 23. }))
                    .line_height(px(32.)),
                )
                .child(
                    caption(if desk.drafting() {
                        "改标题、排期和截止日期会加入共享计划。新建和完成工作直接生效。"
                    } else if local {
                        "记录只保存在本机。"
                    } else if let Some(reason) = desk.agent_access().blocked(false) {
                        reason
                    } else if attached {
                        "请核对要附上的工作和日期，点 × 可移除。"
                    } else if !desk.agent_access().focus {
                        "此范围的工作附件已关闭。"
                    } else if self.selected().is_some() && self.input.read(cx).value().is_empty() {
                        "选择一个示例会附上当前工作，核对后再发送。"
                    } else if self.selected().is_some() {
                        "需要调整当前工作时，点「附上工作」。"
                    } else {
                        "直接输入问题，或在工作台选一项工作再回来。"
                    })
                    .mt(px(9.))
                    .text_size(px(13.))
                    .line_height(px(24.))
                    .text_color(rgb(colors().subtle)),
                );
            if local && !desk.drafting() {
                let mut choices = row().flex_wrap().gap(px(6.)).mt(px(14.));
                for (label, cmd, glyph) in [
                    ("当日安排", DeskAction::Today, Icon::Calendar),
                    ("下一步", DeskAction::Next, Icon::List),
                    ("范围说明", DeskAction::Notes, Icon::Scope),
                ] {
                    choices = choices.child(
                        outline(label)
                            .h(px(33.))
                            .text_size(px(12.))
                            .child(icon(glyph, colors().muted))
                            .child(label)
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.submit(Source::Button(cmd.clone()), w, cx)
                            })),
                    );
                }
                empty = empty.child(choices);
            } else if !local
                && desk.agent_access().send
                && self.input.read(cx).value().is_empty()
                && !self.attachment_is_stale()
            {
                empty = empty.child(self.examples(cx));
            }
            thread = thread.child(empty);
        }
        for (i, message, event) in visible {
            let position = row_index;
            row_index += 1;
            rows.push((i, position));
            if let Some(label) = event {
                rows.pop();
                let work = timeline::selects_work(&message.text);
                let action = if work { "已选工作" } else { "已切换至" };
                thread = thread.child(
                    row()
                        .flex_none()
                        .self_center()
                        .px_4()
                        .py_1()
                        .child(icon(
                            if work { Icon::Check } else { Icon::Chat },
                            colors().muted,
                        ))
                        .child(caption(format!("{action} · {label}")).truncate()),
                );
                continue;
            }
            thread = thread.child(self.chat_message(i, message, false, compact, cx));
        }
        *self.chat_panels.transcript.rows.borrow_mut() = rows;
        if self.live.is_none() || self.chat_details {
            self.chat_panels.transcript.streaming.clear();
        }
        self.resolve_pending_find(cx);
        if let Some(live) = &self.live {
            let prompt = Message {
                user: true,
                text: live.prompt.clone(),
                model: None,
                actor: None,
                plan: None,
                tools: vec![],
            };
            thread =
                thread.child(self.chat_message(desk.messages.len(), &prompt, true, compact, cx));
            if let Some(part) = &live.message {
                thread = thread.child(self.chat_message(
                    desk.messages.len() + 1,
                    part,
                    true,
                    compact,
                    cx,
                ));
            }
        } else if self.sending {
            thread = thread.child(caption("处理中…").text_color(rgb(colors().info)));
        }
        thread
    }
}

#[test]
fn markdown_is_available_on_both_sides_without_formatting_commands_or_raw_records() {
    let mut message = Message {
        user: true,
        actor: None,
        model: None,
        plan: None,
        tools: vec![],
        text: "> **核对**\n请看 `42`".into(),
    };
    assert!(formatted(&message, false));
    assert!(!formatted(&message, true));
    for s in [
        "/ask --focus > **核对**",
        "/ask /notes **字面问题**",
        "# 新话题",
        "$x^2$",
        "- [ ] 字幕",
        "~~修订~~",
    ] {
        message.text = s.into();
        assert!(formatted(&message, false), "{s}");
    }
    for s in [
        " /focus **参数**",
        "/asker *不是 ask*",
        "/agent my_tool",
        "普通一句话",
    ] {
        message.text = s.into();
        assert!(!formatted(&message, false), "{s}");
    }
    message.user = false;
    message.actor = Some("codex".to_owned());
    assert!(formatted(&message, false));
    assert!(!formatted(&message, true));
    message.plan = Some(Id::new_v4());
    assert!(!formatted(&message, false));
}

#[test]
fn identical_words_do_not_reuse_a_different_receipt_or_model() {
    let mut m = Message {
        user: false,
        text: "内容相同".into(),
        actor: Some("codex".into()),
        model: None,
        plan: None,
        tools: vec![],
    };
    let anchor = Anchor {
        #[cfg(target_os = "linux")]
        offers: Arc::default(),
        conversation: Id::new_v4(),
        scope: Id::new_v4(),
        index: 0,
        raw: false,
        user: false,
        text: m.text.clone(),
        actor: m.actor.clone(),
        model: None,
        plan: None,
        has_tools: false,
        refused_write: false,
    };
    assert!(anchor.same_message(&m));
    m.model = Some("other".into());
    assert!(!anchor.same_message(&m));
    m.model = None;
    m.plan = Some(Id::new_v4());
    assert!(!anchor.same_message(&m));
    m.plan = None;
    m.tools.push(Tool {
        id: "test".into(),
        name: "mcbtodo · 变更确认".into(),
        status: "denied".into(),
        detail: String::new(),
    });
    assert!(!anchor.same_message(&m));
}

#[test]
fn interrupted_turn_only_rephrases_sdk_envelopes_and_preserves_partial_text() {
    let marker = "本轮未完成 · 请先核对工具和共享计划。";
    let mut m = Message {
        user: false,
        text: marker.into(),
        actor: Some("example".into()),
        model: None,
        plan: None,
        tools: vec![],
    };
    let shown = |m: &Message| interruption_text(m, false, false).map(|s| s.into_owned());
    assert_eq!(shown(&m).as_deref(), Some("未收到完整回复。"));
    assert_eq!(m.text, marker);
    assert!(interruption_text(&m, true, false).is_none());
    assert!(interruption_text(&m, false, true).is_none());
    m.user = true;
    assert!(shown(&m).is_none());
    m.user = false;
    m.plan = Some(Id::new_v4());
    assert!(shown(&m).is_none());
    m.plan = None;
    m.text = format!("example · {marker}");
    assert!(shown(&m).is_none());
    m.text = "本轮未完成 · 未收到完整结果，请先核对工具和共享计划。".into();
    assert_eq!(shown(&m).as_deref(), Some("未收到完整回复。"));
    let body = "  `片段`\n第二行";
    m.text = format!("{marker}\n{body}");
    assert_eq!(shown(&m).unwrap(), format!("仅收到部分回复。\n\n{body}"));
    m.tools.push(Tool {
        id: "1".into(),
        name: "工作".into(),
        status: "unknown".into(),
        detail: String::new(),
    });
    let text = shown(&m).unwrap();
    assert!(text.contains("工具记录") && text.ends_with(body) && !text.contains("计划"));
}
