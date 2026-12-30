//! The scroll handle indexes immediate children, not SDK messages.
//! Navigation pairs and local-note receipts each take a single row.
use super::*;

use gpui_kit::base::text::{RangeHighlight, TextView, TextViewState};
use std::{collections::HashMap, ops::Range};

type View = (Arc<Anchor>, Entity<TextViewState>);

// Hand a running parser to the exact reply it was rendering. Starting an
// empty parser at settlement briefly shrinks long messages to zero height
// and the outer ScrollHandle then clamps the reader back to the beginning.
#[derive(PartialEq)]
struct StreamKey {
    chat: Id,
    scope: Id,
    turn: Id,
}

#[derive(Default)]
pub(super) struct Streaming(RefCell<Option<(StreamKey, Entity<TextViewState>)>>);

impl Streaming {
    fn key(&self, app: &Workbench, turn: Id) -> StreamKey {
        StreamKey {
            chat: app.shown.conversation_id(),
            scope: app.shown.scope,
            turn,
        }
    }
    pub(super) fn reader(
        &self,
        app: &Workbench,
        turn: Id,
        text: &str,
        cx: &mut Context<Workbench>,
    ) -> TextView {
        let key = self.key(app, turn);
        let mut slot = self.0.borrow_mut();
        if slot.as_ref().is_some_and(|(k, _)| k != &key) {
            *slot = None;
        }
        let (_, state) =
            slot.get_or_insert_with(|| (key, cx.new(|cx| TextViewState::markdown("", cx))));
        let animate = app.chat_panels.motion.animate;
        state.update(cx, |s, cx| {
            s.set_motion(motion::motion(animate));
            s.set_text(&rich_text::stream_source(text), cx);
        });
        rich_text::reader(TextView::new(state)).motion(motion::motion(animate))
    }
    fn settle(&self, app: &Workbench, index: usize) -> Option<Entity<TextViewState>> {
        if app.live.is_some() || app.shown.messages.len() != index + 1 {
            return None;
        }
        let (key, state) = self.0.borrow_mut().take()?;
        let receipt = app.last_turn.as_ref().filter(|r| r.delivered)?;
        // Navigation records can disappear during archival. A row number
        // is not an identity. The receipt is always tied to the unique turn.
        (key == self.key(app, receipt.id)).then_some(state)
    }
    pub(super) fn clear(&self) {
        self.0.borrow_mut().take();
    }
}

/// A retained handle into GPUI's rendered text. Search and selection use the
/// exact offsets of the view, including CJK breaks, tables and repeated words.
#[derive(Default)]
pub(super) struct Views(RefCell<HashMap<usize, View>>);
impl Views {
    pub(super) fn for_reply(&self, key: &Anchor) -> Option<Entity<TextViewState>> {
        self.0
            .borrow()
            .get(&key.index)
            .filter(|(k, _)| k.as_ref() == key)
            .map(|(_, v)| v.clone())
    }
    pub(super) fn retain(&self, app: &Workbench) {
        self.0.borrow_mut().retain(|_, (key, _)| key.matches(app));
    }

    pub(super) fn key(&self, index: usize, app: &Workbench) -> Option<Arc<Anchor>> {
        self.0
            .borrow()
            .get(&index)
            .filter(|(key, _)| key.matches(app))
            .map(|(key, _)| key.clone())
    }

