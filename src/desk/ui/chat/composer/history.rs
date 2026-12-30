//! Local recall. No transcript, expanded attachment or provider history is imported.
//! Adapted under MIT from gloridifice/e-agent b5b6c93f9e875ae1fcac82ddbde653b226368c60,
//! crates/e-frontend/src/composer.rs and crates/e-desktop/src/ui/composer.rs.
//! Copyright (c) 2026 Koiro(gloridifice). See THIRD-PARTY-NOTICES.md.

use super::{Entity, TextareaState};
use std::{collections::VecDeque, ops::Range};

#[derive(Clone, Copy, Default)]
enum HistoryNavigation {
    #[default]
    Editing,
    Armed {
        up: bool,
    },
    Browsing,
}

impl HistoryNavigation {
    fn browsing(self) -> bool {
        matches!(self, Self::Browsing)
    }

    // Only after visual movement and completion have declined the key.
    fn step(&mut self, up: bool, empty: bool, repeat: bool) -> bool {
        if repeat {
            return false;
        }
        if empty || self.browsing() || matches!(*self, Self::Armed { up: prev } if prev == up) {
            *self = Self::Browsing;
            true
        } else {
            *self = Self::Armed { up };
            false
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Snapshot {
    pub text: String,
    pub selection: Range<usize>,
    pub reversed: bool,
}

impl Snapshot {
    pub fn caret(text: String, at: usize) -> Self {
        Self {
            text,
            selection: at..at,
            reversed: false,
        }
    }
}

pub(super) type History = Recall<Entity<TextareaState>>;

struct Visit {
    index: usize,
    // Down must return to the unsent draft, even after a background send.
    end: usize,
    draft: Snapshot,
}

pub(super) struct Recall<E> {
    entries: VecDeque<Snapshot>,
    visit: Option<Visit>,
    // One per browsing conversation, never part of a recorded snapshot.
    saved_editor: Option<E>,
    navigation: HistoryNavigation,
    // A move, mouse click or edit cancels a pending double press.
    cursor: Option<usize>,
}

impl<E> Default for Recall<E> {
    fn default() -> Self {
        Self {
            entries: VecDeque::new(),
            visit: None,
            saved_editor: None,
            navigation: HistoryNavigation::Editing,
            cursor: None,
        }
    }
}

impl<E> Recall<E> {
    pub fn record(&mut self, input: Snapshot) {
        self.reset();
        self.record_queued(input);
    }

    // Record a separately accepted entry without replacing the editor the
    // user is looking at, or moving its original history boundary.
    pub fn record_queued(&mut self, input: Snapshot) {
        if input.text.trim().is_empty() || input.text.len() > 64 * 1024 {
            return;
        }
        if self.entries.len() >= 100 {
            let mut remove = 0;
            if let Some(visit) = &mut self.visit {
                if visit.index == 0 {
                    // Preserve the displayed item when it is the oldest.
                    remove = 1;
                } else {
                    visit.index -= 1;
                }
                if remove < visit.end {
                    visit.end -= 1;
                }
            }
            self.entries.remove(remove);
        }
        self.entries.push_back(input);
    }

    // Only explicitly entered, single-line prompts from this editor's own history.
    // Never turn recalling a prefix into an attachment or a slash command.
    pub fn continuation(&self, prefix: &str) -> Option<&str> {
        let trimmed = prefix.trim_start();
        if self.visit.is_some()
            || trimmed.chars().take(2).count() < 2
            || trimmed.starts_with(['/', '@', '$'])
            || prefix.contains(['\n', '\r'])
        {
            return None;
        }
        self.entries
            .iter()
            .rev()
            .map(|item| item.text.as_str())
            .find(|candidate| {
                candidate.len() > prefix.len()
                    && candidate.len() <= 512
                    && candidate.starts_with(prefix)
                    && !candidate.chars().any(char::is_control)
            })
    }

    pub fn reset(&mut self) {
        self.navigation = HistoryNavigation::Editing;
        self.cursor = None;
        self.visit = None;
        self.saved_editor = None;
    }

    // Called only when an arrow produced a replacement. A true result means
    // the original editor is back, so the caller must not reset its undo stack.
    pub fn exchange_editor(&mut self, active: &mut E, new: impl FnOnce() -> E) -> bool {
        if self.visit.is_some() {
            if self.saved_editor.is_none() {
                self.saved_editor = Some(std::mem::replace(active, new()));
            }
        } else if let Some(original) = self.saved_editor.take() {
            *active = original;
            return true;
        }
        false
    }

    // A click can cancel the second arrow press. It is never a text edit.
    pub fn disarm(&mut self) {
        if matches!(self.navigation, HistoryNavigation::Armed { .. }) {
            self.navigation = HistoryNavigation::Editing;
            self.cursor = None;
        }
    }

    // The caret is free to move while inspecting a recalled entry. Compare
    // actual text as well: set_value (including a successful send clearing
    // the editor) does not emit InputEvent::Change.
    fn recalled_draft<T: ?Sized>(&self, visible: &T) -> Option<&Snapshot>
    where
        String: PartialEq<T>,
    {
        let visit = self.visit.as_ref()?;
        (self.entries[visit.index].text.eq(visible)).then_some(&visit.draft)
    }

    // Check for a visit before touching the rope. Even on a visit, compare
    // chunks directly so the return button never needs a flattened document.
    pub(super) fn parked_draft(&self, visible: &gpui_kit::component::input::Rope) -> Option<&str> {
        self.recalled_draft(visible)
            .map(|draft| draft.text.as_str())
    }

    pub fn browsing(&self, visible: &str) -> bool {
        self.recalled_draft(visible).is_some()
    }

    /// Leave a visit without walking any more of the previous recipient's
    /// history. Keep the parked editor until the caller swaps it back.
    pub fn resume(&mut self, visible: &str) -> Option<Snapshot> {
        self.recalled_draft(visible)?;
        self.navigation = Default::default();
        self.cursor = None;
        self.visit.take().map(|v| v.draft)
    }

    pub fn draft_text<'a>(&'a self, visible: &'a str) -> &'a str {
        self.recalled_draft(visible)
            .map_or(visible, |draft| draft.text.as_str())
    }

    // None propagates to native navigation. Some(None) consumes the key without moving.
    pub fn arrow(
        &mut self,
        up: bool,
        current: Snapshot,
        repeat: bool,
        at_edge: bool,
    ) -> Option<Option<Snapshot>> {
        let caret = current.selection.end;
        if self.visit.is_some() && !self.browsing(&current.text) {
            self.reset();
        }
        if self.cursor != Some(caret) || !current.selection.is_empty() {
            self.disarm();
            self.cursor = None;
        }
        if self.entries.is_empty()
            || !current.selection.is_empty()
            || !(at_edge || self.navigation.browsing() && self.cursor.is_some())
        {
            self.disarm();
            return None;
        }
        self.cursor = Some(caret);
        if !self.navigation.step(up, current.text.is_empty(), repeat) {
            return Some(None);
        }
        let end = self.visit.as_ref().map_or(self.entries.len(), |v| v.end);
        let index = self.visit.as_ref().map_or(end, |v| v.index);
        if up && index == 0 {
            return Some(None);
        }
        if !up && index + 1 >= end {
            self.navigation = Default::default();
            return Some(self.visit.take().map(|v| v.draft));
        }
        let next = if up { index - 1 } else { index + 1 };
        if let Some(visit) = &mut self.visit {
            visit.index = next;
        } else {
            self.visit = Some(Visit {
                index: next,
                end,
                draft: current,
            });
        }
        let entry = self.entries[next].clone();
        self.cursor = Some(entry.selection.end);
        Some(Some(entry))
    }
}

// An inserted separator is not part of the quote identity. Include inline
// copies in the ambiguity check: editing away a line break must not move a
// reference onto another passage or make that passage erasable.
pub(super) fn contains_quote(body: &str, block: &str) -> bool {
    body.contains(block.trim_start_matches('\n'))
}

pub(super) fn unique_quote(body: &str, block: &str) -> Option<Range<usize>> {
    let shape = block.trim_start_matches('\n');
    let start = body.find(shape)?;
    if shape.is_empty()
        || (start > 0 && !body[..start].ends_with('\n'))
        || body.rfind(shape) != Some(start)
    {
        return None;
    }
    let end = start + shape.len();
    // An appended quote owns its leading separator until another line is
    // written below it. Keep the break between two independent annotations.
    if block.starts_with('\n') && end == body.len() && start > 0 && !body[..start].ends_with("\r\n")
    {
        Some(start - 1..end)
    } else {
        Some(start..end)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edited_or_duplicated_quotes_never_remove_other_text() {
        let block = "> 原答\n> 第二行\n";
        let original = format!("问题\n{block}尾注");
        let quoted = unique_quote(&original, block).unwrap();
        assert_eq!(&original[quoted], block);
        assert_eq!(unique_quote(&format!("{original}{block}"), block), None);
        assert_eq!(unique_quote(&original.replace("原答", "修改"), block), None);
    }

    #[test]
    fn a_manual_prefix_or_nested_quote_is_never_an_erasable_line() {
        let block = "> 甲\n";
        for text in [
            "注释> 甲\n尾注",
            "> > 甲\n尾注",
            "  > 甲\n尾注",
            "> 甲  \n尾注",
            "> 甲 · 我的注释\n尾注",
        ] {
            assert_eq!(unique_quote(text, block), None, "{text:?}");
        }
        let pair = "> 甲\n> 甲\n";
        assert_eq!(unique_quote(pair, "\n> 甲\n"), None);
        assert_eq!(unique_quote(&format!("{pair}{block}"), pair), None);
    }

    #[test]
    fn parked_draft_requires_a_visit_and_the_actual_visible_rope() {
        use gpui_kit::component::input::Rope;
        let mut h = Recall::<()>::default();
        let text = "正文".repeat(2048);
        let visible = Rope::from(text.as_str());
        h.record(Snapshot::caret(text, 0));
        assert_eq!(h.parked_draft(&visible), None);
        let draft = Snapshot::caret("未发送".into(), 0);
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(h.parked_draft(&visible), None);
        h.arrow(true, draft, false, true).unwrap().unwrap();
        assert_eq!(h.parked_draft(&visible), Some("未发送"));
        let mut changed = visible.clone();
        changed.remove(0..3);
        changed.insert(0, "改");
        assert_eq!(h.parked_draft(&changed), None);
        h.reset();
        assert_eq!(h.parked_draft(&visible), None);
    }

    #[test]
    fn return_button_leaves_earlier_entries_untouched_and_keeps_the_parked_editor() {
        let mut h = Recall::<&str>::default();
        let mut active = "原输入框";
        let older = Snapshot::caret("早先发过".into(), 3);
        let newer = Snapshot::caret("后来发过".into(), 6);
        let draft = Snapshot::caret("**未发送**".into(), 5);
        h.record(older.clone());
        h.record(newer.clone());
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(
            h.arrow(true, draft.clone(), false, true),
            Some(Some(newer.clone()))
        );
        assert!(!h.exchange_editor(&mut active, || "回看输入框"));
        assert_eq!(
            h.arrow(true, newer.clone(), false, true),
            Some(Some(older.clone()))
        );
        assert_eq!(h.resume(&newer.text), None, "旧按钮不能替换当前内容");
        assert_eq!(h.resume("编辑后的内容"), None);
        assert_eq!(h.resume(&older.text), Some(draft.clone()));
        assert!(h.exchange_editor(&mut active, || panic!("不能重建原编辑器")));
        assert_eq!(active, "原输入框");
        assert_eq!(h.resume(&older.text), None);
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(h.arrow(true, draft, false, true), Some(Some(newer)));
    }

    #[test]
    fn history_visual_edge_repeat_and_restore_unsent() {
        let mut h = History::default();
        let older = Snapshot::caret("first\nsecond".into(), 5);
        let recent = Snapshot::caret("一\n二".into(), 3);
        let draft = Snapshot::caret("待完善\nB".into(), 6);
        h.record(older.clone());
        h.record(recent.clone());
        assert_eq!(h.arrow(true, draft.clone(), false, false), None);
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(h.arrow(true, draft.clone(), true, true), Some(None));
        assert_eq!(
            h.arrow(true, draft.clone(), false, true),
            Some(Some(recent.clone()))
        );
        assert!(h.browsing(&recent.text));
        assert_eq!(
            h.arrow(true, recent.clone(), false, false),
            Some(Some(older.clone()))
        );
        assert_eq!(
            h.arrow(false, older, false, false),
            Some(Some(recent.clone()))
        );
        assert_eq!(h.arrow(false, recent, false, false), Some(Some(draft)));
    }

    #[test]
    fn editing_selection_and_direction_disarm_history() {
        let mut h = History::default();
        let draft = Snapshot::caret("ABC".into(), 2);
        h.record(draft.clone());
        for up in [true, false, true] {
            assert_eq!(h.arrow(up, draft.clone(), false, true), Some(None));
        }
        let moved = Snapshot::caret("ABC".into(), 1);
        assert_eq!(h.arrow(true, moved, false, true), Some(None));
        let selected = Snapshot {
            selection: 0..1,
            ..draft.clone()
        };
        assert_eq!(h.arrow(true, selected, false, true), None);
        assert_eq!(
            h.arrow(true, Snapshot::caret(String::new(), 0), false, true),
            Some(Some(draft))
        );
        h.reset();
        assert!(!h.browsing("ABC"));
    }

    #[test]
    fn a_click_disarms_the_second_press_but_does_not_adopt_a_recall() {
        let mut h = History::default();
        let old = Snapshot::caret("前一问".into(), 3);
        let draft = Snapshot::caret("尚未发送".into(), 6);
        h.record(old.clone());
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        h.disarm();
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(
            h.arrow(true, draft.clone(), false, true),
            Some(Some(old.clone()))
        );
        h.disarm(); // open and close the format menu
        assert_eq!(h.draft_text(&old.text), draft.text);
        assert_eq!(h.arrow(false, old, false, true), Some(Some(draft)));
    }

    #[test]
    fn selecting_copying_and_moving_through_a_recall_preserve_the_draft_at_the_edge() {
        let mut h = History::default();
        let old = Snapshot::caret("甲\n乙\n丙".into(), 0);
        let draft = Snapshot::caret("未发 ✨".into(), 6);
        h.record(old.clone());
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(
            h.arrow(true, draft.clone(), false, true),
            Some(Some(old.clone()))
        );
        let selection = Snapshot {
            selection: 4..7,
            reversed: true,
            ..old.clone()
        };
        assert_eq!(h.arrow(false, selection, false, false), None);
        let middle = Snapshot::caret(old.text.clone(), 7);
        assert_eq!(h.arrow(false, middle, false, false), None);
        assert_eq!(h.draft_text(&old.text), draft.text);
        let end = Snapshot::caret(old.text.clone(), old.text.len());
        assert_eq!(h.arrow(false, end, false, true), Some(Some(draft)));
    }

    #[test]
    fn sending_a_separate_queue_entry_keeps_the_draft_and_the_history_return_point() {
        for queued in ["旧提问", "另一条"] {
            let mut h = Recall::default();
            let draft = Snapshot::caret("草稿".into(), 3);
            let old = Snapshot::caret("旧提问".into(), 9);
            h.record(old.clone());
            let mut editor = "草稿与撤销";
            assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
            assert_eq!(
                h.arrow(true, draft.clone(), false, true),
                Some(Some(old.clone()))
            );
            assert!(!h.exchange_editor(&mut editor, || "临时框"));
            let sent = Snapshot::caret(queued.into(), queued.len());
            h.record_queued(sent.clone());
            assert_eq!(h.draft_text(&old.text), "草稿");
            assert_eq!(h.arrow(false, old, false, true), Some(Some(draft.clone())));
            assert!(h.exchange_editor(&mut editor, || unreachable!()));
            assert_eq!(editor, "草稿与撤销");
            assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
            assert_eq!(h.arrow(true, draft, false, true), Some(Some(sent)));
        }
    }

    #[test]
    fn a_full_history_keeps_the_visible_entry_while_the_queue_sends() {
        let mut h = History::default();
        for i in 0..100 {
            h.record(Snapshot::caret(format!("old-{i}"), 0));
        }
        let draft = Snapshot::caret("草稿".into(), 0);
        let mut selected = draft.clone();
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        for _ in 0..100 {
            selected = h.arrow(true, selected, false, true).unwrap().unwrap();
        }
        for i in 0..140 {
            h.record_queued(Snapshot::caret(format!("new-{i}"), 0));
            assert_eq!(h.entries.len(), 100);
            assert_eq!(h.draft_text(&selected.text), "草稿");
        }
        assert_eq!(h.arrow(false, selected, false, true), Some(Some(draft)));
        assert_eq!(h.entries.back().unwrap().text, "new-139");
    }

    #[test]
    fn returning_from_identical_and_older_entries_keeps_the_original_editor() {
        // The editor carries state that a text/selection snapshot cannot restore.
        let mut h = Recall::default();
        let draft = Snapshot::caret("相同".into(), 3);
        let older = Snapshot::caret("更早".into(), 6);
        h.record(older.clone());
        h.record(draft.clone());
        let mut active = vec!["原文", "撤销", "重做"];
        assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
        assert_eq!(
            h.arrow(true, draft.clone(), false, true),
            Some(Some(draft.clone()))
        );
        assert!(!h.exchange_editor(&mut active, || vec!["临时"]));
        assert_eq!(active, ["临时"]);
        assert_eq!(
            h.arrow(true, draft.clone(), false, true),
            Some(Some(older.clone()))
        );
        assert!(!h.exchange_editor(&mut active, || panic!("额外创建输入框")));
        assert_eq!(
            h.arrow(false, older, false, true),
            Some(Some(draft.clone()))
        );
        assert!(!h.exchange_editor(&mut active, || panic!("重新创建输入框")));
        assert_eq!(
            h.arrow(false, draft.clone(), false, true),
            Some(Some(draft))
        );
        assert!(h.exchange_editor(&mut active, || panic!("重新创建原稿")));
        assert_eq!(active, ["原文", "撤销", "重做"]);
        assert!(h.saved_editor.is_none());
    }

    #[test]
    fn editing_or_sending_a_recall_releases_the_parked_editor() {
        use std::rc::Rc;
        for send in [false, true] {
            let mut h = Recall::default();
            let mut active = Rc::new(());
            let old = Rc::downgrade(&active);
            let entry = Snapshot::caret("旧条目".into(), 0);
            h.record(entry.clone());
            let blank = Snapshot::caret(String::new(), 0);
            assert_eq!(h.arrow(true, blank, false, true), Some(Some(entry.clone())));
            assert!(!h.exchange_editor(&mut active, || Rc::new(())));
            assert!(old.upgrade().is_some());
            if send {
                h.record(entry);
            } else {
                h.reset();
            }
            assert!(old.upgrade().is_none());
        }
    }

    #[test]
    fn replacing_or_clearing_the_recall_does_not_resurrect_a_superseded_draft() {
        for replacement in ["", "新问题"] {
            let mut h = History::default();
            let draft = Snapshot::caret("旧稿".into(), 0);
            h.record(Snapshot::caret("曾经发送".into(), 0));
            assert_eq!(h.arrow(true, draft.clone(), false, true), Some(None));
            assert_eq!(
                h.arrow(true, draft, false, true).unwrap().unwrap().text,
                "曾经发送"
            );
            // A programmatic set_value can change text without a Change event.
            assert_eq!(h.draft_text(replacement), replacement);
            let changed = Snapshot::caret(replacement.into(), 0);
            assert_eq!(h.arrow(false, changed, false, true), Some(None));
            assert_eq!(h.draft_text("曾经发送"), "曾经发送");
        }
    }
}
