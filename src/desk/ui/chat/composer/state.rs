//! A composer belongs to an exact device identity and conversation.
//! Native editor entities carry their own selection, scroll and undo history.
use super::*;
use crate::desk::{
    session::QueueSeal,
    ui::materials::{Materials, Recipient},
};
use history::History;
use queue::Waiting;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(in crate::desk::ui::chat) struct Key {
    pub root: Id,
    pub epoch: Id,
    pub user: Id,
    pub session: Option<Id>,
    pub scope: Id,
    pub chat: Id,
}

impl Key {
    pub fn of(desk: &Desk) -> Self {
        Self {
            root: desk.view.cursor.root,
            epoch: desk.view.cursor.epoch,
            user: desk.user_id(),
            session: desk.session_id(),
            scope: desk.scope,
            chat: desk.conversation_id(),
        }
    }
}

pub(super) struct Route {
    pub recipient: Recipient,
    pub label: String,
    pub seal: Option<QueueSeal>,
}

pub(super) struct Edit {
    pub id: u64,
    pub field: Entity<TextareaState>,
    pub markdown: markdown::Markdown,
    pub discard: Option<String>,
}

#[derive(Default)]
pub(super) struct Thread {
    pub extra: Option<dialogue::Extra>,
    pub recovery: checkpoint::Recovery,
    pub parked: Option<Entity<TextareaState>>,
    pub history: History,
    pub recalled_from: Option<Recipient>,
    pub saved_context: Option<DraftContext>,
    pub waiting: Waiting<Route, Id>,
    pub quotes: quotes::Quotes,
    pub expanded: bool,
    pub edit: Option<Edit>,
    materials: Materials,
}

#[derive(Default)]
pub(in crate::desk::ui::chat) struct ComposerState {
    pub(super) threads: HashMap<Key, Thread>,
    pub(super) markdown: markdown::Markdown,
    pub(super) suggest: suggest::State,
    pub(super) held: Option<bool>,
    pub(super) completing_enter: bool,
    pub(super) accepting: Option<u64>,
}

impl Workbench {
    pub(super) fn writing(&self) -> Option<&Thread> {
        self.chat_panels.composer.threads.get(&Key::of(&self.shown))
    }

    pub(super) fn writing_mut(&mut self) -> &mut Thread {
        self.chat_panels
            .composer
            .threads
            .entry(Key::of(&self.shown))
            .or_default()
    }

    pub(in crate::desk) fn waiting_in_chat(&self, id: Id) -> usize {
        let key = Key {
            chat: id,
            ..Key::of(&self.shown)
        };
        self.chat_panels
            .composer
            .threads
            .get(&key)
            .map_or(0, |thread| {
                thread
                    .waiting
                    .rows
                    .iter()
                    .filter(|r| !matches!(r.stage, queue::Stage::Accepted(_)))
                    .count()
            })
    }

    pub(in crate::desk) fn pending_composer_count(&self) -> usize {
        self.chat_panels
            .composer
            .threads
            .values()
            .map(|t| t.waiting.rows.len())
            .sum()
    }

    pub(in crate::desk) fn forget_composer_context(&mut self) {
        let state = &mut self.chat_panels.composer;
        state.markdown = Default::default();
        state.held = None;
        state.completing_enter = false;
        state.suggest = Default::default();
        for thread in state.threads.values_mut() {
            thread.recovery = Default::default();
            thread.history = Default::default();
            thread.recalled_from = None;
            thread.saved_context = None;
            thread.materials = Default::default();
            thread.parked = None;
            thread.quotes = Default::default();
            thread.expanded = false;
            for row in &mut thread.waiting.rows {
                row.route.seal = None;
                if let queue::Stage::Accepted(turn) = row.stage {
                    row.stage = queue::Stage::Check(turn);
                }
            }
        }
    }

    pub(in crate::desk) fn swap_composer(
        &mut self,
        next: &Desk,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = Key::of(&self.shown);
        let destination = Key::of(next);
        if current == destination {
            return;
        }
        let was_focused = self.input.focus_handle(cx).is_focused(window);
        let incoming = self
            .chat_panels
            .composer
            .threads
            .entry(destination)
            .or_default();
        let restored = incoming
            .parked
            .take()
            .unwrap_or_else(|| Self::new_composer_input(self.chat_options.ctrl_enter, window, cx));
        let incoming_materials = std::mem::take(&mut incoming.materials);
        let state = &mut self.chat_panels.composer;
        state.markdown.live = Default::default();
        state.held = None;
        state.completing_enter = false;
        state.suggest = Default::default();
        let old = state.threads.entry(current).or_default();
        old.parked = Some(std::mem::replace(&mut self.input, restored));
        // Never restore an unfinished picker or a delayed resource lookup.
        if !self.materials.open {
            self.materials.park();
            old.materials = std::mem::take(&mut self.materials);
        }
        self.materials = incoming_materials;
        self.input_version = self.input_version.wrapping_add(1);
        let ctrl = self.chat_options.ctrl_enter;
        self.input.update(cx, |field, cx| {
            if field.value().as_str() != text {
                let end = text.len();
                field.set_value(text, window, cx);
                field.set_selected_range(end..end, cx);
            }
            field.set_submit_on_enter(!ctrl, cx);
            if was_focused {
                field.focus(window, cx);
            }
        });
    }
}
