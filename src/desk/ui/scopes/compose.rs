use super::*;

impl Workbench {
    pub(super) fn markdown_editor(
        &self,
        edit: &Editor,
        width: f32,
        name: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        let editor = if edit.source_mode {
            column().flex_1().overflow_hidden().child(
                Textarea::new(&edit.field)
                    .aria_label(name)
                    .appearance(false)
                    .disabled(!self.can_write())
                    .text_size(px(14.))
                    .line_height(px(28.))
                    .h(gpui_kit::relative(1.)),
            )
        } else {
            self.live_editor(edit, width, cx)
        };
        column()
            .flex_1()
            .w_full()
            .child(
                row().flex_none().child(
                    control("source-mode")
                        .child(if edit.source_mode {
                            "即时排版"
                        } else {
                            "源码"
                        })
                        .on_click(cx.listener(|a, _, w, cx| {
                            if !a.room.composing(cx)
                                && let Some(edit) = &mut a.room.editor
                            {
                                edit.source_mode ^= true;
                                edit.field.update(cx, |s, cx| s.focus(w, cx));
                                cx.notify();
                            }
                        })),
                ),
            )
            .child(editor)
    }
}
