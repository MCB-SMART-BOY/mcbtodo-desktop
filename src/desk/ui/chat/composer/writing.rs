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
                .placeholder("输入消息，/ 使用命令，@ 添加材料")
        });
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
                        app.submit_chat(input.read(cx).value().to_string(), w, cx)
                    }
                    InputEvent::Change => {
                        app.input_version = app.input_version.wrapping_add(1);
                        app.chat_panels.cancel_timing();
                        app.chat_panels.composer.selected = 0;
                        let thread = app.writing_mut();
                        thread.history.reset();
                        thread.saved_context = None;
                        if !input.read(cx).is_composing() && app.intercept_material_command(w, cx) {
                            return;
                        }
                        if input.read(cx).value().is_empty() {
                            app.writing_mut().quotes = Default::default();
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

    pub(in crate::desk::ui::chat) fn completion_index(&self, line: &str) -> usize {
        self.chat_panels
            .composer
            .selected
            .min(completions(line).count().saturating_sub(1))
    }

    fn complete_selected(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let field = self.input.read(cx);
        if field.is_composing() || self.sending || !field.selected_range().is_empty() {
            return false;
        }
        let line = field.value();
        let Some((command, _)) = completions(&line).nth(self.completion_index(&line)) else {
            return false;
        };
        if field.cursor() != line.len() {
            return false;
        }
        self.complete(command, w, cx);
        true
    }

    fn navigate_input(&mut self, up: bool, w: &mut Window, cx: &mut Context<Self>) {
        let field = self.input.read(cx);
        if field.is_composing()
            || !field.selected_range().is_empty()
            || !field.focus_handle(cx).is_focused(w)
        {
            return;
        }
        let line = field.value();
        let n = completions(&line).count();
        let state = &mut self.chat_panels.composer;
        let repeated = state.held.replace(up) == Some(up);
        if n > 0 && !self.sending && field.cursor() == line.len() {
            let previous = state.selected.min(n - 1);
            state.selected = (previous + if up { n - 1 } else { 1 }) % n;
            cx.stop_propagation();
            cx.notify();
            return;
        }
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
        let Some(next) = thread.history.arrow(
            up,
            Snapshot::caret(line.to_string(), caret),
            repeated,
            at_edge,
        ) else {
            return;
        };
        cx.stop_propagation();
        if let Some(next) = next {
            self.show_history_entry(next, browsing, w, cx);
        }
    }

    pub(super) fn return_to_draft_button(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let text = self.input.read(cx).value();
        let history = &self.writing()?.history;
        if !history.browsing(&text) {
            return None;
        }
        let key = state::Key::of(&self.shown);
        let version = self.input_version;
        let label = if history.draft_text(&text).is_empty() {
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
                    let visible = app.input.read(cx).value();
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
        state.selected = 0;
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

    pub(super) fn input_keys(&self, panel: Div, cx: &mut Context<Self>) -> Div {
        #[cfg(all(mcb_chat_history, target_os = "linux"))]
        let panel = self.file_gestures(panel, cx);
        panel
            .capture_action(cx.listener(|app, _: &MoveUp, w, cx| app.navigate_input(true, w, cx)))
            .capture_action(
                cx.listener(|app, _: &MoveDown, w, cx| app.navigate_input(false, w, cx)),
            )
            .on_key_up(cx.listener(|app, key: &gpui_kit::KeyUpEvent, _, _| {
                if key.keystroke.key == "enter" {
                    app.chat_panels.composer.completing_enter = false;
                }
                if matches!(key.keystroke.key.as_str(), "up" | "down") {
                    app.chat_panels.composer.held = None;
                }
            }))
            // The live canvas consumes the press when setting a selection.
            .capture_any_mouse_down(cx.listener(|app, e: &gpui_kit::MouseDownEvent, _, _| {
                if e.button == gpui_kit::MouseButton::Left {
                    app.writing_mut().history.disarm();
                    app.chat_panels.composer.held = None;
                    app.chat_panels.composer.completing_enter = false;
                }
            }))
            .capture_action(cx.listener(|app, _: &IndentInline, w, cx| {
                if app.complete_selected(w, cx) {
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|app, action: &Enter, w, cx| {
                // Never run a candidate merely because it was highlighted.
                if app.chat_panels.composer.completing_enter
                    || (!action.secondary
                        && !action.shift
                        && !app.chat_options.ctrl_enter
                        && app.complete_selected(w, cx))
                {
                    app.chat_panels.composer.completing_enter = true;
                    cx.stop_propagation();
                }
            }))
    }
}
