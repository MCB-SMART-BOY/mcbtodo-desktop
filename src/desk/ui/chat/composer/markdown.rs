//! Formatting a draft is an explicit undo step. Display changes never write.
use super::*;
use crate::desk::ui::scopes::live::Live;
use format::Format;
use gpui_kit::{KeyBinding, actions};
mod format;
#[cfg(test)]
mod tests;

const WRITING: &str = "DailyChatWriting";
actions!(
    chat_writing,
    [DraftBold, DraftItalic, DraftSource, SuggestDraft]
);

pub(in crate::desk) fn bind_keys(cx: &mut App) {
    cx.bind_keys(shortcuts());
}

fn shortcuts() -> impl IntoIterator<Item = KeyBinding> {
    [
        KeyBinding::new("ctrl-j", SuggestDraft, Some(WRITING)),
        KeyBinding::new("ctrl-b", DraftBold, Some(WRITING)),
        KeyBinding::new("ctrl-i", DraftItalic, Some(WRITING)),
        KeyBinding::new("ctrl-e", DraftSource, Some(WRITING)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-b", DraftBold, Some(WRITING)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-i", DraftItalic, Some(WRITING)),
        #[cfg(target_os = "macos")]
        KeyBinding::new("cmd-e", DraftSource, Some(WRITING)),
    ]
}

#[derive(Default)]
pub(super) struct Markdown {
    pub live: Live,
    source: bool,
}

#[derive(Clone, Copy)]
enum Command {
    Suggest,
    Source(bool),
    Format(Format),
}

#[derive(Clone)]
struct Target {
    key: state::Key,
    field: Entity<TextareaState>,
}

fn menu_formats(waiting: bool) -> impl Iterator<Item = (&'static str, Format)> {
    [
        ("粗体    Ctrl+B", Format::Bold),
        ("斜体    Ctrl+I", Format::Italic),
        ("行内代码", Format::Code),
        ("代码块", Format::Fence),
        ("引用", Format::Quote),
        ("列表", Format::List),
        ("任务清单", Format::Task),
    ]
    .into_iter()
    // The queue rejects quoted lines even when added by formatting.
    .filter(move |(_, format)| !waiting || !matches!(format, Format::Quote))
}

impl Target {
    fn apply(
        &self,
        app: &mut Workbench,
        command: Command,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        if self.key != state::Key::of(&app.shown)
            || !app.can_take_input(cx)
            || app.chat_drawer(w).is_some()
            || app.parked()
        {
            return;
        }

        if matches!(command, Command::Suggest) {
            if self.field == app.input && self.field.read(cx).is_editable() {
                self.field.update(cx, |s, cx| s.focus(w, cx));
                app.toggle_suggestions(w, cx);
            }
            return;
        }
        // A popup can outlive either the selected conversation or the queued
        // entry that opened it. Never redirect a key or a late click.
        let markdown = if self.field == app.input {
            &mut app.chat_panels.composer.markdown
        } else if let Some(edit) = app
            .writing_mut()
            .edit
            .as_mut()
            .filter(|e| e.field == self.field)
        {
            &mut edit.markdown
        } else {
            return;
        };
        self.field.update(cx, |s, cx| {
            if s.is_composing() || !s.is_editable() {
                return;
            }
            match command {
                Command::Source(source) => {
                    markdown.source = source;
                    markdown.live = Live::default();
                }
                Command::Format(format) if s.selections().len() == 1 => {
                    let change = format.replace(&s.value(), s.selected_range());
                    let reversed = s.is_selection_reversed();
                    s.set_selected_range(change.range, cx);
                    s.replace(change.insert, w, cx);
                    s.set_selected_range_with_direction(change.selection, reversed, cx);
                    w.notify_text_input_changed(&s.focus_handle(cx));
                }
                Command::Format(_) | Command::Suggest => {}
            }
            s.focus(w, cx);
        });
        cx.notify();
    }

    fn shortcut<A: 'static>(
        &self,
        command: Command,
        cx: &Context<Workbench>,
    ) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
        let target = self.clone();
        let owner = cx.weak_entity();
        move |_, w, cx| {
            cx.stop_propagation();
            let _ = owner.update(cx, |app, cx| target.apply(app, command, w, cx));
        }
    }

    fn menu(&self, waiting: bool, source: bool, cx: &Context<Workbench>) -> AnyElement {
        let target = self.clone();
        let owner = cx.weak_entity();
        let mode = if source { "源码" } else { "实时排版" };
        let id = if waiting {
            "waiting-markdown"
        } else {
            "composer-markdown"
        };
        Button::new(id)
            .ghost()
            .compact()
            .flex_none()
            .size(px(28.))
            .px_0()
            .accessibility_label(format!("Markdown 格式，当前为{mode}"))
            .tooltip(format!("Markdown 格式 · {mode} · Ctrl+E 切换"))
            .child(icon(
                if source { Icon::Code } else { Icon::TextFormat },
                colors().muted,
            ))
            .dropdown_menu(move |mut menu, _, _| {
                let item = |label: &'static str, command: Command| {
                    let view = owner.clone();
                    let target = target.clone();
                    PopupMenuItem::new(label).on_click(move |_, w, cx| {
                        let _ = view.update(cx, |app, cx| target.apply(app, command, w, cx));
                    })
                };
                menu = menu
                    .item(item("实时排版", Command::Source(false)).checked(!source))
                    .item(item("源码", Command::Source(true)).checked(source))
                    .separator();
                if !waiting {
                    menu = menu
                        .item(item("写作建议    Ctrl+J", Command::Suggest))
                        .separator();
                }
                for (label, format) in menu_formats(waiting) {
                    menu = menu.item(item(label, Command::Format(format)));
                }
                menu
            })
            .into_any_element()
    }
}

impl Workbench {
    pub(super) fn message_editor(
        &self,
        edit: Option<&state::Edit>,
        native: Textarea,
        cx: &mut Context<Self>,
    ) -> Div {
        let (field, markdown) = if let Some(edit) = edit {
            (&edit.field, &edit.markdown)
        } else {
            (&self.input, &self.chat_panels.composer.markdown)
        };
        let target = Target {
            key: state::Key::of(&self.shown),
            field: field.clone(),
        };
        let editor = if markdown.source {
            column().child(native)
        } else {
            let enter_breaks = edit.is_some()
                || !submit_on_enter(self.chat_options.ctrl_enter, self.live.is_some());
            markdown.live.message(field, native, enter_breaks, cx)
        };
        row()
            .w_full()
            .min_w_0()
            .items_start()
            .gap(px(3.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .key_context(WRITING)
                    .capture_action::<DraftBold>(target.shortcut(Command::Format(Format::Bold), cx))
                    .capture_action::<DraftItalic>(
                        target.shortcut(Command::Format(Format::Italic), cx),
                    )
                    .capture_action::<DraftSource>(
                        target.shortcut(Command::Source(!markdown.source), cx),
                    )
                    .child(editor),
            )
            .when(edit.is_none(), |bar| {
                bar.children(self.return_to_draft_button(cx))
            })
            .child(target.menu(edit.is_some(), markdown.source, cx))
    }
}
