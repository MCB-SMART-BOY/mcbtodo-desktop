//! Foreground follow-ups use a different action and receipt from the outbox.
//! Both remain scoped to the exact identity and chat, including parked turns.
use super::state::Key;
use super::*;
use crate::desk::ui::materials::Recipient;
use mcbtodo_client::desk::{AgentQuestion, AgentQuestions, AgentTurnInfo, Quota, Supplement};
mod form;

#[derive(Default)]
pub(in crate::desk) struct LiveInput {
    paper: Option<form::Paper>,
    last: Option<AgentTurnInfo>,
}

impl LiveInput {
    pub(in crate::desk) fn waiting(&self) -> bool {
        self.paper.is_some()
    }

    pub(in crate::desk) fn request_id(&self) -> Option<u64> {
        self.paper.as_ref().map(|p| p.source.id)
    }

    pub(in crate::desk) fn sample(
        &mut self,
        desk: &Desk,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> bool {
        let form = desk.agent_questions();
        let info = desk.agent_turn_info();
        let changed = info != self.last;
        self.last = info;
        if self.paper.as_ref().map(|f| f.source.id) == form.as_ref().map(|f| f.id) {
            return changed;
        }
        self.paper = form.map(|f| form::Paper::new(f, w, cx));
        true
    }
}

pub(super) fn literal(
    q: &AgentQuestion,
    selection: Option<usize>,
    typed: Option<&str>,
) -> Option<String> {
    if let Some(i) = selection {
        return Some(q.options.as_ref()?.get(i)?.label.clone());
    }
    let value = typed?;
    (q.allow_text() && value.len() <= 4096 && !value.trim().is_empty()).then(|| value.into())
}

// Adapted from e-runtime/src/duration.rs (e-agent b5b6c93, MIT, Koiro,
// see THIRD-PARTY-NOTICES.md). Round across unit boundaries before display.
pub(in crate::desk::ui::chat) fn elapsed(ms: u64) -> String {
    if ms < 1000 {
        return format!("{ms} 毫秒");
    }
    if ms < 59950 {
        let tenths = (ms + 50) / 100;
        return if tenths.is_multiple_of(10) {
            format!("{} 秒", tenths / 10)
        } else {
            format!("{}.{} 秒", tenths / 10, tenths % 10)
        };
    }
    let s = ms / 1000 + u64::from(ms % 1000 >= 500);
    if s < 3600 {
        format!("{} 分 {} 秒", s / 60, s % 60)
    } else {
        format!("{} 时 {} 分 {} 秒", s / 3600, s / 60 % 60, s % 60)
    }
}

fn limit_label(q: Quota) -> String {
    let duration = match q.minutes {
        Some(m) if m % 1440 == 0 => format!("{} 天", m / 1440),
        Some(m) if m % 60 == 0 => format!("{} 小时", m / 60),
        Some(m) => format!("{m} 分钟"),
        None => "限额".into(),
    };
    let time = q
        .resets_at
        .and_then(|t| chrono::DateTime::<chrono::Utc>::from_timestamp(t, 0))
        .map(|t| {
            format!(
                " · {} 重置",
                t.with_timezone(&chrono::Local).format("%m/%d %H:%M")
            )
        })
        .unwrap_or_default();
    format!("{duration} · 已用 {}%{time}", q.used_percent)
}

pub(in crate::desk::ui::chat) fn meter(info: &AgentTurnInfo) -> Vec<String> {
    let mut lines = vec![];
    let m = info.metrics;
    if let Some(ms) = m.duration_ms {
        lines.push(format!("整轮耗时 {}", elapsed(ms)));
    }
    if m.tools > 0 {
        lines.push(if m.timed_tools > 0 {
            format!(
                "工具耗时之和 {}（{}/{} 项有记录）",
                elapsed(m.tool_ms),
                m.timed_tools,
                m.tools
            )
        } else {
            format!("工具已结束 {} 项 · 未报告耗时", m.tools)
        });
    }
    if m.retries > 0 {
        lines.push(if m.retrying {
            format!("正在重试 · 第 {} 次", m.retries)
        } else {
            format!("曾收到 {} 次重试提示", m.retries)
        });
    }
    if m.rerouted {
        lines.push("程序已切换实际模型，请核对接收方。".into())
    }
    if m.compacted {
        lines.push("程序已压缩上下文。".into())
    }
    if let Some(t) = info.tokens {
        lines.push(format!("最近一次 {} tokens", t.last_total));
        lines.push(format!(
            "输入 {}（缓存 {}） · 输出 {}",
            t.last_input, t.last_cached, t.last_output
        ));
        lines.push(format!("原生线程累计 {} tokens", t.total));
        if let Some(n) = t.window {
            lines.push(format!("模型窗口上限 {n} tokens"));
            if n > 0 && t.last_input <= n {
                // Codex includes cached tokens within its input count.
                let tenths = (u128::from(t.last_input) * 1000 + u128::from(n / 2)) / u128::from(n);
                let percent = if tenths.is_multiple_of(10) {
                    format!("{}", tenths / 10)
                } else {
                    format!("{}.{}", tenths / 10, tenths % 10)
                };
                lines.push(format!("最近输入约占窗口 {percent}%"));
            }
        }
    }
    lines.extend(
        [info.primary, info.secondary]
            .into_iter()
            .flatten()
            .map(limit_label),
    );
    lines
}

pub(super) struct Extra {
    live: Id,
    recipient: Recipient,
    turn: u64,
    key: u64,
    text: String,
    settled: Option<Supplement>,
}

pub(super) fn receipt(info: Option<AgentTurnInfo>, turn: u64, key: u64) -> Supplement {
    info.filter(|s| s.id == turn)
        .and_then(|s| s.supplement)
        .filter(|(id, _)| *id == key)
        .map_or(Supplement::Unconfirmed, |(_, status)| status)
}

impl Extra {
    pub(super) fn permits_follow_up(&self, round: Id, desk: &Desk) -> bool {
        allow_after_steer(
            self.live == round,
            self.recipient == Recipient::current(desk),
            self.settled,
        )
    }

