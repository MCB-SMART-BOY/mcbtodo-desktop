//! Reply excerpts stay local. The prompt contains only visible Markdown.
//! Adapted from e-agent b5b6c93, e-runtime/src/reply_citations.rs.
//! Copyright (c) 2026 Koiro(gloridifice). MIT, see THIRD-PARTY-NOTICES.md.
use super::*;
use gpui_kit::base::text::RangeHighlight;
use std::ops::Range;
const MAX_SELECTED_BYTES: usize = 4096;
const CONTEXT_CHARS: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Citation {
    start: usize,
    before: String,
    selected: String,
    after: String,
}

impl Citation {
    fn snapshot(text: &str, range: Range<usize>, code: bool) -> Option<Self> {
        let selected = text.get(range.clone())?;
        if selected.trim().is_empty() || selected.len() > MAX_SELECTED_BYTES {
            return None;
        }
        let left = &text[..range.start];
        let right = &text[range.end..];
        let (left, right) = if code {
            (
                left.rmatch_indices('\n')
                    .nth(3)
                    .map_or(left, |(i, _)| &left[i + 1..]),
                right
                    .match_indices('\n')
                    .nth(3)
                    .map_or(right, |(i, _)| &right[..i]),
            )
        } else {
            (
                left.rsplit_once("\n\n").map_or(left, |(_, p)| p),
                right.split_once("\n\n").map_or(right, |(p, _)| p),
            )
        };
        let citation = Self {
            start: range.start,
            before: left[left
                .char_indices()
                .rev()
                .nth(CONTEXT_CHARS - 1)
                .map_or(0, |(i, _)| i)..]
                .into(),
            selected: selected.into(),
            after: right[..right
                .char_indices()
                .nth(CONTEXT_CHARS)
                .map_or(right.len(), |(i, _)| i)]
                .into(),
        };
        citation.valid().then_some(citation)
    }

    fn valid(&self) -> bool {
        !self.selected.trim().is_empty()
            && self.selected.len() <= MAX_SELECTED_BYTES
            && self.before.chars().count() <= CONTEXT_CHARS
            && self.after.chars().count() <= CONTEXT_CHARS
            && self.start.checked_add(self.selected.len()).is_some()
    }

    fn locate(&self, text: &str) -> Option<Range<usize>> {
        let matches = |start: usize| {
            let end = start.checked_add(self.selected.len())?;
            (text.get(start..end)? == self.selected
                && text[..start].ends_with(&self.before)
                && text[end..].starts_with(&self.after))
            .then_some(start..end)
        };
        if let Some(range) = matches(self.start) {
            return Some(range);
        }
        let mut hits = text.char_indices().filter_map(|(start, _)| matches(start));
        let only = hits.next()?;
        hits.next().is_none().then_some(only)
    }
}

#[derive(Clone)]
pub(in crate::desk::ui::chat) struct Origin {
    key: Arc<Anchor>,
    excerpt: Option<Citation>,
}

impl Origin {
    pub(super) fn capture(
        app: &Workbench,
        key: Arc<Anchor>,
        selected: Option<&TextViewSelection>,
        cx: &App,
    ) -> Self {
        let excerpt = selected.and_then(|pick| {
            let state = &app.chat_panels.transcript;
            let view = state.views.for_reply(&key)?;
            let rendered = view.read(cx).rendered_text();
            let text = rendered.as_str();
            let mapped = pick
                .source_range
                .clone()
                .and_then(|r| rendered.range_for_source(r))
                .and_then(|r| text.get(r.clone())?.find(&pick.text).map(|p| r.start + p));
            let start = mapped.or_else(|| {
                let first = text.find(&pick.text)?;
                (text.rfind(&pick.text) == Some(first)).then_some(first)
            })?;
            Citation::snapshot(
                text,
                start..start + pick.text.len(),
                pick.text.contains('\n'),
            )
        });
        Self { key, excerpt }
    }

    pub(in crate::desk::ui::chat) fn show(
        &self,
        app: &mut Workbench,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        if !self.key.matches(app) {
            app.error = Some("原回复已变化，无法定位。引文仍可编辑。".into());
            cx.notify();
            return;
        }
        if app.input.read(cx).is_composing() {
            return;
        }
        app.dismiss_transcript_find(w, cx);
        let state = &mut app.chat_panels.transcript;
        let Some((_, row)) = state
            .rows
            .borrow()
            .iter()
            .find(|(i, _)| *i == self.key.index)
            .copied()
        else {
            return;
        };
        app.follow_latest = false;
        app.chat_panels.motion.stop();
        app.history.scroll_to_top_of_item(row);
        state.clear_quote_mark(cx);
        if let Some(view) = state.views.for_reply(&self.key)
            && let Some(range) = self
                .excerpt
                .as_ref()
                .and_then(|e| e.locate(view.read(cx).rendered_text().as_str()))
        {
            view.update(cx, |s, cx| {
                let _ = s.set_range_highlights(
                    [RangeHighlight::new(
                        range.clone(),
                        rgb(colors().amber).opacity(0.35),
                    )],
                    cx,
                );
                let _ = s.reveal_range(range, cx);
            });
            let ticket = Id::new_v4();
            state.flashed = Some((ticket, view));
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(2200))
                    .await;
                let _ = this.update(cx, |app, cx| {
                    let state = &mut app.chat_panels.transcript;
                    if state.flashed.as_ref().is_some_and(|(id, _)| *id == ticket) {
                        state.clear_quote_mark(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        cx.notify();
    }
}

impl State {
    pub(super) fn clear_quote_mark(&mut self, cx: &mut App) {
        if let Some((_, view)) = self.flashed.take() {
            view.update(cx, |s, cx| s.clear_range_highlights(cx));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citation_uses_the_actual_position_among_duplicate_chinese_phrases() {
        let text = "先移一帧。后移一帧。";
        let at = text.rfind("移一帧").unwrap();
        let c = Citation::snapshot(text, at..at + "移一帧".len(), false).unwrap();
        assert_eq!(c.locate(text), Some(at..at + "移一帧".len()));
        assert_eq!(
            c.locate(&format!("前言\n\n{text}")),
            Some(at + 8..at + 8 + "移一帧".len())
        );
        assert_eq!(c.locate("先移一帧。"), None);
        assert_eq!(c.locate(&format!("x{text}\n\n{text}")), None);
        assert!(Citation::snapshot(text, 1..5, false).is_none());
        assert!(Citation::snapshot(text, 0..usize::MAX, false).is_none());
    }

    #[test]
    fn quotation_excludes_neighboring_paragraphs_and_unbounded_passages() {
        let src = "私密\n\n拍摄①②③完成\n\n其他";
        let i = src.find('①').unwrap();
        let c = Citation::snapshot(src, i..i + 9, false).unwrap();
        assert_eq!(
            (c.before.as_str(), c.selected.as_str(), c.after.as_str()),
            ("拍摄", "①②③", "完成")
        );
        assert!(Citation::snapshot(&"x".repeat(4097), 0..4097, true).is_none());
        let src = "0\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10";
        let c = Citation::snapshot(src, 10..11, true).unwrap();
        assert_eq!(c.before, "2\n3\n4\n");
        assert_eq!(c.after, "\n6\n7\n8");
    }
}
