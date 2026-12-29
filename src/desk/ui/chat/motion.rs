//! Append-only ink and interruptible scrolling adapted from e-agent b5b6c93,
//! crates/e-desktop/src/{ui/paging.rs,content/reveal.rs}. Copyright (c) 2026
//! Koiro(gloridifice). MIT option in THIRD-PARTY-NOTICES.md.
use super::*;
use gpui_kit::base::text::TextViewMotion;
use gpui_kit::{Pixels, ScrollHandle};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Paging {
    remaining: f32,
    last: Option<Instant>,
}
impl Paging {
    fn active(&self) -> bool {
        self.remaining != 0.
    }
    fn cancel(&mut self) {
        *self = Self::default();
    }

    // GPUI reports a negative offset. Bound again every frame because both
    // the composer and streaming transcript can reflow during a page move.
    fn page(&mut self, height: f32, direction: f32, top: f32, max: f32, now: Instant) {
        let step = height * direction * 0.9;
        if step * self.remaining <= 0. {
            self.cancel();
        }
        self.remaining = (self.remaining + step).clamp((-max - top).min(0.), (-top).max(0.));
        if self.active() {
            self.last.get_or_insert(now);
        }
    }
    fn advance(&mut self, top: f32, max: f32, now: Instant, reduced: bool) -> f32 {
        let Some(last) = self.last.replace(now) else {
            self.cancel();
            return top;
        };
        let target = (top + self.remaining).clamp(-max.max(0.), 0.);
        let dt = now.saturating_duration_since(last).as_secs_f32();
        self.remaining = (target - top) * (-15. * dt).exp();
        if reduced || self.remaining.abs() < 0.5 {
            self.cancel();
        }
        target - self.remaining
    }
}

#[derive(Default)]
struct Ink {
    previous: Option<Id>,
}
impl Ink {
    fn observe(&mut self, turn: Option<Id>, following: bool, reduced: bool) -> bool {
        let next = turn.filter(|_| following && !reduced);
        let animate = next.is_some() && next == self.previous;
        self.previous = next;
        animate
    }
}
pub(super) fn motion(animate: bool) -> TextViewMotion {
    let motion = TextViewMotion::default();
    if !animate {
        return motion;
    }
    // One clock per incoming batch, no per-character delay.
    motion
        .with_stream_fade(Duration::from_millis(120))
        .with_stream_fade_easing(gpui_kit::base::motion::Easing::Custom(std::rc::Rc::new(
            |t| {
                let steps = 120. / 33.;
                let fraction = if t >= 1. {
                    1.
                } else {
                    (t * steps).floor() / steps
                };
                1. - (1. - fraction).powi(2)
            },
        )))
}

#[derive(Default)]
pub(super) struct Motion {
    page: Paging,
    ink: Ink,
    pub(super) animate: bool,
    paused: std::rc::Rc<std::cell::Cell<Option<Paused>>>,
}
#[derive(Clone, Copy)]
struct Paused {
    turn: Id,
    top: Pixels,
    height: Pixels,
}
impl Motion {
    pub(super) fn stop(&mut self) {
        *self = Self::default();
    }