    fn status(&self, desk: &Desk) -> Supplement {
        self.settled
            .unwrap_or_else(|| receipt(desk.agent_turn_info(), self.turn, self.key))
    }
}

pub(super) fn allow_after_steer(
    this_round: bool,
    same_target: bool,
    status: Option<Supplement>,
) -> bool {
    !this_round || (same_target && status == Some(Supplement::Accepted))
}

pub(super) fn settled(state: Supplement) -> Option<Supplement> {
    (!matches!(state, Supplement::Queued | Supplement::Sending)).then_some(state)
}

// An acknowledgement only applies to the question it interrupted. Retain
// failed or uncertain input for explicit review instead of dropping it.
pub(super) fn retire_on_new_question(state: Option<Supplement>) -> bool {
    matches!(state, Some(Supplement::Accepted))
}

fn status_label(state: Supplement) -> &'static str {
    match state {
        Supplement::Accepted => "已加入本轮",
        Supplement::Rejected => "程序未接受补充",
        Supplement::Queued => "准备补充",
        Supplement::Sending => "等待程序确认",
        Supplement::Unconfirmed => "补充结果未确认，请先核对",
        Supplement::NotSent => "补充未发出",
    }
}

impl Workbench {
    pub(in crate::desk) fn begin_question_receipt(&mut self) {
        if let Some(thread) = self
            .chat_panels
            .composer
            .threads
            .get_mut(&Key::of(&self.shown))
        {
            thread.extra.take_if(|e| retire_on_new_question(e.settled));
        }
    }

    pub(in crate::desk) fn pending_supplement_count(&self) -> usize {
        self.chat_panels
            .composer
            .threads
            .values()
            .filter_map(|thread| thread.extra.as_ref())
            .filter(|extra| extra.settled.is_some_and(|s| s != Supplement::Accepted))
            .count()
    }

    fn may_steer(&self, line: &str, cx: &App) -> Option<u64> {
        let info = self.shown.agent_turn_info()?;
        if !info.can_steer
            || self
                .live
                .as_ref()
                .is_none_or(|l| l.stopping || l.dialogue.waiting())
            || !self.can_take_input(cx)
            || !self.unadorned()
            || queue::ordinary(line).is_err()
            || self.shown.agent_access().blocked(false).is_some()
            || self
                .writing()
                .and_then(|t| t.extra.as_ref())
                .is_some_and(|e| e.status(&self.shown) != Supplement::Accepted)
        {
            return None;
        }
        Some(info.id)
    }

