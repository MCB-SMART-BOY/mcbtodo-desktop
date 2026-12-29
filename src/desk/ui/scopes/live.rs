//! Live Markdown is a presentation of the *same* TextareaState as source
//! mode. Keep the native keyboard dispatch, composition, clipboard and undo
//! manager mounted. The surface above it owns all visible geometry.
use super::*;
use gpui_kit::{
    Bounds, ElementInputHandler, Focusable, InputHandler, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, Point,
    base::actions::{SelectDown, SelectUp},
    component::input::{self, RopeExt},
    point,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

mod blocks;
mod ime;
#[cfg(test)]
mod keys_tests;
mod line;
mod lists;
mod objects;
mod projection;
mod view;

type SharedView = Rc<RefCell<view::View>>;

#[derive(Default)]
pub(in crate::desk::ui) struct Live {
    view: SharedView,
}

#[derive(Clone, Copy)]
enum Mode {
    Document,
    Message { enter_breaks: bool },
}

impl Mode {
    fn continue_list(self, action: &input::Enter) -> bool {
        !action.secondary
            && match self {
                Self::Document => !action.shift,
                Self::Message { enter_breaks } => enter_breaks || action.shift,
            }
    }
}

fn anchor(s: &TextareaState) -> usize {
    let r = s.selected_range();
    if s.is_selection_reversed() {
        r.end
    } else {
        r.start
    }
}

fn select(
    s: &mut TextareaState,
    from: usize,
    to: usize,
    w: &Window,
    cx: &mut Context<TextareaState>,
) {
    s.set_selected_range_with_direction(from.min(to)..from.max(to), to < from, cx);
    w.notify_text_selection_changed(&s.focus_handle(cx));
}

fn press(
    field: &Entity<TextareaState>,
    view: &SharedView,
    event: &MouseDownEvent,
    w: &mut Window,
    cx: &mut App,
) {
    field.update(cx, |s, cx| {
        if s.is_composing() {
            return;
        }
        s.focus(w, cx);
        let mut v = view.borrow_mut();
        let Some(row) = v.line_at(event.position) else {
            return;
        };
        let at = row.hit(event.position);
        if event.click_count >= 3 {
            select(s, row.start, row.end(), w, cx);
        } else if event.click_count == 2
            && let Some(r) = s.text().word_range(at)
        {
            select(s, r.start, r.end, w, cx);
        } else if !event.modifiers.shift
            && s.is_editable()
            && let Some(check) = row.check(event.position)
            && let Some(mark @ ('x' | 'X' | ' ')) = s.text().char_at(check)
        {
            let before = s.selections();
            s.set_selected_range(check..check + 1, cx);
            s.replace(if mark == ' ' { "x" } else { " " }, w, cx);
            s.set_selections(before, cx);
            w.notify_text_input_changed(&s.focus_handle(cx));
        } else {
            let from = if event.modifiers.shift { anchor(s) } else { at };
            v.drag = Some(from);
            select(s, from, at, w, cx);
        }
    });
    w.request_virtual_keyboard();
    cx.stop_propagation();
}

fn drag(field: Entity<TextareaState>, view: SharedView, w: &mut Window) {
    let release = view.clone();
    w.on_mouse_event(move |e: &MouseUpEvent, phase, w, _| {
        if phase.capture()
            && e.button == MouseButton::Left
            && release.borrow_mut().drag.take().is_some()
        {
            w.refresh();
        }
    });
    w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
        if !phase.bubble() || !e.dragging() {
            return;
        }
        let mut v = view.borrow_mut();
        let Some(from) = v.drag else { return };
        let Some(at) = v.hit(e.position) else { return };
        if e.position.y < v.bounds.top() {
            v.pan(px(22.));
        }
        if e.position.y > v.bounds.bottom() {
            v.pan(px(-22.));
        }
        field.update(cx, |s, cx| select(s, from, at, w, cx));
        cx.stop_propagation();
    });
}

// Every mounted surface routes keys to its own entity. In chat a queued
// edit and the next draft may both be on screen.
#[derive(Clone)]
struct Keys {
    field: Entity<TextareaState>,
    view: SharedView,
    mode: Mode,
}

impl Keys {
    fn list_command(
        &self,
        app: &Workbench,
        command: lists::Command,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) {
        let s = self.field.read(cx);
        if (matches!(self.mode, Mode::Document) && !app.can_write())
            || !s.focus_handle(cx).is_focused(w)
            || !s.is_editable()
            || s.selections().len() != 1
            || s.is_composing()
            || !self.view.borrow().current(s)
            || self
                .view
                .borrow()
                .literal(s.text().offset_to_point(s.cursor()).row)
        {
            return;
        }
        if let Some(edit) = lists::edit(s.text(), s.selected_range(), command) {
            self.field.update(cx, |s, cx| {
                let reversed = s.is_selection_reversed();
                s.set_selected_range(edit.range, cx);
                s.replace(edit.insert, w, cx);
                s.set_selected_range_with_direction(edit.selection, reversed, cx);
                w.notify_text_input_changed(&s.focus_handle(cx));
            });
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn vertical<A: 'static>(
        &self,
        down: bool,
        extend: bool,
        page: bool,
    ) -> impl Fn(&A, &mut Window, &mut App) + use<A> {
        let keys = self.clone();
        move |_, w, cx| {
            let s = keys.field.read(cx);
            if s.is_composing() || s.selections().len() != 1 || !keys.view.borrow().current(s) {
                return;
            }
            let next = keys.view.borrow_mut().vertical(s.cursor(), down, page);
            if let Some(at) = next {
                let from = if extend { anchor(s) } else { at };
                keys.field.update(cx, |s, cx| select(s, from, at, w, cx));
                cx.stop_propagation();
                w.refresh();
            }
        }
    }
}

impl Workbench {
    pub(super) fn live_editor(&self, edit: &Editor, _: f32, cx: &mut Context<Self>) -> Div {
        let writable = self.can_write();
        let native = Textarea::new(&edit.field)
            .appearance(false)
            .disabled(!writable)
            .aria_label("Markdown 正文")
            .text_size(px(14.))
            .line_height(px(28.))
            .h(gpui_kit::relative(1.));
        edit.live.surface(
            &edit.field,
            div()
                .flex_1()
                .min_h_0()
                .child(div().absolute().inset_0().opacity(0.).child(native)),
            Mode::Document,
            writable,
            cx,
        )
    }
}

impl Live {
    pub(in crate::desk::ui) fn at_edge(&self, field: &TextareaState, edge: usize) -> Option<bool> {
        self.view.borrow().at_edge(field, edge)
    }

