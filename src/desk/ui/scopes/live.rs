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
mod line;
mod lists;
mod objects;
mod projection;
mod view;

type SharedView = Rc<RefCell<view::View>>;

#[derive(Default)]
pub(super) struct Live {
    view: SharedView,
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

impl Workbench {
    fn list_command(&mut self, command: lists::Command, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.room.editor else { return };
        let s = e.field.read(cx);
        if !self.can_write()
            || !s.is_editable()
            || s.selections().len() != 1
            || s.is_composing()
            || e.live
                .view
                .borrow()
                .literal(s.text().offset_to_point(s.cursor()).row)
        {
            return;
        }
        if let Some(edit) = lists::edit(s.text(), s.selected_range(), command) {
            e.field.update(cx, |s, cx| {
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

    fn vertical(
        &mut self,
        down: bool,
        extend: bool,
        page: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(e) = &self.room.editor else { return };
        let s = e.field.read(cx);
        if !s.is_composing()
            && s.selections().len() == 1
            && let Some(at) = e.live.view.borrow_mut().vertical(s.cursor(), down, page)
        {
            let from = if extend { anchor(s) } else { at };
            e.field.update(cx, |s, cx| select(s, from, at, w, cx));
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub(super) fn live_editor(&self, edit: &Editor, _: f32, cx: &mut Context<Self>) -> Div {
        let field = edit.field.clone();
        let view = edit.live.view.clone();
        let clicks = view.clone();
        let click_field = field.clone();
        let scroll = view.clone();
        let writable = self.can_write();
        let layout = view.clone();
        let input = field.clone();
        let canvas = gpui_kit::canvas(
            move |bounds, w, cx| {
                let mut v = layout.borrow_mut();
                input.update(cx, |s, cx| v.prepare(bounds, s, w, cx));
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

        div()
            .relative()
            .flex_1()
            .w_full()
            .min_h_0()
            .overflow_hidden()
            .capture_action(cx.listener(|a, e: &input::Enter, w, cx| {
                if !e.secondary && !e.shift {
                    a.list_command(lists::Command::Enter, w, cx)
                }
            }))
            .capture_action(cx.listener(|a, _: &input::IndentInline, w, cx| {
                a.list_command(lists::Command::Indent, w, cx)
            }))
            .capture_action(cx.listener(|a, _: &input::OutdentInline, w, cx| {
                a.list_command(lists::Command::Outdent, w, cx)
            }))
            .capture_action(
                cx.listener(|a, _: &input::MoveUp, w, cx| a.vertical(false, false, false, w, cx)),
            )
            .capture_action(
                cx.listener(|a, _: &input::MoveDown, w, cx| a.vertical(true, false, false, w, cx)),
            )
            .capture_action(
                cx.listener(|a, _: &SelectUp, w, cx| a.vertical(false, true, false, w, cx)),
            )
            .capture_action(
                cx.listener(|a, _: &SelectDown, w, cx| a.vertical(true, true, false, w, cx)),
            )
            .capture_action(
                cx.listener(|a, _: &input::MovePageUp, w, cx| {
                    a.vertical(false, false, true, w, cx)
                }),
            )
            .capture_action(
                cx.listener(|a, _: &input::MovePageDown, w, cx| {
                    a.vertical(true, false, true, w, cx)
                }),
            )
            .child(
                div().absolute().inset_0().opacity(0.).child(
                    Textarea::new(&edit.field)
                        .appearance(false)
                        .disabled(!writable)
                        .aria_label("Markdown 正文")
                        .text_size(px(14.))
                        .line_height(px(28.))
                        .h(gpui_kit::relative(1.)),
                ),
            )
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .cursor_text()
                    .on_mouse_down(MouseButton::Left, move |e, w, cx| {
                        press(&click_field, &clicks, e, w, cx)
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