    pub(super) fn reader(
        &self,
        key: &Arc<Anchor>,
        source: &str,
        app: &Workbench,
        cx: &mut Context<Workbench>,
    ) -> TextView {
        let mut views = self.0.borrow_mut();
        let (_, state) = views.entry(key.index).or_insert_with(|| {
            let text = if key.user {
                rich_text::written_source(source)
            } else if let Some(report) = omp_report::display(&app.shown.messages, key.index) {
                report
            } else {
                rich_text::display_source(source)
            };
            let streaming = &app.chat_panels.transcript.streaming;
            let state = if !key.user
                && key.actor.is_some()
                && let Some(view) = streaming.settle(app, key.index)
            {
                view.update(cx, |s, cx| {
                    s.set_motion(motion::motion(false));
                    s.set_text(&text, cx);
                });
                view
            } else {
                cx.new(|cx| TextViewState::markdown(&text, cx))
            };
            (key.clone(), state)
        });
        let history = app.history.clone();
        rich_text::reader(TextView::new(state)).on_reveal(move |line, w, _| {
            // on_reveal reports window coordinates after layout. Move the
            // enclosing scroll area only if the actual matching line is hidden.
            let area = history.bounds();
            if area.size.height <= px(0.) {
                return;
            }
            let old = history.offset();
            let target = area.origin.y + area.size.height * 0.3;
            let mut offset = old;
            offset.y = (old.y + target - line.origin.y).clamp(-history.max_offset().y, px(0.));
            if (offset.y - old.y).abs() > px(0.5) {
                history.set_offset(offset);
                w.refresh();
            }
        })
    }
}

pub(super) struct Find {
    target: std::cell::Cell<Option<usize>>,
    field: Entity<InputState>,
    count: usize,
    cursor: usize,
    index: Option<usize>,
    marked: Option<Entity<TextViewState>>,
    snippet: String,
}
impl Find {
    pub(super) fn index(&self) -> Option<usize> {
        self.index
    }
    fn unmark(&mut self, cx: &mut App) {
        if let Some(view) = self.marked.take() {
            view.update(cx, |v, cx| v.clear_range_highlights(cx));
        }
    }
}

pub(in crate::desk::ui::chat) fn excerpt(text: &str, offset: usize) -> String {
    let cleaned = handoff::excerpt_source(text);
    let text = cleaned.as_ref();
    let before = &text[..offset];
    let start = before.char_indices().rev().nth(12).map_or(0, |(i, _)| i);
    let line = text[start..].chars().take(68).collect::<String>();
    format!(
        "{}{}{}",
        if start > 0 { "…" } else { "" },
        line.split_whitespace().collect::<Vec<_>>().join(" "),
        if start + line.len() < text.len() {
            "…"
        } else {
            ""
        }
    )
}

/// Retain only a count per message, even for a one-letter query in a long log.
fn occurrences(text: &str, lower_query: &str, nth: usize) -> (usize, Option<Range<usize>>) {
    if lower_query.trim().is_empty() {
        return (0, None);
    }
    let mut span = None;
    let folded;
    let text = if lower_query.bytes().any(|b| b.is_ascii_lowercase()) {
        folded = text.to_ascii_lowercase();
        folded.as_str()
    } else {
        text
    };
    let n = text
        .match_indices(lower_query)
        .enumerate()
        .inspect(|(i, (at, _))| {
            if *i == nth {
                span = Some(*at..*at + lower_query.len())
            }
        })
        .count();
    (n, span)
}

