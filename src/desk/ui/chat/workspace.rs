//! Presentation state follows the authenticated reader and the selected scope.
//! The SDK, not this catalogue, owns each conversation and its recipient.
use super::*;
use std::collections::{HashMap, HashSet};
mod shelf;
use shelf::{Mark, Shelf};

#[derive(Default)]
struct Tabs {
    open: Vec<Id>,
    recent: Vec<Id>,
    parked: bool,
}

impl Tabs {
    fn visit(&mut self, id: Id) {
        if !self.open.contains(&id) {
            self.open.push(id)
        }
        self.recent.retain(|i| *i != id);
        self.recent.insert(0, id);
        self.parked = false;
    }

    // Adapted from e-desktop/src/layout{,/tree}.rs, b5b6c93.
    // Copyright (c) 2026 Koiro(gloridifice), MIT. See THIRD-PARTY-NOTICES.md.
    // Unlike Dock::remove_tab we must wait for Desk to accept the target.
    fn neighbor(&self, id: Id) -> Option<Id> {
        let pos = self.open.iter().position(|&k| k == id)?;
        self.open
            .get(pos + 1)
            .or_else(|| pos.checked_sub(1).and_then(|i| self.open.get(i)))
            .copied()
    }
    fn close(&mut self, id: Id) {
        self.open.retain(|&i| i != id);
        self.parked = self.open.is_empty();
    }
    fn step(&self, id: Id, reverse: bool) -> Option<Id> {
        let pos = self.open.iter().position(|i| *i == id)?;
        let n = self.open.len();
        let delta = if reverse { n - 1 } else { 1 };
        self.open.get((pos + delta) % n).copied()
    }
}

struct Reading {
    scroll: ScrollHandle,
    follow: bool,
    unread: bool,
    details: bool,
    tools: HashSet<(Id, usize, String)>,
}

#[derive(Default)]
struct Book {
    tabs: Tabs,
    shelf: Shelf,
    readings: HashMap<Id, Reading>,
    folded: HashSet<Id>,
}

#[derive(Default)]
pub(super) struct Workspace {
    owner: Option<Observation>,
    scopes: HashMap<Id, Book>,
    active: Option<(Id, Id)>,
}

impl Workspace {
    fn enter(&mut self, desk: &Desk) {
        let key = (desk.scope, desk.conversation_id());
        if self.owner.as_ref().is_none_or(|o| !o.same_identity(desk)) {
            *self = Self {
                owner: Some(Observation::capture(desk)),
                ..Self::default()
            };
        }
        if self.active == Some(key) {
            return;
        }
        let book = self.scopes.entry(key.0).or_insert_with(|| Book {
            shelf: Shelf::load(desk),
            ..Book::default()
        });
        book.tabs.visit(key.1);
        self.active = Some(key);
    }
    fn book(&self, scope: Id) -> Option<&Book> {
        self.scopes.get(&scope)
    }
    fn book_mut(&mut self, scope: Id) -> &mut Book {
        self.scopes.entry(scope).or_default()
    }
    pub(super) fn pinned(&self, scope: Id, id: Id) -> bool {
        self.book(scope)
            .is_some_and(|book| book.shelf.get(id).pinned)
    }
    pub(super) fn toggle_pin(&mut self, scope: Id, id: Id) {
        let shelf = &mut self.book_mut(scope).shelf;
        let mark = shelf.get(id);
        shelf.set(
            id,
            Mark {
                pinned: !mark.pinned,
                ..mark
            },
        );
    }
}

impl Workbench {
    pub(in crate::desk) fn clear_session_workspace(&mut self) {
        self.chat_panels.workspace = Default::default();
        self.history = ScrollHandle::new();
        self.follow_latest = true;
        self.chat_details = false;
        self.unread_reply = false;
        self.tool_overrides.clear();
    }
    pub(super) fn sync_session_workspace(&mut self) {
        if self.read_denied {
            self.clear_session_workspace();
            return;
        }
        if self.page == Page::Chat {
            self.chat_panels.workspace.enter(&self.shown)
        }
    }

    pub(in crate::desk) fn swap_reading(&mut self, next: &Desk) {
        if self.read_denied || !Observation::capture(&self.shown).same_identity(next) {
            self.clear_session_workspace();
            return;
        }
        let desk = &self.shown;
        let rooms = &mut self.chat_panels.workspace;
        if rooms.owner.is_none() && self.page != Page::Chat {
            return;
        }
        rooms.enter(desk);
        rooms.book_mut(desk.scope).readings.insert(
            desk.conversation_id(),
            Reading {
                scroll: self.history.clone(),
                follow: self.follow_latest,
                unread: self.unread_reply,
                details: self.chat_details,
                tools: std::mem::take(&mut self.tool_overrides),
            },
        );
        rooms.enter(next);
        let reading = rooms
            .book_mut(next.scope)
            .readings
            .remove(&next.conversation_id());
        self.follow_latest = reading.as_ref().is_none_or(|r| r.follow);
        self.unread_reply = reading.as_ref().is_some_and(|r| r.unread);
        self.chat_details = reading.as_ref().is_some_and(|r| r.details);
        if let Some(reading) = reading {
            self.history = reading.scroll;
            self.tool_overrides = reading.tools;
        } else {
            self.history = ScrollHandle::new();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tabs_are_unique_route_to_neighbor_and_keep_reopen_order() {
        let ids = [1, 2, 3].map(Id::from_u128);
        let mut tabs = Tabs::default();
        for id in ids {
            tabs.visit(id)
        }
        tabs.visit(ids[1]);
        assert_eq!(tabs.open, ids);
        assert_eq!(tabs.recent, [ids[1], ids[2], ids[0]]);
        assert_eq!(tabs.neighbor(ids[1]), Some(ids[2]));
        assert_eq!(tabs.step(ids[2], false), Some(ids[0]));
        assert_eq!(tabs.step(ids[0], true), Some(ids[2]));
        assert_eq!(tabs.neighbor(ids[2]), Some(ids[1]));
        for id in ids {
            tabs.close(id)
        }
        assert!(tabs.parked);
        assert_eq!(tabs.step(ids[2], true), None);
        tabs.visit(ids[1]);
        assert!(!tabs.parked);
        assert_eq!(tabs.recent.len(), 3);
    }
}