    pub(super) fn steer_button(
        &self,
        line: &str,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let turn = self.may_steer(line, cx)?;
        let version = self.input_version;
        let key = Key::of(&self.shown);
        let live = self.running_turn()?;
        Some(
            outline("send-to-active-turn")
                .h(px(if compact { 36. } else { 26. }))
                .child("补充本轮")
                .aria_label("把当前文字立即补充给正在回复的程序")
                .on_click(
                    cx.listener(move |app, event: &gpui_kit::ClickEvent, w, cx| {
                        let line = app.input.read(cx).value().to_string();
                        if event.click_count() != 1
                            || Some(live) != app.running_turn()
                            || key != Key::of(&app.shown)
                            || version != app.input_version
                            || app.may_steer(&line, cx) != Some(turn)
                            || app.chat_drawer(w).is_some()
                        {
                            return;
                        }
                        if let Some(id) = app.shown.steer_agent(turn, &line) {
                            let extra = Extra {
                                live,
                                turn,
                                key: id,
                                recipient: Recipient::current(&app.shown),
                                text: line,
                                settled: None,
                            };
                            app.writing_mut().extra = Some(extra);
                            app.input.update(cx, |state, cx| {
                                state.set_value("", w, cx);
                                state.focus(w, cx);
                            });
                            app.input_version = app.input_version.wrapping_add(1);
                            app.flush_checkpoint(cx);
                            app.chat_panels.cancel_timing();
                            app.writing_mut().history.reset();
                            app.draft = None;
                            app.error = None;
                        } else {
                            app.error =
                                Some("这一轮已经结束或接收方有变化，输入仍在草稿里。".into());
                        }
                        cx.notify();
                    }),
                ),
        )
    }

    pub(super) fn extra_strip(&self, cx: &mut Context<Self>) -> Option<Div> {
        let extra = self.writing()?.extra.as_ref()?;
        if self.read_denied {
            return None;
        }
        if extra.recipient != Recipient::current(&self.shown) {
            // Keep an unresolved supplement privately bound to its recipient.
            // Do not allow a second send to silently overwrite this record.
            return extra
                .settled
                .filter(|s| *s != Supplement::Accepted)
                .map(|_| caption("有一条补充待核对，请切回原连接查看。").min_w_0());
        }
        let status = extra.status(&self.shown);
        let label = status_label(status);
        let key = (extra.turn, extra.key);
        let mut strip = row()
            .gap_1()
            .flex_none()
            .min_w_0()
            .text_size(px(12.))
            .child(caption(label))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(crate::reading::preview(&extra.text)),
            );
        if !matches!(status, Supplement::Queued | Supplement::Sending) {
            strip = strip
                .child(
                    control("copy-supplement")
                        .child("复制")
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if let Some(e) = a.current_extra(key) {
                                cx.write_to_clipboard(ClipboardItem::new_string(e.text.clone()));
                                a.flash(FeedbackLine::Done("已复制补充指令"), cx);
                            }
                        })),
                )
                .child(
                    control("dismiss-supplement")
                        .aria_label("收起这条补充及回执")
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(move |a, _, _, cx| {
                            if let Some(extra) = a.current_extra(key) {
                                if !extra.permits_follow_up(extra.live, &a.shown) {
                                    a.disarm_continuation();
                                }
                                a.writing_mut().extra = None;
                                cx.notify();
                            }
                        })),
                );
        }
        Some(strip)
    }

    fn current_extra(&self, key: (u64, u64)) -> Option<&Extra> {
        self.writing()?.extra.as_ref().filter(|e| {
            (e.turn, e.key) == key
                && !self.read_denied
                && e.recipient == Recipient::current(&self.shown)
        })
    }

    pub(in crate::desk) fn settle_extra(&mut self, round: Id, desk: &Desk) {
        if let Some(extra) = self
            .chat_panels
            .composer
            .threads
            .get_mut(&Key::of(desk))
            .and_then(|w| w.extra.as_mut())
            && extra.live == round
            && extra.settled.is_none()
        {
            // Called only on final completion, never on a live board poll.
            // A missing final response must still be recoverable after a switch.
            extra.settled = Some(if extra.recipient == Recipient::current(desk) {
                settled(extra.status(desk)).unwrap_or(Supplement::Unconfirmed)
            } else {
                Supplement::Unconfirmed
            });
        }
    }
}
