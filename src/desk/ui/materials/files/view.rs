//! Show the frozen content and reviewed recipient.

use super::*;
use gpui_kit::StyledImage;

// GPUI measures an image from its source ratio. A percentage size on an
// intrinsic image in a scrolling column can paint past the next control.
pub(super) fn thumbnail_box((x, y): (u32, u32), width: f32, height: f32) -> (f32, f32) {
    let (x, y) = (x.max(1) as f32, y.max(1) as f32);
    let max_w = (width - 80.).clamp(1., 360.);
    let max_h = (height - 296.).clamp(64., 240.);
    let scale = (max_w / x).min(max_h / y).min(1.);
    ((x * scale).clamp(1., max_w), (y * scale).clamp(1., max_h))
}

pub(super) fn markdown_file(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("md") || ext.eq_ignore_ascii_case("markdown"))
}

impl FilePart {
    pub(super) fn is_markdown(&self) -> bool {
        self.data
            .as_text()
            .is_some_and(|(name, _)| markdown_file(name))
    }
}

impl Workbench {
    pub(in crate::desk::ui::materials) fn file_rows(
        &self,
        mut list: Stateful<Div>,
        sheet: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let m = &self.materials;
        if sheet && !matches!(m.filter, "" | "已选") {
            return list;
        }
        for f in &m.files {
            let key = f.key;
            let mut name = control(format!("preview-file-{key}"))
                .min_w_0()
                .flex_1()
                .justify_start()
                .gap_2();
            name = if let Some(picture) = &f.thumbnail {
                name.child(
                    img(picture.clone())
                        .size(px(22.))
                        .object_fit(gpui_kit::ObjectFit::Contain)
                        .rounded(px(3.)),
                )
            } else {
                name.child(icon(Icon::File, colors().accent))
            };
            list = list.child(
                row()
                    .gap_1()
                    .flex_none()
                    .child(
                        name.child(div().truncate().child(f.label()))
                            .on_click(cx.listener(move |a, _, w, cx| {
                                if !a.materials.open {
                                    a.open_materials(w, cx);
                                }
                                a.materials.preview = Some(key);
                                cx.notify();
                            })),
                    )
                    .child(
                        control(format!("remove-file-{key}"))
                            .aria_label("移除本轮文件")
                            .child(icon(Icon::Close, colors().subtle))
                            .on_click(cx.listener(move |a, _, _, cx| {
                                if !a.sending && a.materials.pending.is_none() {
                                    a.materials.remove_file(key);
                                    a.chat_panels.cancel_timing();
                                    cx.notify();
                                }
                            })),
                    ),
            );
        }
        list
    }

    pub(in crate::desk::ui::materials) fn file_preview(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let f = self
            .materials
            .files
            .iter()
            .find(|f| Some(f.key) == self.materials.preview)?;
        let key = f.key;
        let mut preview = column()
            .flex_none()
            .gap_2()
            .w_full()
            .child(
                row()
                    .flex_none()
                    .min_w_0()
                    .gap_1()
                    .child(control("file-back").child("返回").on_click(cx.listener(
                        |a, _, _, cx| {
                            a.materials.preview = None;
                            cx.notify();
                        },
                    )))
                    .child(div().flex_1().min_w_0().truncate().child(f.label()))
                    .child(control("file-remove").child("移除").on_click(cx.listener(
                        move |a, _, _, cx| {
                            if !a.sending && a.materials.pending.is_none() {
                                a.materials.remove_file(key);
                                cx.notify();
                            }
                        },
                    ))),
            )
            .child(
                caption(format!(
                    "{} 字节 · 仅发送此快照。对方可能留存或引用。",
                    f.data.bytes()
                ))
                .whitespace_normal()
                .line_height(px(19.)),
            );
        if let Some(picture) = &f.thumbnail {
            let (thumb_w, thumb_h) = thumbnail_box(f.data.dimensions().unwrap(), width, height);
            preview = preview.child(
                row()
                    .id("inspect-attached-png")
                    .justify_center()
                    .overflow_hidden()
                    .w_full()
                    .h(px(thumb_h.max(48.)))
                    .flex_none()
                    .cursor_pointer()
                    .aria_label("放大查看图片")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("放大查看").build(w, cx)
                    })
                    .on_click(cx.listener(move |a, _, w, cx| a.inspect_attachment(key, w, cx)))
                    .child(
                        img(picture.clone())
                            .w(px(thumb_w))
                            .h(px(thumb_h))
                            .flex_none()
                            .object_fit(gpui_kit::ObjectFit::Contain),
                    ),
            );
        } else if let Some((_, body)) = f.data.as_text() {
            let markdown = f.is_markdown();
            if markdown {
                preview = preview.child(row().flex_none().child(self.material_read_mode(key, cx)));
            }
            if markdown && self.materials.raw_preview != Some(key) {
                preview = preview.child(crate::reading::compact("file-markdown", body).flex_none());
            } else {
                preview = preview.child(
                    div()
                        .text_size(px(13.))
                        .text_color(rgb(colors().text))
                        .line_height(px(21.))
                        .whitespace_normal()
                        .child(body.to_owned()),
                );
            }
        }
        if self.can_write() && !self.shown.confirm && !self.parked() {
            preview = preview.child(
                control("file-note")
                    .w_full()
                    .flex_none()
                    .h(px(40.))
                    .gap_1()
                    .child(icon(Icon::Book, colors().subtle))
                    .child("摘到手帐草稿")
                    .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                        if e.click_count() != 1
                            || app.materials.preview != Some(key)
                            || !app.materials.open
                        {
                            return;
                        }
                        if let Some(file) = app.materials.files.iter().find(|f| f.key == key) {
                            let data = file.data.clone();
                            app.file_to_note(
                                &data,
                                move |a| {
                                    a.materials.open
                                        && a.materials.preview == Some(key)
                                        && a.materials.files.iter().any(|f| f.key == key)
                                },
                                w,
                                cx,
                            );
                        }
                    })),
            );
        }
        Some(preview)
    }

    pub(in crate::desk::ui::materials) fn file_buttons(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.shown.agent_name() == "local" || !matches!(self.materials.filter, "" | "已选") {
            return None;
        }
        let project = self.shown.agent_project().is_some();
        Some(
            row()
                .flex_none()
                .min_w_0()
                .gap_1()
                .when(project, |r| {
                    r.child(
                        control("pick-project-file")
                            .child(icon(Icon::Folder, colors().subtle))
                            .gap_1()
                            .child("项目文件")
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.browse_attached_project(PathBuf::new(), w, cx)
                            })),
                    )
                })
                .child(
                    control("pick-files")
                        .when(!project, |b| b.child(icon(Icon::File, colors().subtle)))
                        .gap_1()
                        .child(if project {
                            "其他文件…"
                        } else {
                            "选择文件…"
                        })
                        .on_click(cx.listener(|a, _, w, cx| a.choose_files(w, cx))),
                )
                .child(
                    control("paste-snapshot")
                        .child(if project {
                            "粘贴"
                        } else {
                            "从剪贴板添加"
                        })
                        .on_click(cx.listener(|a, _, w, cx| {
                            a.paste_files(true, w, cx);
                        })),
                ),
        )
    }
}
