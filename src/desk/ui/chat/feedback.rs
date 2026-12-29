//! In-place, conversation-scoped status for reversible UI actions only.
//! Adapted from e-agent b5b6c93, crates/e-desktop/src/{notifications,ui/toasts}.rs.
//! Copyright (c) 2026 Koiro(gloridifice), MIT option in THIRD-PARTY-NOTICES.md.
use super::*;
use std::time::{Duration, Instant};

const BURST: Duration = Duration::from_secs(2);
const WAITING: usize = 5;
const LIMIT: usize = 2;

// Static UI copy only. Receipts, validation, approval and delivery failures
// keep their existing persistent owners. No work, model or chat text here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    Done(&'static str),
    Info(&'static str),
}
impl Line {
    pub(super) const DRAFT: Self = Self::Info("已加入草稿，请核对接收方");

    fn duration(self) -> Duration {
        Duration::from_secs(match self {
            Self::Done(_) => 3,
            Self::Info(_) => 4,
        })
    }
}
#[derive(Clone, Copy)]
enum Clock {
    Waiting(Duration),
    Visible(Instant),
    Hovered(Duration),
}
struct Card {
    id: usize,
    line: Line,
    count: u32,
    last: Instant,
    clock: Clock,
}
#[derive(Default)]
struct Queue {
    cards: std::collections::VecDeque<Card>,
    slots: usize,
    next: usize,
}
impl Queue {
    fn push(&mut self, line: Line, now: Instant) {
        let left = line.duration();
        if let Some(card) = self.cards.iter_mut().rev().find(|c| {
            c.line == line
                && c.last + BURST >= now
                && !matches!(c.clock, Clock::Visible(d) if d<=now)
        }) {
            card.count = card.count.saturating_add(1);
            card.last = now;
            card.clock = match card.clock {
                Clock::Visible(_) => Clock::Visible(now + left),
                Clock::Hovered(_) => Clock::Hovered(left),
                Clock::Waiting(_) => Clock::Waiting(left),
            };
            return;
        }
        self.next = self.next.wrapping_add(1);
        self.cards.push_back(Card {
            id: self.next,
            line,
            count: 1,
            last: now,
            clock: Clock::Waiting(left),
        });
        self.trim(self.slots.max(LIMIT));
    }
    fn trim(&mut self, slots: usize) {
        while self.cards.len() > slots + WAITING {
            self.cards.remove(slots);
        }
    }
    fn layout(&mut self, slots: usize, now: Instant) {
        self.cards
            .retain(|c| !matches!(c.clock, Clock::Visible(d) if d<=now));
        self.slots = slots.min(LIMIT);
        self.trim(self.slots);
        for (n, c) in self.cards.iter_mut().enumerate() {
            c.clock = match (n < self.slots, c.clock) {
                (true, Clock::Waiting(left)) => Clock::Visible(now + left),
                (false, Clock::Visible(d)) => Clock::Waiting(d.saturating_duration_since(now)),
                (false, Clock::Hovered(left)) => Clock::Waiting(left),
                (_, same) => same,
            }
        }
    }
    fn close(&mut self, id: usize) {
        self.cards.retain(|c| c.id != id)
    }
    fn hover(&mut self, id: usize, over: bool, now: Instant) -> bool {
        let Some(c) = self.cards.iter_mut().take(self.slots).find(|c| c.id == id) else {
            return false;
        };
        c.clock = match (over, c.clock) {
            (true, Clock::Visible(d)) if d > now => Clock::Hovered(d - now),
            (false, Clock::Hovered(left)) => Clock::Visible(now + left),
            _ => return false,
        };
        true
    }
    fn deadline(&self) -> Option<Instant> {
        self.cards
            .iter()
            .filter_map(|c| match c.clock {
                Clock::Visible(d) => Some(d),
                _ => None,
            })
            .min()
    }
}
#[derive(Default)]
pub(super) struct Feedback {
    owner: Option<(Observation, Id)>,
    queue: Queue,
    wake: Option<(Instant, gpui_kit::Task<()>)>,
}

impl Feedback {
    // A just-admitted draft no longer needs its prompt. Drop it even if
    // it was waiting behind an overlay, without hiding unrelated results.
    pub(super) fn draft_admitted(&mut self) {
        self.queue.cards.retain(|c| c.line != Line::DRAFT);
    }

