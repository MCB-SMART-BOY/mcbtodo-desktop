//! Native text editing. Only intercept gestures the editor cannot use itself.
use super::*;
use crate::desk::ui::materials::Recipient;
use gpui_kit::component::input::{Enter, MoveDown, MoveUp};
use history::Snapshot;

impl Workbench {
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
                    } if (*secondary || !app.chat_options.ctrl_enter && app.live.is_none())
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
                        app.writing_mut().history.reset();
                        if !input.read(cx).is_composing() && app.intercept_material_command(w, cx) {
                            return;
                        }
                        if input.read(cx).value().is_empty() {
                            app.writing_mut().quote = None;
                            app.draft = None;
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
        let browsing = thread.history.browsing(caret);
        let edge = if up { 0 } else { line.len() };
        let at_edge = browsing
            || caret == edge
            || field
                .range_to_bounds(&(caret..caret))
                .zip(field.range_to_bounds(&(edge..edge)))
                .is_some_and(|(a, b)| a.origin.y == b.origin.y);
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
            if !browsing {
                thread.saved_context = self.draft.take();
            }
            self.draft = if thread.history.browsing(next.selection.end) {
                Some(DraftContext::new(&self.shown))
            } else {
                thread.saved_context.take()
            };
            self.chat_panels.cancel_timing();
            self.input_version = self.input_version.wrapping_add(1);
            self.input.update(cx, |s, cx| {
                s.set_value(next.text, w, cx);
                s.set_selected_range_with_direction(next.selection, next.reversed, cx);
            });
            cx.notify();
        }
    }

    pub(super) fn input_keys(&self, panel: Div, cx: &mut Context<Self>) -> Div {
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
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|app, _, _, _| {
                    app.writing_mut().history.reset();
                    app.chat_panels.composer.held = None;
                    app.chat_panels.composer.completing_enter = false;
                }),
            )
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

    pub(in crate::desk::ui::chat) fn quote_chat(
        &mut self,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.input.read(cx);
        if self.page != Page::Chat
            || self.read_denied
            || self.offline.is_some()
            || field.is_composing()
            || text.trim().is_empty()
        {
            return;
        }
        let original = field.value();
        if original.trim_start().starts_with('/') || text.contains('\0') || text.len() > 4096 {
            self.error = Some("请在普通消息里引用较短段落，原草稿已保留。".into());
            cx.notify();
            return;
        }
        let mut quote = text
            .split('\n')
            .map(|s| format!("> {s}"))
            .collect::<Vec<_>>()
            .join("\n");
        let caret = field.cursor();
        if caret > 0 && !original[..caret].ends_with('\n') {
            quote.insert(0, '\n');
        }
        quote.push('\n');
        if original.len() + quote.len() > 4096 {
            self.error =
                Some("加入引用后超过 4096 个 UTF-8 字节，请缩小选段。原草稿已保留。".into());
            cx.notify();
            return;
        }
        self.writing_mut().quote = Some(quote.clone());
        self.input.update(cx, |field, cx| {
            field.insert(quote, w, cx);
            field.focus(w, cx);
        });
        cx.notify();
    }

    pub(super) fn quote_strip(&self, line: &str, cx: &mut Context<Self>) -> Option<Div> {
        let quote = self
            .writing()?
            .quote
            .as_ref()
            .filter(|q| history::unique_quote(line, q).is_some())?
            .clone();
        let key = state::Key::of(&self.shown);
        let version = self.input_version;
        Some(
            row()
                .min_w_0()
                .gap_2()
                .child(
                    caption(format!(
                        "引用  {}",
                        quote
                            .trim()
                            .trim_start_matches("> ")
                            .lines()
                            .next()
                            .unwrap_or_default()
                    ))
                    .truncate()
                    .flex_1()
                    .min_w_0(),
                )
                .child(
                    control("remove-quote")
                        .child("移除引用")
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if key != state::Key::of(&app.shown)
                                || app.input_version != version
                                || app.input.read(cx).is_composing()
                            {
                                return;
                            }
                            let body = app.input.read(cx).value();
                            let Some(at) = history::unique_quote(&body, &quote) else {
                                return;
                            };
                            app.input.update(cx, |field, cx| {
                                field.set_selected_range(at, cx);
                                field.replace("", w, cx);
                                field.focus(w, cx);
                            });
                            app.writing_mut().quote = None;
                            cx.notify();
                        })),
                ),
        )
    }
}