    pub(in crate::desk::ui) fn message(
        &self,
        field: &Entity<TextareaState>,
        native: Textarea,
        enter_breaks: bool,
        cx: &mut Context<Workbench>,
    ) -> Div {
        // Keep native auto-grow and the existing empty placeholder. No
        // mirrored text model, and no retained projection of a sent draft.
        if field.read(cx).text().len() == 0 {
            *self.view.borrow_mut() = view::View::default();
            return column().child(native);
        }
        self.surface(
            field,
            column().child(column().opacity(0.).child(native)),
            Mode::Message { enter_breaks },
            true,
            cx,
        )
    }

    fn surface(
        &self,
        field: &Entity<TextareaState>,
        root: Div,
        mode: Mode,
        writable: bool,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let field = field.clone();
        let view = self.view.clone();
        let keys = Keys {
            field: field.clone(),
            view: view.clone(),
            mode,
        };
        let enter = keys.clone();
        let indent = keys.clone();
        let outdent = keys.clone();
        let clicks = view.clone();
        let click_field = field.clone();
        let scroll = view.clone();
        let layout = view.clone();
        let input = field.clone();
        let canvas = gpui_kit::canvas(
            move |bounds, w, cx| {
                let mut v = layout.borrow_mut();
                input.update(cx, |s, cx| {
                    v.prepare(bounds, s, matches!(mode, Mode::Message { .. }), w, cx)
                });
                v.prepaint(w, cx)
            },
            move |bounds, mut nodes, w, cx| {
                let mut handler = ime::Input {
                    inner: ElementInputHandler::new(bounds, field.clone()),
                    field: field.clone(),
                    view: view.clone(),
                };
                let focus = field.focus_handle(cx);
                let marked = if field.read(cx).is_composing() {
                    handler
                        .marked_text_range(w, cx)
                        .map(|r| handler.bytes(r, cx))
                } else {
                    None
                };
                if writable {
                    w.handle_input(&focus, handler, cx);
                }
                drag(field.clone(), view.clone(), w);
                let mut v = view.borrow_mut();

                v.paint(&field, marked, w, cx);
                for node in &mut nodes {
                    node.paint(w, cx);
                }
                if let Some(y) = v.sync_source(field.read(cx)) {
                    field.update(cx, |s, cx| s.set_scroll_y_f64(y, cx));
                }
            },
        )
        .size_full();

        root.relative()
            .w_full()
            .overflow_hidden()
            .capture_action(cx.listener(move |a, e: &input::Enter, w, cx| {
                if mode.continue_list(e) {
                    enter.list_command(a, lists::Command::Enter, w, cx)
                }
            }))
            .capture_action(cx.listener(move |a, _: &input::IndentInline, w, cx| {
                indent.list_command(a, lists::Command::Indent, w, cx)
            }))
            .capture_action(cx.listener(move |a, _: &input::OutdentInline, w, cx| {
                outdent.list_command(a, lists::Command::Outdent, w, cx)
            }))
            .capture_action::<input::MoveUp>(keys.vertical(false, false, false))
            .capture_action::<input::MoveDown>(keys.vertical(true, false, false))
            .capture_action::<SelectUp>(keys.vertical(false, true, false))
            .capture_action::<SelectDown>(keys.vertical(true, true, false))
            .capture_action::<input::MovePageUp>(keys.vertical(false, false, true))
            .capture_action::<input::MovePageDown>(keys.vertical(true, false, true))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                        press(&click_field, &clicks, e, w, cx)
                    })
                    .on_mouse_down(MouseButton::Right, move |e, w, cx| {
                        // Resolve the hit against the visible text, then let
                        // the native input own copy, cut and paste as usual.
                        let Some(at) = keys.view.borrow().hit(e.position) else {
                            return;
                        };
                        keys.field.update(cx, |s, cx| {
                            if s.is_composing()
                                || !s.is_editable()
                                || !keys.view.borrow().current(s)
                            {
                                return;
                            }
                            s.focus(w, cx);
                            if !s.selected_range().contains(&at) {
                                select(s, at, at, w, cx);
                            }
                            w.dispatch_action(
                                Box::new(gpui_kit::component::menu::ShowContextMenu),
                                cx,
                            );
                            cx.stop_propagation();
                        });
                    })
                    .on_scroll(move |e, w, cx| {
                        scroll.borrow_mut().pan(e.delta.pixel_delta(px(28.)).y);
                        w.refresh();
                        cx.stop_propagation();
                    })
                    .child(canvas),
            )
    }
}