impl Workbench {
    pub(in crate::desk) fn find_in_chat_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        control("transcript-find")
            .debug_selector(|| "transcript-find".into())
            .child(icon(Icon::Find, colors().subtle))
            .tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new("查找当前会话正文  Ctrl Shift F")
                    .build(w, cx)
            })
            .on_click(cx.listener(|app, _, w, cx| app.find_in_chat(w, cx)))
    }
    pub(in crate::desk) fn find_in_chat(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat || self.read_denied || self.chat_input_composing(cx) {
            return;
        }
        self.chat_panels.transcript.clear_quote_mark(cx);
        if let Some(f) = &self.chat_panels.transcript.find {
            f.field.update(cx, |s, cx| s.focus(w, cx));
            return;
        }
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("查找会话正文"));
        cx.subscribe_in(&field, w, |app, field, event: &InputEvent, _, cx| {
            if !app
                .chat_panels
                .transcript
                .find
                .as_ref()
                .is_some_and(|f| &f.field == field)
                || field.read(cx).is_composing()
            {
                return;
            }
            match event {
                InputEvent::Change => app.step_match(0, cx),
                InputEvent::PressEnter { shift, .. } => {
                    app.step_match(if *shift { -1 } else { 1 }, cx)
                }
                _ => {}
            }
        })
        .detach();
        field.update(cx, |s, cx| s.focus(w, cx));
        self.chat_panels.transcript.find = Some(Find {
            target: Default::default(),
            field,
            count: 0,
            index: None,
            marked: None,
            cursor: 0,
            snippet: String::new(),
        });
        cx.notify()
    }
    pub(in crate::desk::ui::chat) fn find_at(
        &mut self,
        index: usize,
        query: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.chat_input_composing(cx)
            || self
                .chat_panels
                .transcript
                .find
                .as_ref()
                .is_some_and(|f| f.field.read(cx).is_composing())
        {
            return;
        }
        self.find_in_chat(w, cx);
        if let Some(f) = &self.chat_panels.transcript.find {
            f.field
                .update(cx, |s, cx| s.set_value(query.to_owned(), w, cx));
            f.target.set(Some(index));
            cx.notify();
        }
    }
    // Wait for the target conversation's row indices and rendered Markdown.
    // A callback from an old editor may never change the new one's scroll.
    pub(super) fn resolve_pending_find(&self, cx: &mut Context<Self>) {
        let Some(f) = &self.chat_panels.transcript.find else {
            return;
        };
        let Some(index) = f.target.take() else { return };
        let field = f.field.clone();
        let view = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = view.update(cx, |app, cx| {
                if app
                    .chat_panels
                    .transcript
                    .find
                    .as_ref()
                    .is_some_and(|f| f.field == field)
                {
                    app.locate_match(0, Some(index), cx);
                }
            });
        });
    }
    fn step_match(&mut self, delta: isize, cx: &mut Context<Self>) {
        self.locate_match(delta, None, cx);
    }
    fn locate_match(&mut self, delta: isize, target: Option<usize>, cx: &mut Context<Self>) {
        if self.page != Page::Chat || self.read_denied {
            return;
        }
        let state = &self.chat_panels.transcript;
        let Some(f) = &state.find else { return };
        let needle = f.field.read(cx).value().trim().to_ascii_lowercase();
        let views = state.views.0.borrow();
        let rows = state.rows.borrow();
        let locate = |i: usize, nth: usize| {
            let m = self.shown.messages.get(i)?;
            let view = views
                .get(&i)
                .filter(|(k, _)| k.matches(self))
                .map(|(_, v)| v.clone());
            let rendered = view.as_ref().map(|v| v.read(cx).rendered_text());
            let interruption;
            let text = if let Some(rendered) = &rendered {
                rendered.as_str()
            } else if self.chat_details {
                &m.text
            } else if m.user {
                request_text(&m.text)
            } else {
                interruption = interruption_text(m, false, false).or_else(|| {
                    omp_report::display(&self.shown.messages, i).map(std::borrow::Cow::Owned)
                });
                interruption
                    .as_deref()
                    .unwrap_or_else(|| reply_text(m.actor.as_deref(), &m.text))
            };
            let (count, hit) = occurrences(text, &needle, nth);
            Some((
                count,
                hit.map(|range| (excerpt(text, range.start), view, range)),
            ))
        };
        let mut counts = Vec::new();
        let mut count = 0;
        if !needle.is_empty() {
            for &(i, row) in rows.iter() {
                if let Some((n, _)) = locate(i, usize::MAX)
                    && n > 0
                {
                    counts.push((i, row, count));
                    count += n;
                }
            }
        }
        let cursor = if let Some(target) = target {
            counts
                .iter()
                .find(|(i, _, _)| *i == target)
                .map_or(0, |(_, _, n)| *n)
        } else if count == 0 || delta == 0 {
            0
        } else {
            (f.cursor as isize + delta).rem_euclid(count as isize) as usize
        };
        let active = counts
            .into_iter()
            .rev()
            .find(|&(_, _, n)| n <= cursor)
            .and_then(|(i, row, start)| {
                let (excerpt, view, range) = locate(i, cursor - start)?.1?;
                Some((i, row, excerpt, view, range))
            });
        drop(views);
        drop(rows);
        let Some(f) = &mut self.chat_panels.transcript.find else {
            return;
        };
        f.unmark(cx);
        f.cursor = cursor;
        f.count = count;
        f.index = None;
        f.snippet.clear();
        if let Some((i, row, snippet, view, range)) = active {
            f.index = Some(i);
            f.snippet = snippet;
            self.follow_latest = false;
            self.chat_panels.motion.stop();
            self.history.scroll_to_top_of_item(row);
            if let Some(v) = view {
                v.update(cx, |s, cx| {
                    let _ = s.set_range_highlights(
                        [RangeHighlight::new(
                            range.clone(),
                            rgb(colors().amber).opacity(0.35),
                        )],
                        cx,
                    );
                    let _ = s.reveal_range(range, cx);
                });
                f.marked = Some(v);
            }
        }
        cx.notify();
    }
    /// The desktop's Back action is captured before the child key event.
    /// Closing search must neither stop a live turn nor leave the conversation.
    pub(in crate::desk::ui::chat) fn dismiss_transcript_find(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(f) = self.chat_panels.transcript.find.as_ref() else {
            return false;
        };
        if f.field.read(cx).is_composing() {
            cx.propagate();
            return true;
        }
        if let Some(mut f) = self.chat_panels.transcript.find.take() {
            f.unmark(cx);
        }
        self.input.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
        true
    }
    pub(in crate::desk::ui::chat) fn transcript_search(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.read_denied {
            return None;
        }
        let f = self.chat_panels.transcript.find.as_ref()?;
        let count = if f.count == 0 {
            "0".to_string()
        } else {
            format!("{} / {}", f.cursor + 1, f.count)
        };
        let mut bar = row()
            .flex_none()
            .gap_1()
            .child(div().flex_1().min_w_0().child(Input::new(&f.field)))
            .child(caption(count));
        for (d, id, svg) in [
            (-1, "previous-hit", Icon::Left),
            (1, "next-hit", Icon::Right),
        ] {
            bar = bar.child(
                control(id)
                    .px_1()
                    .child(icon(svg, colors().muted))
                    .on_click(cx.listener(move |app, _, _, cx| app.step_match(d, cx))),
            );
        }
        let field = f.field.clone();
        let mut panel = column()
            .flex_none()
            .pt_2()
            .pb_1()
            .gap_2()
            .capture_key_down(cx.listener(move |app, e: &gpui_kit::KeyDownEvent, w, cx| {
                if e.keystroke.key == "escape" && !field.read(cx).is_composing() {
                    cx.stop_propagation();
                    app.dismiss_transcript_find(w, cx);
                }
            }))
            .child(
                bar.child(
                    control("close-transcript-find")
                        .px_1()
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.dismiss_transcript_find(w, cx);
                        })),
                ),
            );
        if !f.snippet.is_empty() {
            panel = panel.child(
                caption(f.snippet.clone())
                    .px_2()
                    .line_height(px(20.))
                    .truncate()
                    .text_color(rgb(colors().subtle)),
            )
        }
        Some(panel)
    }
}

#[test]
fn excerpt_skips_blank_queries_and_respects_utf8() {
    assert_eq!(occurrences("任意😀", "  ", 0), (0, None));
    let text = "字幕 A\nB 🎬a\nb";
    let (count, span) = occurrences(text, "a\nb", 1);
    assert_eq!(count, 2);
    assert_eq!(&text[span.unwrap()], "a\nb");
    assert_eq!(excerpt("字幕 A\nB", 7), "字幕 A B");
    assert!(excerpt(&("🎬".repeat(20) + "潮汐"), 80).starts_with('…'));
}