    pub(super) fn clear_if_away(&mut self, desk: &Desk, in_chat: bool) {
        if self.owner.as_ref().is_some_and(|(owner, chat)| {
            !in_chat || !owner.same_scope(desk) || *chat != desk.conversation_id()
        }) {
            self.queue.cards.clear();
            self.owner = None;
            self.wake = None;
        }
    }
}
impl Workbench {
    pub(super) fn flash(&mut self, line: Line, cx: &mut Context<Self>) {
        if self.read_denied || self.page != Page::Chat {
            return;
        }
        let f = &mut self.chat_panels.feedback;
        f.clear_if_away(&self.shown, true);
        f.owner.get_or_insert_with(|| {
            (
                Observation::capture(&self.shown),
                self.shown.conversation_id(),
            )
        });
        f.queue.push(line, Instant::now());
        cx.notify();
    }
    pub(super) fn transient_feedback(
        &mut self,
        compact: bool,
        short: bool,
        drawer: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let now = Instant::now();
        let state = &mut self.chat_panels.feedback;
        let q = &mut state.queue;
        q.layout(
            if drawer {
                0
            } else if compact || short {
                1
            } else {
                LIMIT
            },
            now,
        );
        let deadline = q.deadline();
        if deadline != state.wake.as_ref().map(|w| w.0) {
            state.wake = deadline.map(|d| {
                (
                    d,
                    cx.spawn(async move |this, cx| {
                        cx.background_executor()
                            .timer(d.saturating_duration_since(Instant::now()))
                            .await;
                        let _ = this.update(cx, |_, cx| cx.notify());
                    }),
                )
            });
        }
        if q.slots == 0 || q.cards.is_empty() {
            return None;
        }
        let mut stack = column()
            .absolute()
            .right(px(4.))
            .bottom(px(if self.follow_latest { 6. } else { 44. }))
            .max_w_full()
            .gap_1();
        for c in q.cards.iter().take(q.slots) {
            let (symbol, ink, text) = match c.line {
                Line::Done(msg) => (Icon::Check, colors().positive, msg),
                Line::Info(msg) => (Icon::Info, colors().info, msg),
            };
            let id = c.id;
            let mut card = row()
                .id(("feedback", id))
                .min_h(px(34.))
                .px_2()
                .gap(px(7.))
                .bg(rgb(colors().panel))
                .border_1()
                .border_color(rgb(colors().border))
                .rounded(px(7.))
                .shadow(crate::components::paper_shadow())
                .block_mouse_except_scroll()
                .on_hover(cx.listener(move |app, over: &bool, _, cx| {
                    if app
                        .chat_panels
                        .feedback
                        .queue
                        .hover(id, *over, Instant::now())
                    {
                        cx.notify();
                    }
                }))
                .child(icons::icon_at(symbol, ink, 14.))
                .child(
                    caption(text)
                        .text_color(rgb(colors().text))
                        .whitespace_normal(),
                );
            if c.count > 1 {
                card = card.child(caption(format!("×{}", c.count)));
            }
            card = card.child(
                control(("close-feedback", id))
                    .px_1()
                    .aria_label("关闭提示")
                    .child(icons::icon_at(Icon::Close, colors().muted, 13.))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.chat_panels.feedback.queue.close(id);
                        cx.notify();
                    })),
            );
            stack = stack.child(card);
        }
        Some(stack)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn admission_expires_the_draft_prompt_even_behind_a_drawer() {
        let now = Instant::now();
        for slots in 0..=2 {
            let mut f = Feedback::default();
            f.queue.push(Line::Done("已复制代码"), now);
            f.queue.push(Line::DRAFT, now);
            f.queue.layout(slots, now);
            f.draft_admitted();
            f.queue.layout(2, now);
            assert_eq!(f.queue.cards.len(), 1);
            assert_eq!(f.queue.cards[0].line, Line::Done("已复制代码"));
        }
    }

    #[test]
    fn repeat_while_hovering_keeps_one_card_and_resumes_only_after_leaving() {
        let t = Instant::now();
        let mut q = Queue::default();
        let msg = Line::Done("已复制");
        q.push(msg, t);
        q.layout(2, t);
        let id = q.cards[0].id;
        q.hover(id, true, t + Duration::from_secs(1));
        q.push(msg, t + Duration::from_secs(2));
        assert_eq!(q.cards.len(), 1);
        assert_eq!(q.cards[0].count, 2);
        q.layout(2, t + Duration::from_secs(11));
        assert_eq!(q.deadline(), None);
        q.hover(id, false, t + Duration::from_secs(12));
        let end = t + Duration::from_secs(15);
        assert_eq!(q.deadline(), Some(end));
        q.layout(2, end);
        assert!(q.cards.is_empty());
    }
    #[test]
    fn queued_status_gets_its_own_lifetime_and_rollover_never_drops_visible_items() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push(Line::Info("已移回草稿"), t);
        q.layout(1, t);
        let first = q.cards[0].id;
        for i in 1..=30 {
            q.push(Line::Done("已复制"), t + Duration::from_secs(i * 3));
        }
        q.layout(1, t);
        assert_eq!(q.cards.len(), 1 + WAITING);
        assert_eq!(q.cards[0].id, first);
        q.close(first);
        q.layout(1, t + Duration::from_secs(93));
        assert_eq!(q.deadline(), Some(t + Duration::from_secs(96)));
    }
    #[test]
    fn hiding_a_card_unpauses_it_with_only_its_remaining_time() {
        let t = Instant::now();
        let mut q = Queue::default();
        q.push(Line::Info("已插入"), t);
        q.layout(1, t);
        q.hover(q.cards[0].id, true, t + Duration::from_secs(3));
        q.layout(0, t + Duration::from_secs(7));
        q.layout(1, t + Duration::from_secs(90));
        assert_eq!(q.deadline(), Some(t + Duration::from_secs(91)));
    }
}