    // Once the reader is inside a streaming answer, keep that local
    // coordinate through archival. The final exchange may drop command
    // receipts above it, and parsing the last batch can take another frame.
    pub(super) fn preserve(
        &self,
        body: Stateful<Div>,
        history: &ScrollHandle,
        turn: Id,
        live: bool,
        parsing: bool,
    ) -> Stateful<Div> {
        let paused = self.paused.clone();
        let history = history.clone();
        let mut body = body.relative();
        if !live {
            let Some(old) = paused.take().filter(|old| old.turn == turn) else {
                return body;
            };
            if parsing {
                body = body.min_h(old.height);
            }
            return body.child(
                gpui_kit::canvas(
                    |_, _, _| (),
                    move |bounds, _, w, _| {
                        let mut point = history.offset();
                        let shift = old.top - bounds.top();
                        let y = (point.y + shift).clamp(-history.max_offset().y, px(0.));
                        if (y - point.y).abs() >= px(0.5) {
                            point.y = y;
                            history.set_offset(point);
                            w.refresh();
                        }
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            );
        }
        body.child(
            gpui_kit::canvas(
                |_, _, _| (),
                move |bounds, _, _, _| {
                    let top = history.bounds().top();
                    paused.set(
                        (bounds.top() <= top && bounds.bottom() > top).then_some(Paused {
                            turn,
                            top: bounds.top(),
                            height: bounds.size.height,
                        }),
                    );
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        )
    }
}

impl Workbench {
    pub(in crate::desk) fn reset_history_motion(&mut self) {
        self.chat_panels.motion.stop();
    }
    pub(in crate::desk::ui) fn scroll_history(&mut self, direction: f32, cx: &mut Context<Self>) {
        if self.page != Page::Chat
            || self.task_center_active()
            || self.settings.is_some()
            || self.weekly.is_open()
        {
            return;
        }
        cx.stop_propagation();
        let view = &self.history;
        let top = view.offset().y.into();
        let max = view.max_offset().y.into();
        let page = &mut self.chat_panels.motion.page;
        page.page(
            view.bounds().size.height.into(),
            direction,
            top,
            max,
            Instant::now(),
        );
        if page.active() {
            self.follow_latest = false;
        } else {
            self.follow_latest = top + max <= 1.;
            self.unread_reply &= !self.follow_latest;
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn tick_transcript(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat
            || self.task_center_active()
            || self.read_denied
            || self.offline.is_some()
            || self.settings.is_some()
            || self.weekly.is_open()
            || self.chat_drawer(w).is_some()
            || self.lookup.is_some()
            || self.routing_chat()
        {
            self.chat_panels.motion.stop();
            return;
        }
        let state = &mut self.chat_panels.motion;
        if state.page.active() {
            let mut offset = self.history.offset();
            let max: f32 = self.history.max_offset().y.into();
            let next = state
                .page
                .advance(offset.y.into(), max, Instant::now(), cx.reduce_motion());
            offset.y = px(next);
            self.history.set_offset(offset);
            if state.page.active() {
                w.request_animation_frame();
            } else {
                self.follow_latest = next + max <= 1.;
                self.unread_reply &= !self.follow_latest;
            }
        }
        let turn = self
            .live
            .as_ref()
            .filter(|r| r.message.is_some() && !r.stopping && r.approval.is_none())
            .map(|r| r.id);
        state.animate = state.ink.observe(
            turn,
            self.follow_latest && !self.chat_details,
            cx.reduce_motion(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_repeat_extends_the_target_but_a_reverse_starts_at_the_visible_position() {
        let now = Instant::now();
        let mut p = Paging::default();
        p.page(100., 1., -500., 1000., now);
        assert_eq!(p.remaining, 90.);
        let now = now + Duration::from_millis(200);
        let shown = p.advance(-500., 1000., now, false);
        assert!((-415. ..-414.).contains(&shown));
        p.page(100., 1., shown, 1000., now);
        assert!((p.remaining - (90. + (-410. - shown))).abs() < 0.01);
        p.page(100., -1., shown, 1000., now);
        assert_eq!(p.remaining, -90.);
        assert_eq!(p.advance(shown, 1000., now, true), shown - 90.);
        assert!(!p.active());
    }
    #[test]
    fn changing_layout_or_stopping_a_scroll_never_overshoots_or_keeps_moving() {
        let now = Instant::now();
        let mut p = Paging::default();
        p.page(700., -1., -25., 800., now);
        assert_eq!(
            p.advance(-25., 88., now + Duration::from_secs(1), false),
            -88.
        );
        assert!(!p.active());
        p.page(500., 1., -70., 90., now);
        p.cancel();
        assert_eq!(
            p.advance(-50., 80., now + Duration::from_millis(35), false),
            -50.
        );
        p.page(500., 1., -70., 90., now);
        assert_eq!(p.advance(-70., 90., now, true), 0.);
    }
    #[test]
    fn live_ink_never_replays_a_history_entry_or_slows_the_reader() {
        let mut ink = Ink::default();
        let a = Id::new_v4();
        let b = Id::new_v4();
        assert!(!ink.observe(Some(a), true, false));
        assert!(ink.observe(Some(a), true, false));
        assert!(!ink.observe(Some(a), false, false));
        assert!(!ink.observe(Some(a), true, false));
        assert!(ink.observe(Some(a), true, false));
        assert!(!ink.observe(Some(b), true, false));
        assert!(!ink.observe(Some(b), true, true));
        assert!(!ink.observe(None, true, false));
        assert!(!ink.observe(Some(a), true, false));
        assert_eq!(motion(false).stream_fade(), Duration::ZERO);
        assert_eq!(motion(true).stream_fade(), Duration::from_millis(120));
    }
}
