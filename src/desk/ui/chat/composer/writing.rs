//! Native text editing. Only intercept gestures the editor cannot use itself.
use super::*;
use crate::desk::ui::materials::Recipient;
use gpui_kit::component::input::{Enter, MoveDown, MoveUp};
use history::Snapshot;

impl Workbench {
    // A queued message has a separate editor. Global navigation must not
    // blur either preedit or reinterpret an IME cancellation as "stop".
    pub(in crate::desk) fn chat_input_composing(&self, cx: &App) -> bool {
        self.input.read(cx).is_composing()
            || self
                .writing()
                .and_then(|thread| thread.edit.as_ref())
                .is_some_and(|edit| edit.field.read(cx).is_composing())
    }

    pub(in crate::desk) fn new_composer_input(
        ctrl_enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TextareaState> {
        let input = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 5)
                .submit_on_enter(!ctrl_enter)
                .placeholder(draft_hint("local"))
        });
        // Edits carry the actual byte ranges, including full replacements
        // for IME commits. A parked editor must not advance the active cache.
        cx.subscribe(
            &input,
            |app: &mut Self, input, event: &gpui_kit::component::input::InputEditsEvent, cx| {
                if input == app.input {
                    app.chat_panels.composer.suggest.note_edits(
                        event,
                        input.read(cx),
                        app.input_version,
                    );
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &input,
            window,
            |app: &mut Self, input, event: &InputEvent, w, cx| {
                // Edits and IME callbacks from a parked conversation cannot move to the new one.
                if *input != app.input {
                    return;
                }
                match event {
                    InputEvent::PressEnter {
                        shift: false,
                        secondary,
                    } if (*secondary
                        || submit_on_enter(app.chat_options.ctrl_enter, app.live.is_some()))
                        && app.page == Page::Chat
                        && !app.parked()
                        && app.chat_drawer(w).is_none()
                        && !input.read(cx).is_composing() =>
                    {
                        app.submit_chat(input.read(cx).text().to_string(), w, cx)
                    }
                    InputEvent::Change => {
                        app.input_version = app.input_version.wrapping_add(1);
                        app.chat_panels.cancel_timing();
                        let empty = input.read(cx).text().len() == 0;
                        app.prepare_suggestions(w, cx);
                        let thread = app.writing_mut();
                        thread.history.reset();
                        thread.saved_context = None;
                        if empty {
                            thread.quotes = Default::default();
                            app.draft = None;
                            DraftContext::dismiss_hint(&mut app.error);
                        } else if app.draft.is_none() {
                            app.draft = Some(DraftContext::new(&app.shown));
                        }
                        cx.notify();
                    }
                    _ => {}
                }
            },
        )
        .detach();
        input
    }

    fn navigate_input(&mut self, up: bool, w: &mut Window, cx: &mut Context<Self>) {
        let field = self.input.read(cx);
        if field.is_composing()
            || !field.selected_range().is_empty()
            || !field.focus_handle(cx).is_focused(w)
        {
            return;
        }
        if self.step_suggestions(up, cx) {
            cx.stop_propagation();
            return;
        }
        let field = self.input.read(cx);
        let state = &mut self.chat_panels.composer;
        let repeated = state.held.replace(up) == Some(up);
        if self.chat_share.is_some() || !self.materials.is_empty() || self.materials.open {
            return;
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if !self.agents.chat.is_empty() {
            return;
        }
        let Some(thread) = state.threads.get_mut(&state::Key::of(&self.shown)) else {
            return;
        };
        if thread.recalled_from.as_ref() != Some(&Recipient::current(&self.shown)) {
            return;
        }
        let line = field.text().to_string();
        let caret = field.cursor();
        let browsing = thread.history.browsing(&line);
        let edge = if up { 0 } else { line.len() };
        let at_edge = caret == edge
            || state.markdown.live.at_edge(field, edge).unwrap_or_else(|| {
                field
                    .range_to_bounds(&(caret..caret))
                    .zip(field.range_to_bounds(&(edge..edge)))
                    .is_some_and(|(a, b)| a.origin.y == b.origin.y)
            });
        let Some(next) = thread
            .history
            .arrow(up, Snapshot::caret(line, caret), repeated, at_edge)
        else {
            return;
        };
        cx.stop_propagation();
        if let Some(next) = next {
            self.show_history_entry(next, browsing, w, cx);
        }
    }

    pub(super) fn return_to_draft_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let draft = self
            .writing()?
            .history
            .parked_draft(self.input.read(cx).text())?;
        let key = state::Key::of(&self.shown);
        let version = self.input_version;
        let label = if draft.is_empty() {
            "退出回看"
        } else {
            "回到草稿"
        };
        Some(
            control("resume-composer-draft")
                .h(px(28.))
                .px(px(5.))
                .text_sm()
                .text_color(rgb(colors().info))
                .child(label)
                .on_click(cx.listener(move |app, _, w, cx| {
                    if key != state::Key::of(&app.shown)
                        || app.input_version != version
                        || !app.can_take_input(cx)
                        || app.parked()
                        || app.chat_drawer(w).is_some()
                        || !app.input.read(cx).is_editable()
                    {
                        return;
                    }
                    let visible = suggest::draft_text(app.input.read(cx).text());
                    if let Some(next) = app.writing_mut().history.resume(&visible) {
                        app.show_history_entry(next, true, w, cx);
                    }
                })),
        )
    }

    fn show_history_entry(
        &mut self,
        next: Snapshot,
        browsing: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hint = self.input.read(cx).presentation().placeholder().clone();
        let state = &mut self.chat_panels.composer;
        let thread = state
            .threads
            .entry(state::Key::of(&self.shown))
            .or_default();
        let submit = submit_on_enter(self.chat_options.ctrl_enter, self.live.is_some());
        if !browsing {
            thread.saved_context = self.draft.take();
        }
        self.draft = if thread.history.browsing(&next.text) {
            Some(DraftContext::new(&self.shown))
        } else {
            thread.saved_context.take()
        };
        let restored = thread
            .history
            .exchange_editor(&mut self.input, || Self::new_composer_input(!submit, w, cx));
        state.markdown.live = Default::default();
        state.suggest = Default::default();
        self.chat_panels.cancel_timing();
        self.input_version = self.input_version.wrapping_add(1);
        self.input.update(cx, |s, cx| {
            if !restored {
                s.set_value(next.text, w, cx);
                s.set_selected_range_with_direction(next.selection, next.reversed, cx);
            }
            // The reply or send preference may have changed while parked.
            s.set_submit_on_enter(submit, cx);
            s.set_placeholder(hint, w, cx);
            s.focus(w, cx);
        });
        cx.notify();
    }

    // The window can receive key-up after focus leaves the composer.
    pub(in crate::desk::ui) fn release_input_key(&mut self, key: &str) {
        match key {
            "enter" => self.chat_panels.composer.completing_enter = false,
            "up" | "down" => self.chat_panels.composer.held = None,
            _ => {}
        }
    }

    pub(super) fn input_keys(&self, panel: Div, cx: &mut Context<Self>) -> Div {
        #[cfg(target_os = "linux")]
        let panel = self.file_gestures(panel, cx).on_key_down(cx.listener(
            |app, _: &gpui_kit::KeyDownEvent, w, cx| {
                if app.input.focus_handle(cx).is_focused(w) && !app.input.read(cx).is_composing() {
                    gpui_kit::coalesce_text_key(w);
                }
            },
        ));
        panel
            .capture_action(cx.listener(|app, _: &markdown::SuggestDraft, w, cx| {
                app.toggle_suggestions(w, cx);
                cx.stop_propagation();
            }))
            .capture_action(cx.listener(|app, _: &MoveUp, w, cx| app.navigate_input(true, w, cx)))
            .capture_action(
                cx.listener(|app, _: &MoveDown, w, cx| app.navigate_input(false, w, cx)),
            )
            // The live canvas consumes the press when setting a selection.
            .capture_any_mouse_down(cx.listener(|app, e: &gpui_kit::MouseDownEvent, _, _| {
                if e.button == gpui_kit::MouseButton::Left {
                    app.writing_mut().history.disarm();
                    app.chat_panels.composer.held = None;
                    app.chat_panels.composer.completing_enter = false;
                }
            }))
            .capture_action(cx.listener(|app, _: &IndentInline, w, cx| {
                if app.complete_selected(false, w, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, action: &Enter, w, cx| {
                // Never run a candidate merely because it was highlighted.
                if app.chat_panels.composer.completing_enter
                    || (!action.secondary
                        && !action.shift
                        && !app.chat_options.ctrl_enter
                        && app.complete_selected(true, w, cx))
                {
                    // A picker can own the release. Do not consume the first
                    // independent Enter after the user comes back from it.
                    app.chat_panels.composer.completing_enter =
                        !app.materials.open && app.input.focus_handle(cx).is_focused(w);
                    cx.stop_propagation();
                }
            }))
    }
}
