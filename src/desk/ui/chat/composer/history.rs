//! Local recall. No transcript, expanded attachment or provider history is imported.
//! Adapted under MIT from gloridifice/e-agent b5b6c93f9e875ae1fcac82ddbde653b226368c60,
//! crates/e-frontend/src/composer.rs and crates/e-desktop/src/ui/composer.rs.
//! Copyright (c) 2026 Koiro(gloridifice). See THIRD-PARTY-NOTICES.md.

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

#[derive(Default)]
pub(super) struct History {
    entries: VecDeque<Snapshot>,
    draft: Option<(usize, Snapshot)>,
    navigation: HistoryNavigation,
    // A move, mouse click or edit cancels a pending double press.
    cursor: Option<usize>,
}

impl History {
    pub fn record(&mut self, input: Snapshot) {
        self.reset();
        if input.text.trim().is_empty() || input.text.len() > 64 * 1024 {
            return;
        }
        if self.entries.len() >= 100 {
            self.entries.pop_front();
        }
        self.entries.push_back(input);
    }

    pub fn reset(&mut self) {
        self.navigation = HistoryNavigation::Editing;
        self.cursor = None;
        self.draft = None;
    }

    pub fn browsing(&self, cursor: usize) -> bool {
        self.cursor == Some(cursor) && self.navigation.browsing()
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
        if self.cursor != Some(caret) {
            self.reset();
        }
        if self.entries.is_empty()
            || !current.selection.is_empty()
            || (!self.navigation.browsing() && !at_edge)
        {
            self.reset();
            return None;
        }
        self.cursor = Some(caret);
        if !self.navigation.step(up, current.text.is_empty(), repeat) {
            return Some(None);
        }
        let index = self.draft.as_ref().map_or(self.entries.len(), |(i, _)| *i);
        if up && index == 0 {
            return Some(None);
        }
        if !up && index + 1 >= self.entries.len() {
            self.navigation = Default::default();
            return Some(self.draft.take().map(|(_, draft)| draft));
        }
        let next = if up { index - 1 } else { index + 1 };
        self.draft.get_or_insert((next, current)).0 = next;
        let entry = self.entries[next].clone();
        self.cursor = Some(entry.selection.end);
        Some(Some(entry))
    }
}

// Only offer a destructive shortcut for a uniquely identified, unedited
// block. Repeated quotations remain editable in the native text area.
pub(super) fn unique_quote(body: &str, block: &str) -> Option<Range<usize>> {
    let start = body.find(block)?;
    (body.rfind(block) == Some(start)).then_some(start..start + block.len())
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
        assert!(h.browsing(3));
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
        assert!(!h.browsing(2));
    }
}
