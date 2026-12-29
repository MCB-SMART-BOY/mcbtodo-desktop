//! Platform edits (including the entire marked-text transaction) belong to
//! TextareaState. Only screen coordinates belong to the Markdown surface.
use super::*;
use gpui_kit::{
    ClipboardItem, ElementInputHandler, InputHandler, TextInputConfiguration, UTF16Selection,
};

pub(super) struct Input {
    pub field: Entity<TextareaState>,
    pub view: SharedView,
    pub inner: ElementInputHandler<TextareaState>,
}

impl Input {
    pub fn bytes(&self, r: Range<usize>, cx: &App) -> Range<usize> {
        let rope = self.field.read(cx).text();
        rope.offset_utf16_to_offset(r.start)..rope.offset_utf16_to_offset(r.end)
    }
}

impl InputHandler for Input {
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        let r = self.bytes(r, cx);
        let view = self.view.borrow();
        view.caret_bounds(r.start)
            .or_else(|| view.caret_bounds(self.field.read(cx).cursor()))
    }
    fn selection_bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: &mut Window,
        cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        self.view.borrow().fragments(self.bytes(r, cx))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        let at = self.view.borrow().hit(p)?;
        Some(self.field.read(cx).text().offset_to_offset_utf16(at))
    }
    fn element_bounds(&mut self, _: &mut Window, _: &mut App) -> Option<Bounds<Pixels>> {
        Some(self.view.borrow().bounds)
    }
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.inner.text_for_range(r, adjusted, w, cx)
    }
    fn selected_text_range(
        &mut self,
        ignore: bool,
        w: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        self.inner.selected_text_range(ignore, w, cx)
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut App) {
        self.inner.set_selected_text_range(r, w, cx)
    }
    fn marked_text_range(&mut self, w: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.inner.marked_text_range(w, cx)
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.inner.replace_text_in_range(r, text, w, cx)
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .replace_and_mark_text_in_range(r, text, selected, w, cx)
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut App) {
        self.inner.unmark_text(w, cx)
    }
    fn paste(&mut self, item: ClipboardItem, w: &mut Window, cx: &mut App) {
        self.inner.paste(item, w, cx)
    }
    fn text_length_utf16(&mut self, w: &mut Window, cx: &mut App) -> Option<usize> {
        self.inner.text_length_utf16(w, cx)
    }
    fn accepts_text_input(&mut self, w: &mut Window, cx: &mut App) -> bool {
        self.inner.accepts_text_input(w, cx)
    }
    fn prefers_ime_for_printable_keys(&mut self, w: &mut Window, cx: &mut App) -> bool {
        self.inner.prefers_ime_for_printable_keys(w, cx)
    }
    fn text_input_configuration(&mut self, w: &mut Window, cx: &mut App) -> TextInputConfiguration {
        self.inner.text_input_configuration(w, cx)
    }
    fn text_input_editable_range(&mut self, w: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.inner.text_input_editable_range(w, cx)
    }
}
