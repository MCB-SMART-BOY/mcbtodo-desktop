use super::*;

impl Workbench {
    fn journal_record(
        &self,
        source: Operation,
        stamp: String,
        body: &str,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let (id, revision) = match source {
            Operation::Entry(entry) => (entry.id, entry.revision),
            Operation::Write(period, Sheet::Note) => (
                period.id(self.shown.scope, Sheet::Note),
                self.room.journal.leaf(Sheet::Note).and_then(|l| l.revision),
            ),
            _ => unreachable!(),
        };
        let mut bar = row()
            .flex_wrap()
            .flex_none()
            .child(icon(Icon::Clock, colors().muted))
            .child(caption(stamp).font_weight(FontWeight::MEDIUM))
            .child(div().flex_1());
        if let Some(revision) = revision
            && !self.room.editing()
        {
            bar = bar.child(self.open_sheet_source(id, revision, cx));
        }
        if editable && let Some(revision) = revision {
            bar = bar
                .child(
                    control(format!("extract-note-{id}"))
                        .text_size(px(12.))
                        .h(px(28.))
                        .child("提取工作")
                        .on_click(cx.listener(move |a, _, w, cx| {
                            if a.room.is_journal() && a.source_text(id, revision).is_some() {
                                a.room.journal.page = Sheet::Note;
                                a.edit_object(Operation::Extract(id, revision), w, cx);
                            }
                        })),
                )
                .child(
                    control(format!("edit-note-{id}"))
                        .h(px(28.))
                        .text_size(px(12.))
                        .child(icon(Icon::Edit, colors().muted))
                        .child("编辑")
                        .on_click(cx.listener(move |a, _, w, cx| {
                            if !a.room.is_journal() || a.source_text(id, revision).is_none() {
                                return;
                            }
                            if let Operation::Entry(entry) = source {
                                a.edit_entry(entry, w, cx);
                            } else {
                                a.edit_sheet(Sheet::Note, w, cx);
                            }
                        })),
                );
        }
        section()
            .gap(px(10.))
            .child(bar)
            .child(self.journal_markdown(
                body,
                prose::Origin {
                    id,
                    revision: revision.unwrap_or_default(),
                    edit: editable.then_some(source),
                },
                cx,
            ))
    }

    pub(super) fn daily_entries(
        &self,
        period: Period,
        editable: bool,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let book = &self.room.journal;
        let Some(reading) = &book.reading else {
            return column();
        };
        if let Some(edit) = &self.room.editor {
            match edit.op {
                Operation::Entry(entry) => {
                    let heading = if entry.revision.is_none() {
                        "新记录"
                    } else {
                        "编辑记录"
                    };
                    return section()
                        .gap_2()
                        .child(
                            row()
                                .flex_none()
                                .flex_wrap()
                                .child(title(heading).text_size(px(18.)))
                                .child(caption(
                                    entry
                                        .created
                                        .with_timezone(&self.shown.zone)
                                        .format("%H:%M")
                                        .to_string(),
                                ))
                                .child(div().flex_1())
                                .child(self.edit_actions(edit, cx)),
                        )
                        .child(
                            column()
                                .h(px((height * 0.56).clamp(204., 580.)))
                                .child(self.markdown_editor(edit, width, "手账正文", cx)),
                        );
                }
                Operation::Write(_, Sheet::Note) => {
                    return self.sheet_section(Sheet::Note, period, editable, width, height, cx);
                }
                _ => {}
            }
        }
        let writable = editable && !self.room.editing() && !self.sending;
        let mut list = column().flex_none();
        let legacy = book
            .leaf(Sheet::Note)
            .filter(|note| !note.text.as_ref().is_ok_and(|s| s.trim().is_empty()));
        for (i, (entry, body)) in reading.entries.iter().enumerate() {
            let local = entry.created.with_timezone(&self.shown.zone);
            let stamp = local.format(if local.date_naive() == period.start {
                "%H:%M"
            } else {
                "%Y/%m/%d  %H:%M"
            });
            let number = reading.entries.len() - i + usize::from(legacy.is_some());
            let stamp = format!("{stamp}   ·   第 {number} 篇");
            list = match body {
                Ok(body) => list.child(self.journal_record(
                    Operation::Entry(*entry),
                    stamp,
                    body,
                    writable,
                    cx,
                )),
                Err(error) => list.child(
                    caption(format!("{stamp}   {error}"))
                        .text_color(rgb(colors().amber))
                        .mt_3(),
                ),
            };
        }
        if let Some(legacy) = legacy {
            list = match &legacy.text {
                Ok(body) if !body.is_empty() => list.child(self.journal_record(
                    Operation::Write(period, Sheet::Note),
                    "原有记录".into(),
                    body,
                    writable,
                    cx,
                )),
                Err(error) => list.child(caption(error).text_color(rgb(colors().amber)).mt_3()),
                _ => list,
            };
        } else if reading.entries.is_empty() {
            list = list.child(
                caption(if writable {
                    "写下此刻的想法。每篇记录都会单独保存。"
                } else {
                    "这一天还没有记录。"
                })
                .py_4(),
            );
        }
        list
    }
}
