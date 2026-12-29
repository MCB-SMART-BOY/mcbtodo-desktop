use super::*;

#[derive(Clone, Copy)]
pub(super) enum Menu {
    Actions,
    Detail(Id),
}

// The work-item search only sees regular work. Keep unfiled captures
// above the potentially very long list of cross-scope references.
fn local_work_group(inbox: bool) -> usize {
    if inbox { 0 } else { 4 }
}

#[test]
fn local_captures_have_a_dedicated_section_above_regular_work() {
    assert_eq!(local_work_group(true), 0);
    assert_eq!(local_work_group(false), 4);
}

pub(super) fn revision_label(media: &str) -> &str {
    if media == "text/markdown" {
        "Markdown 文档"
    } else {
        "文本资源"
    }
}
pub(super) fn short(id: Id) -> String {
    id.to_string()[..8].into()
}

// Compare only the rows the picker actually offers. A link and a bold label
// can render as the same name even when their source strings differ.
fn picker_namesakes<'a>(rows: impl IntoIterator<Item = (Id, &'a str, &'a str)>) -> BTreeSet<Id> {
    let mut seen = BTreeMap::new();
    let mut repeated = BTreeSet::new();
    for (id, origin, text) in rows {
        if let Some(previous) = seen.insert((origin, crate::reading::plain(text)), id) {
            repeated.extend([previous, id]);
        }
    }
    repeated
}

pub(super) fn label(env: &Environment, id: Id) -> String {
    if let Some(s) = env.scopes.iter().find(|s| s.id == id) {
        return s.name.clone();
    }
    if let Some(i) = env.items.iter().find(|i| i.id == id) {
        return i.title.clone();
    }
    if let Some(r) = env.resources.iter().find(|r| r.id == id) {
        if let Some(title) = env.labels.get(&id) {
            return title.clone();
        }
        return format!("{}  ·  {}", revision_label(&r.media), short(id));
    }
    format!("对象  {}", short(id))
}
/// Snapshot the exact document (including its absence). All unrelated
/// operations continue to require the complete original cursor.
pub(super) enum EditSource {
    Exact,
    Document {
        id: Id,
        revision: Option<Id>,
        media: String,
    },
    Unavailable,
}
impl EditSource {
    fn capture(env: &Environment, scope: Id, op: Operation) -> Self {
        let markdown = |id, revision| Self::Document {
            id,
            revision,
            media: "text/markdown".into(),
        };
        match op {
            Operation::Write(period, page) => match period.revision(env, scope, page) {
                Ok(rev) => markdown(period.id(scope, page), rev),
                Err(_) => Self::Unavailable,
            },
            Operation::Entry(entry) => markdown(entry.id, entry.revision),
            Operation::Note(id) => markdown(id, None),
            Operation::Revise(id) => env
                .resources
                .iter()
                .find(|r| r.id == id && r.home == scope)
                .map_or(Self::Unavailable, |r| Self::Document {
                    id,
                    revision: Some(r.revision),
                    media: r.media.clone(),
                }),
            _ => Self::Exact,
        }
    }
    pub(super) fn accepts(&self, base: &Cursor, env: &Environment, scope: Id) -> bool {
        if !env.editable
            || base.root != env.cursor.root
            || base.epoch != env.cursor.epoch
            || (base != &env.cursor && base.seq >= env.cursor.seq)
            || !env.scopes.iter().any(|s| s.id == scope)
        {
            return false;
        }
        match self {
            Self::Exact => base == &env.cursor,
            Self::Unavailable => false,
            Self::Document {
                id,
                revision,
                media,
            } => match env.resources.iter().find(|r| r.id == *id) {
                None => revision.is_none(),
                Some(r) => r.home == scope && r.media == *media && Some(r.revision) == *revision,
            },
        }
    }
}

impl Workbench {
    pub(super) fn room_add(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.room.is_journal() {
            self.navigate(Page::Board, w, cx);
        }
        self.new_work(w, cx);
    }
    pub(super) fn edit_object(&mut self, op: Operation, w: &mut Window, cx: &mut Context<Self>) {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        if matches!(op, Operation::Revise(id) if self.room.library.drafts.contains_key(&(self.shown.scope,id)))
        {
            self.error = Some("当前文档有保留的草稿，请先继续编辑。".into());
            cx.notify();
            return;
        }
        if !env.editable
            || self.form.is_some()
            || !self.can_write()
            || self.offline.is_some()
            || self.room.editing()
        {
            return;
        }
        let value = match op {
            Operation::Rename => label(env, self.shown.scope),
            Operation::Child => String::new(),
            Operation::Entry(entry) => {
                let Some(text) = self.entry_text(entry) else {
                    return;
                };
                text.to_owned()
            }
            Operation::Write(period, page) => {
                let Some(text) = self.sheet_text(period, page) else {
                    return;
                };
                text.to_owned()
            }
            Operation::Extract(id, revision) => {
                if !can_extract(env, self.shown.scope, id, revision) {
                    return;
                }
                let Some(text) = self.source_text(id, revision) else {
                    return;
                };
                let selection = gpui_kit::base::TextSelection::selected_text(w, cx);
                let body = if self.room.document == Some(id)
                    && !selection.trim().is_empty()
                    && text.contains(selection.trim())
                {
                    selection.trim()
                } else {
                    text
                };
                journal::work_title(body)
            }
            Operation::Revise(id) => {
                let Some((open, rev, text)) = &self.room.opened else {
                    return;
                };
                if *open != id
                    || !env
                        .resources
                        .iter()
                        .any(|r| r.id == id && r.revision == *rev && r.home == self.shown.scope)
                {
                    return;
                }
                text.clone()
            }
            _ => String::new(),
        };
        // GPUI treats rows as a minimum, even on a shorter parent. The
        // editor's actual viewport must drive scrolling and caret reveal.
        let document = match op {
            Operation::Note(_) => DocumentEdit::Title { daily: false },
            Operation::Revise(id)
                if env
                    .resources
                    .iter()
                    .any(|r| r.id == id && r.media == "text/markdown") =>
            {
                documents::header_prefix(&value, env.labels.get(&id).map(String::as_str))
                    .map_or(DocumentEdit::Raw, |prefix| {
                        DocumentEdit::Body(prefix.to_owned())
                    })
            }
            _ => DocumentEdit::Raw,
        };
        let from = match op {
            Operation::Revise(_) => self.room.library.reading_byte(),
            _ => None,
        };
        let field = cx.new(|cx| TextareaState::new(w, cx).rows(1));
        field.update(cx, |s, cx| {
            let value = match &document {
                DocumentEdit::Body(prefix) => value[prefix.len()..].to_owned(),
                _ => value.clone(),
            };
            s.set_value(value.clone(), w, cx);
            s.focus(w, cx);
            if !value.is_empty() {
                if matches!(op, Operation::Extract(..) | Operation::Rename) {
                    s.select_all(w, cx);
                } else if let Some(start) = from {
                    let prefix = match &document {
                        DocumentEdit::Body(s) => s.len(),
                        _ => 0,
                    };
                    let at = start.saturating_sub(prefix).min(value.len());
                    let offset = value.get(..at).unwrap_or_default();
                    s.set_cursor_position(end_of_input(offset), w, cx);
                } else {
                    s.set_cursor_position(end_of_input(&value), w, cx);
                }
            }
        });
        // A second Escape confirms only the draft the user just reviewed.
        cx.subscribe(&field, |app, field, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(edit) = &mut app.room.editor
                && edit.field == field
            {
                edit.completion = Some(0);
                if edit.discard {
                    edit.discard = false;
                    app.error = None;
                }
                cx.notify();
            }
        })
        .detach();
        let source = EditSource::capture(env, self.shown.scope, op);
        let base = env.cursor.clone();
        if let Some(id) = self.room.document {
            self.room.library.shelf.fix(id);
        }
        self.room.editor = Some(Editor {
            source,
            base,
            scope: self.shown.scope,
            op,
            field,
            live: live::Live::default(),
            source_mode: false,
            excerpt_to: None,
            tool_page: None,
            completion: Some(0),
            initial: value,
            document,
            discard: false,
        });
        self.error = None;
        cx.notify();
    }
    pub(in crate::desk::ui) fn save_room(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.composing(cx) {
            return;
        }
        let Some(form) = &mut self.room.editor else {
            return;
        };
        if std::mem::take(&mut form.discard) {
            self.error = None;
            cx.notify();
        }
        let Some(env) = &self.room.inventory else {
            return;
        };
        if !form.source.accepts(&form.base, env, form.scope)
            || env.cursor != self.shown.view.cursor
            || env.date != self.shown.view.date
        {
            self.error = Some("原版本已变化，请保留草稿并重新核对。".into());
            cx.notify();
            return;
        }
        let text = form.text(cx);
        if let DocumentEdit::Title { daily } = form.document {
            let title = text.trim();
            if title.is_empty() || title.contains(['\r', '\n']) {
                self.error = Some("请用一行填写笔记标题。".into());
                cx.notify();
                return;
            }
            if daily {
                let Some(id) = journal::daily_entry_id(env, form.scope) else {
                    self.error = Some("当前日期无法创建手账记录。".into());
                    cx.notify();
                    return;
                };
                form.op = Operation::Note(id);
            }
            form.document = DocumentEdit::Body(format!("# {title}\n\n"));
            form.field.update(cx, |s, cx| {
                s.set_value("", w, cx);
                s.focus(w, cx);
            });
            self.error = None;
            cx.notify();
            return;
        }
        if matches!(
            form.op,
            Operation::Write(..) | Operation::Entry(..) | Operation::Revise(_)
        ) && !form.dirty(cx)
            && !text.is_empty()
        {
            self.dismiss_room(w, cx);
            return;
        }
        let home = form.scope;
        // Save against the reverified snapshot. A concurrent edit between
        // this check and submission still fails the resident's cursor CAS.
        let base = env.cursor.clone();
        if text.trim().is_empty()
            && !(matches!(form.op, Operation::Write(..)) && !form.initial.is_empty())
        {
            self.error = Some("请填写内容。".into());
            cx.notify();
            return;
        }
        if self.shown.scope != home {
            self.error = Some("范围已切换，请保留草稿并核对原范围。".into());
            cx.notify();
            return;
        }
        let change = match form.op {
            Operation::Entry(entry) => match entry.put(env, home, text) {
                Ok(edit) => edit,
                Err(error) => {
                    self.error = Some(error.to_string());
                    cx.notify();
                    return;
                }
            },
            Operation::Write(period, page) => match period.put(env, home, page, text) {
                Ok(edit) => edit,
                Err(error) => {
                    self.error = Some(error.to_string());
                    cx.notify();
                    return;
                }
            },
            Operation::Extract(id, revision) => {
                if !can_extract(env, home, id, revision) {
                    self.error = Some("原文或权限已变化，请先重新核对。".into());
                    cx.notify();
                    return;
                }
                if text.trim().contains(['\r', '\n']) {
                    self.error = Some("请用一行写下要做的事。原文会保留。".into());
                    cx.notify();
                    return;
                }
                ResourceEdit::Extract {
                    id,
                    revision,
                    title: text,
                }
            }
            Operation::Child | Operation::Rename => {
                let name = text.trim().to_string();
                if name.contains(['\r', '\n']) {
                    self.error = Some("范围名称只能有一行。".into());
                    cx.notify();
                    return;
                }
                if matches!(form.op, Operation::Child) {
                    ResourceEdit::Child { home, name }
                } else {
                    ResourceEdit::Rename { id: home, name }
                }
            }
            Operation::Markdown | Operation::Text => ResourceEdit::Create {
                home,
                markdown: matches!(form.op, Operation::Markdown),
                text,
            },
            Operation::Note(id) => {
                if env.resources.iter().any(|r| r.id == id) {
                    self.error = Some("新文档编号已占用，请复制草稿后重新创建。".into());
                    cx.notify();
                    return;
                }
                ResourceEdit::Revise {
                    expected_revision: None,
                    id,
                    home,
                    media: "text/markdown".into(),
                    text,
                }
            }
            Operation::Revise(id) => {
                let Some(r) = env.resources.iter().find(|r| r.id == id && r.home == home) else {
                    self.error = Some("文档已移出当前范围。请保留草稿，核对文档归属。".into());
                    cx.notify();
                    return;
                };
                ResourceEdit::Revise {
                    expected_revision: Some(r.revision),
                    id,
                    home,
                    media: r.media.clone(),
                    text,
                }
            }
        };
        self.mutate_room(base, change, w, cx);
    }
    pub(super) fn mutate_room(
        &mut self,
        base: Cursor,
        change: ResourceEdit,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write()
            || self.offline.is_some()
            || !self
                .room
                .visible_env(&self.shown)
                .is_some_and(|env| env.editable)
        {
            return;
        }
        if self.shown.view.cursor != base || self.shown.confirm {
            self.error =
                Some("工作区已变化或有待确认的计划。请保留草稿，重新核对后再保存。".into());
            cx.notify();
            return;
        }
        self.submit(Source::Resource(base, change), w, cx);
    }

    pub(in crate::desk::ui) fn read_object(
        &mut self,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.room.editing() || self.form.is_some() {
            return;
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        if env.scopes.iter().any(|s| s.id == id) {
            self.choose_scope(id, Page::Scopes, w, cx);
            return;
        }
        if !env.resources.iter().any(|r| r.id == id) {
            self.open_item(id, false, w, cx);
            return;
        }
        self.preview_resource(id, false, w, cx);
    }

    pub(super) fn load_document(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.room.document else {
            return;
        };
        let Some(env) = self.room.visible_env(&self.shown) else {
            return;
        };
        let Some(r) = env.resources.iter().find(|r| r.id == id) else {
            self.room.select(Tab::Journal);
            self.error = Some("当前位置已不可用，请重新选择。".into());
            return;
        };
        let rev = r.revision;
        let markdown = r.media == "text/markdown";
        if self
            .room
            .opened
            .as_ref()
            .is_some_and(|(item, version, _)| (*item, *version) == (id, rev))
            || self.room.loading == Some((id, rev))
        {
            return;
        }
        self.room.opened = None;
        self.room.loading = Some((id, rev));
        let desk = self.shown.clone();
        let ticket = self.room.load;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    desk.read_resource(id, rev).map(|text| {
                        let index = prose::outline_of(&text, markdown);
                        (text, index)
                    })
                })
                .await;
            let _ = this.update(cx, |a, cx| {
                if a.room.load != ticket || a.room.loading != Some((id, rev)) {
                    return;
                }
                a.room.loading = None;
                match result {
                    Ok((text, index))
                        if a.room.document == Some(id)
                            && a.room.visible_env(&a.shown).is_some_and(|env| {
                                env.resources
                                    .iter()
                                    .any(|r| r.id == id && r.revision == rev)
                            }) =>
                    {
                        a.room.library.install(id, rev, index);
                        a.room.opened = Some((id, rev, text));
                    }
                    Ok(_) => return,
                    Err(e) => {
                        a.room.select(Tab::Journal);
                        a.error = Some(crate::workspace_client::message(&e));
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(super) fn edit_actions(&self, edit: &Editor, cx: &mut Context<Self>) -> Div {
        let mut actions = row().flex_wrap().flex_none();
        if matches!(edit.op, Operation::Revise(_)) && edit.dirty(cx) && !self.sending {
            actions = actions.child(
                control("hold-document")
                    .child("保留草稿")
                    .on_click(cx.listener(|a, _, w, cx| a.hold_document(w, cx))),
            );
        }
        actions
            .child(
                control("cancel-room")
                    .child(if edit.discard {
                        "放弃修改"
                    } else {
                        "取消"
                    })
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("取消编辑    Esc").build(w, cx)
                    })
                    .on_click(cx.listener(|a, _, w, cx| {
                        a.dismiss_room(w, cx);
                    })),
            )
            .child(
                primary(clickable("save-room").child(
                    if matches!(edit.op, Operation::Extract(..)) {
                        "创建并关联原文"
                    } else {
                        "保存"
                    },
                ))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("保存    Ctrl S / Ctrl ↵")
                        .build(w, cx)
                })
                .on_click(cx.listener(|a, _, w, cx| a.save_room(w, cx))),
            )
    }
    pub(super) fn editor(
        &self,
        edit: &Editor,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let heading = match edit.op {
            Operation::Markdown => "新建范围说明",
            Operation::Note(_) => "新建 Markdown 资料",
            Operation::Write(_, page) => page.label(),
            Operation::Entry(_) => "手账记录",
            Operation::Extract(..) => "从原文创建工作",
            Operation::Text => "新建文本资源",
            Operation::Child => "新建子范围",
            Operation::Rename => "重命名范围",
            Operation::Revise(_) => "编辑文档",
        };
        let single_line = matches!(
            edit.op,
            Operation::Child | Operation::Rename | Operation::Extract(..)
        );
        let subtitle = if let DocumentEdit::Body(prefix) = &edit.document {
            prefix.trim().trim_start_matches("# ").to_owned()
        } else {
            match edit.op {
                Operation::Write(period, page) => format!("{} · {}", period.title(), page.label()),
                Operation::Revise(id) => self
                    .room
                    .inventory
                    .as_ref()
                    .map_or_else(|| heading.to_owned(), |env| label(env, id)),
                _ => heading.to_owned(),
            }
        };
        let stale = edit.scope != self.shown.scope
            || self
                .room
                .visible_env(&self.shown)
                .is_none_or(|env| !edit.source.accepts(&edit.base, env, edit.scope));
        let field = Textarea::new(&edit.field)
            .disabled(!self.can_write())
            .aria_label(heading);
        let mut pane = if single_line {
            column()
                .flex_1()
                .px(px(page_inset(width)))
                .pt(px(if height < 480. { 16. } else { 36. }))
                .child(title(subtitle).text_size(px(23.)).flex_none())
                .child(field.bg(rgb(colors().field)).h(px(56.)))
        } else {
            let field = field
                .appearance(false)
                .text_size(px(14.))
                .line_height(px(28.))
                .h(gpui_kit::relative(1.));
            let viewport = column().w_full().overflow_hidden();
            // Conflicts can contain the complete saved revision below
            // the editor. Only that comparison needs outer scrolling.
            let viewport = if stale {
                viewport.h(px((height - 310.).clamp(92., 450.))).flex_none()
            } else {
                viewport.flex_1().min_h_0()
            };
            note_sheet(width)
                .min_h_0()
                .pb_4()
                .child(note_title(width).flex_none().truncate().child(subtitle))
                .child(viewport.child(
                    if !stale
                        && matches!(
                            edit.op,
                            Operation::Markdown
                                | Operation::Note(_)
                                | Operation::Write(..)
                                | Operation::Entry(_)
                        )
                    {
                        self.markdown_editor(edit, width - reading_inset(width) * 2., heading, cx)
                    } else {
                        column().h_full().child(field)
                    },
                ))
        }
        .gap_3()
        .child(self.edit_actions(edit, cx));
        if matches!(edit.op, Operation::Markdown) {
            pane = pane.child(caption("保存后，获准读取范围说明的会话也能看到这篇文档。"));
        }
        if let Some(name) = &edit.excerpt_to {
            pane = pane.child(
                caption(format!("摘入「{name}」 · 保存后有权读取此范围的成员可见。")).truncate(),
            );
        } else if matches!(edit.op, Operation::Note(_)) {
            pane = pane.child(caption("保存到当前范围，不自动关联为范围说明。"));
        }
        if let DocumentEdit::Checklist(ref pending) = edit.document
            && stale
        {
            pane = pane
                .child(title("待保存的清单"))
                .child(revision_source(pending));
        }
        if let Operation::Extract(id, revision) = edit.op
            && let Some(env) = self.room.visible_env(&self.shown)
        {
            let count = env
                .relations
                .iter()
                .filter(|l| {
                    l.kind == RelationKind::Describes
                        && l.target == id
                        && env.items.iter().any(|i| i.id == l.source)
                })
                .count();
            pane = pane
                .child(caption(format!(
                    "来源 · {}  /  {}  ·  修订 {}",
                    label(env, edit.scope),
                    label(env, id),
                    short(revision)
                )))
                .child(caption(format!(
                    "已有 {count} 项关联工作。确认后另建一项，关联整篇原文，尚不能整笔撤销。"
                )))
                .child(caption(
                    "工作标题会出现在可见范围。工作读者不会因此获得原文权限。",
                ));
        }
        if stale {
            pane = pane
                .child(
                    caption("工作区已更新，请先核对当前版本。原草稿保留在这个窗口。")
                        .text_color(rgb(colors().amber)),
                )
                .child(
                    control("copy-draft")
                        .child("复制我的草稿")
                        .on_click(cx.listener(|app, _, _, cx| {
                            if let Some(e) = &app.room.editor {
                                cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                    e.text(cx),
                                ));
                                app.notice = Some("草稿已复制。".into());
                                cx.notify();
                            }
                        })),
                );
            if matches!(
                edit.op,
                Operation::Revise(_)
                    | Operation::Write(..)
                    | Operation::Entry(_)
                    | Operation::Note(_)
            ) && self
                .room
                .visible_env(&self.shown)
                .is_some_and(|e| e.editable)
                && edit.scope == self.shown.scope
                && !self.sending
                && self.offline.is_none()
            {
                pane = pane.child(
                    outline("draft-as-new")
                        .child("改为独立 Markdown 草稿…")
                        .on_click(cx.listener(|a, _, w, cx| {
                            if a.sending || a.offline.is_some() || !a.can_write() {
                                return;
                            }
                            let Some(base) = a
                                .room
                                .visible_env(&a.shown)
                                .filter(|e| e.editable)
                                .map(|e| e.cursor.clone())
                            else {
                                return;
                            };
                            if let Some(editor) = &mut a.room.editor
                                && editor.scope == a.shown.scope
                                && editor.base != base
                                && matches!(
                                    editor.op,
                                    Operation::Revise(_)
                                        | Operation::Write(..)
                                        | Operation::Entry(_)
                                        | Operation::Note(_)
                                )
                            {
                                if let DocumentEdit::Checklist(text) = &editor.document {
                                    let value = text.clone();
                                    editor.field.update(cx, |s, cx| s.set_value(value, w, cx));
                                    editor.document = DocumentEdit::Raw;
                                }
                                let id = Id::new_v4();
                                editor.op = Operation::Note(id);
                                editor.source = EditSource::Document {
                                    id,
                                    revision: None,
                                    media: "text/markdown".into(),
                                };
                                editor.base = base;
                                editor.initial.clear();
                                editor.discard = false;
                                a.error = None;
                                a.notice = Some(
                                    "请核对后保存。会新增独立资料，原文及其关联保持不变。".into(),
                                );
                                cx.notify();
                            }
                        })),
                );
            }
            if let Some((id, rev, text)) = &self.room.opened
                && matches!(edit.op,Operation::Revise(i) if i==*id)
                && self.room.visible_env(&self.shown).is_some_and(|env| {
                    env.resources
                        .iter()
                        .any(|r| r.id == *id && r.revision == *rev)
                })
            {
                pane = pane.child(title("当前原文")).child(revision_source(text));
            }
        }
        if !single_line && !stale {
            return pane;
        }
        column()
            .flex_1()
            .child(pane::scroll("edit-object-scroll").child(pane.pb(px(52.)).flex_none()))
    }
    pub(super) fn action(
        &self,
        id: impl Into<ElementId>,
        name: &'static str,
        action: ResourceEdit,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let base = self.shown.view.cursor.clone();
        control(id)
            .child(name)
            .on_click(cx.listener(move |a, _, _, cx| {
                a.preview_resource_change(base.clone(), action.clone(), cx)
            }))
    }
    // Resolve the selected object against this frame's authorized inventory.
    // A member link on its own does not imply access to the linked object.
    pub(super) fn directory_menu(
        &self,
        menu: Menu,
        env: &Environment,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut panel = dialog_surface("directory-menu").gap_1();
        match menu {
            Menu::Detail(id) => {
                panel = panel.p_0().h(px(380.)).child(
                    self.object_info(env, self.shown.scope, id, true, cx)
                        .w_full()
                        .border_l_0()
                        .min_h_0(),
                );
            }
            Menu::Actions => {
                panel = panel.child(room_dialog_header("范围操作", cx).mb_2());
                for (name, glyph, op) in [
                    ("新建子范围", Icon::Folder, Operation::Child),
                    ("新建范围说明", Icon::File, Operation::Markdown),
                    ("新建文本资源", Icon::File, Operation::Text),
                    ("重命名范围", Icon::Edit, Operation::Rename),
                ] {
                    panel = panel.child(
                        control(name)
                            .justify_start()
                            .h(px(38.))
                            .gap_3()
                            .child(icon(glyph, colors().subtle))
                            .child(name)
                            .on_click(cx.listener(move |a, _, w, cx| {
                                a.room.directory_menu = None;
                                a.edit_object(op, w, cx);
                            })),
                    );
                }
            }
        }
        Self::dismissible(panel, cx, |a, _, cx| {
            a.room.directory_menu = None;
            cx.notify();
        })
    }
    fn object_info(
        &self,
        env: &Environment,
        home: Id,
        id: Id,
        floating: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut header = pane::header("归属与访问");
        if floating {
            header = header.child(close_room_dialog(cx));
        }
        let footer = (!floating).then(|| self.scope_footer(cx));
        let finish = |body: Stateful<Div>| {
            pane::frame(Role::Inspect, DETAIL_WIDTH)
                .child(header)
                .child(body)
                .children(footer)
        };
        let mut body = column()
            .id(format!("object-info-{id}"))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .text_size(px(12.))
            .p(px(17.));
        let Some((kind, owner)) = env
            .scopes
            .iter()
            .find(|s| s.id == id)
            .map(|s| ("范围", s.home))
            .or_else(|| {
                env.items
                    .iter()
                    .find(|i| i.id == id)
                    .map(|i| (if i.inbox { "收件箱" } else { "工作" }, Some(i.home)))
            })
            .or_else(|| {
                env.resources
                    .iter()
                    .find(|r| r.id == id)
                    .map(|r| (revision_label(&r.media), Some(r.home)))
            })
        else {
            return finish(body.child(caption("当前范围没有可读取的对象详情。")));
        };
        let member = env.members.iter().any(|m| m.scope == home && m.item == id);
        let local = owner == Some(home);
        let path = |scope| scope_caption(&self.shown, scope);
        body = body
            .child(
                div()
                    .flex_none()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(16.))
                    .line_height(px(24.))
                    .child(crate::reading::inline(&label(env, id))),
            )
            .child(caption(format!("{kind}  /  #{}", short(id))).mb_3());
        for (key, val) in [
            ("原归属", owner.map_or_else(|| "根范围".to_owned(), path)),
            ("当前范围", path(home)),
            (
                "收录关系",
                match (local, member) {
                    (true, true) => "直接归属 · 同时收录",
                    (true, false) => "直接归属",
                    (false, true) => "跨范围收录",
                    _ => "说明引用",
                }
                .to_owned(),
            ),
        ] {
            body = body.child(pane::fact(key, val));
        }
        body = body.child(
            caption(if !env.editable {
                "当前身份只能浏览此目录。"
            } else if local {
                "移动会改变归属。收录只增加集合成员关系，访问权限单独管理。"
            } else {
                "收录和引用都不会改变原归属。编辑前请进入原范围，重新核对访问权限。"
            })
            .mt(px(18.))
            .pt(px(18.))
            .border_t_1()
            .border_color(rgb(colors().rule))
            .line_height(px(21.)),
        );
        let mut actions = row().flex_wrap().flex_none().mt_2();
        actions = actions.child(primary_button("object-read", "打开").on_click(cx.listener(
            move |a, _, w, cx| {
                a.room.directory_menu = None;
                a.read_object(id, w, cx)
            },
        )));
        if !local
            && let Some(owner) = owner
            && env.scopes.iter().any(|s| s.id == owner)
        {
            actions = actions.child(outline("object-home").child("前往原归属").on_click(
                cx.listener(move |a, _, w, cx| {
                    if a.room
                        .visible_env(&a.shown)
                        .is_some_and(|e| e.scopes.iter().any(|s| s.id == owner))
                    {
                        a.room.directory_menu = None;
                        a.choose_scope(owner, Page::Scopes, w, cx)
                    }
                }),
            ));
        }
        if env.editable {
            actions = self.object_actions(actions, home, id, member, local, cx);
        }
        finish(body.child(actions))
    }
    fn object_row(
        &self,
        env: &Environment,
        home: Id,
        id: Id,
        relation: (&str, bool),
        focus: Option<Id>,
        cx: &mut Context<Self>,
    ) -> Div {
        let (kind, local) = relation;
        let item = env.items.iter().find(|i| i.id == id);
        let scope = env.scopes.iter().any(|s| s.id == id);
        let document = !scope && item.is_none();
        let glyph = if scope {
            Icon::Folder
        } else if document {
            Icon::File
        } else {
            Icon::List
        };
        let mut facts = Vec::new();
        if !local {
            facts.push(kind.to_owned());
        }
        if let Some(date) = self.room.library.entry_dates.get(&id) {
            facts.push(format!("日记 · {date}"));
        }
        if document && !env.labels.contains_key(&id) {
            facts.push("标题未载入".into());
        }
        if let Some(item) = item {
            facts.push(if item.inbox {
                "收件箱".into()
            } else if item.status.is_active() {
                item.block
                    .map_or_else(|| "未排期".into(), |b| agenda::time_label(&self.shown, b))
            } else {
                inspect::work_status(item.status).into()
            });
        }
        let entry = pane::entry_inline(
            format!("obj-{id}"),
            glyph,
            label(env, id),
            (!facts.is_empty()).then(|| facts.join(" · ")),
            focus == Some(id),
        )
        .flex_1()
        .on_click(cx.listener(move |a, event: &gpui_kit::ClickEvent, w, cx| {
            if focus.is_some() && event.click_count() == 1 {
                a.room.directory_focus = Some((home, id));
                cx.notify()
            } else if document && event.click_count() > 1 {
                a.open_resource(id, w, cx)
            } else {
                a.read_object(id, w, cx)
            }
        }));
        let line = row().flex_none().px(px(9.)).child(entry);
        if focus.is_some() {
            return line.child(
                control(format!("open-{id}"))
                    .px_1()
                    .aria_label("打开")
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |a, _, w, cx| a.read_object(id, w, cx))),
            );
        }
        line.child(
            control(format!("menu-{id}"))
                .aria_label("归属与访问")
                .px_1()
                .child(icon(Icon::More, colors().muted))
                .on_click(cx.listener(move |a, _, _, cx| {
                    a.room.directory_menu = Some(Menu::Detail(id));
                    cx.notify();
                })),
        )
    }
    fn object_actions(
        &self,
        mut line: Div,
        home: Id,
        id: Id,
        collected: bool,
        local: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        if collected {
            line = line.child(self.action(
                format!("remove-{id}"),
                "移出集合",
                ResourceEdit::Remove {
                    scope: home,
                    item: id,
                },
                cx,
            ))
        } else if local {
            line = line.child(self.action(
                format!("collect-{id}"),
                "收录",
                ResourceEdit::Collect {
                    scope: home,
                    item: id,
                },
                cx,
            ))
        }
        if local {
            line = line.child(
                control(format!("move-{id}"))
                    .child("移动…")
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.room.directory_menu = None;
                        a.room.picker = Some(Some(id));
                        cx.notify()
                    })),
            )
        }
        line
    }
    fn picker(
        &self,
        env: &Environment,
        scope: Id,
        target: Option<Id>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let heading = if let Some(id) = target {
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(20.))
                .truncate()
                .child(crate::reading::decorated(
                    "将「",
                    &label(env, id),
                    "」移入…",
                ))
        } else {
            title("收录已有对象")
        };
        let mut list = pane::scroll("picker").gap_1().child(
            row().flex_none().child(heading.flex_1().min_w_0()).child(
                control("close-picker")
                    .child("取消")
                    .on_click(cx.listener(|a, _, _, cx| {
                        a.room.picker = None;
                        cx.notify()
                    })),
            ),
        );
        let mut choices = Vec::new();
        for (id, home, kind) in env
            .scopes
            .iter()
            .map(|s| (s.id, s.home, "范围"))
            .chain(env.items.iter().map(|i| (i.id, Some(i.home), "工作")))
            .chain(
                env.resources
                    .iter()
                    .map(|r| (r.id, Some(r.home), revision_label(&r.media))),
            )
        {
            let (name, op) = if let Some(item) = target {
                if kind != "范围" || id == item || id == scope {
                    continue;
                }
                ("移入", ResourceEdit::Move { id: item, home: id })
            } else {
                if env.members.iter().any(|m| m.item == id && m.scope == scope) {
                    continue;
                }
                ("收录", ResourceEdit::Collect { scope, item: id })
            };
            let path = home.map_or_else(|| "根".into(), |h| agenda::scope_name(&self.shown, h));
            choices.push((id, format!("{kind} · {path}"), label(env, id), name, op));
        }
        let repeated = picker_namesakes(
            choices
                .iter()
                .map(|(id, origin, text, ..)| (*id, origin.as_str(), text.as_str())),
        );
        for (id, origin, text, name, op) in choices {
            list = list.child(
                row()
                    .h(px(39.))
                    .flex_none()
                    .border_b_1()
                    .border_color(rgb(colors().rule))
                    .child(caption(origin).truncate().w(px(137.)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(crate::reading::inline(&text)),
                    )
                    .children(
                        repeated
                            .contains(&id)
                            .then(|| caption(format!("#{}", short(id))).flex_none()),
                    )
                    .child(
                        self.action(format!("pick-{id}"), name, op, cx)
                            .text_color(rgb(colors().accent)),
                    ),
            );
        }
        list
    }
    pub(super) fn contents(
        &self,
        scope: &Scope,
        env: &Environment,
        tabs: Div,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let home = scope.id;
        let split = width >= SPLIT_WIDTH;
        let mut pane = column().flex_1().child(tabs);
        if let Some(target) = self.room.picker {
            return pane.child(self.picker(env, home, target, cx).p_4());
        }
        let mut tools = pane::footer()
            .flex_wrap()
            .gap(px(2.))
            .text_size(px(12.))
            .child(
                control("open-chat")
                    .child(icon(Icon::Chat, colors().muted))
                    .child("会话")
                    .on_click(
                        cx.listener(move |a, _, w, cx| a.choose_scope(home, Page::Chat, w, cx)),
                    ),
            );
        if self.shown.can_write_work() {
            tools = tools.child(
                outline("add-work")
                    .child(icon(Icon::Plus, colors().subtle))
                    .child("工作")
                    .on_click(cx.listener(|a, _, w, cx| a.room_add(w, cx))),
            );
        }
        if env.editable {
            tools = tools
                .child(
                    control("new-note")
                        .child(icon(Icon::Plus, colors().muted))
                        .child("笔记")
                        .on_click(cx.listener(|a, _, w, cx| a.new_document(None, w, cx))),
                )
                .child(
                    control("collect")
                        .child(icon(Icon::Layers, colors().muted))
                        .child("收录")
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.room.picker = Some(None);
                            cx.notify();
                        })),
                )
                .child(
                    control("scope-tools")
                        .aria_label("范围操作")
                        .child(icon(Icon::More, colors().muted))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.room.directory_menu = Some(Menu::Actions);
                            cx.notify();
                        })),
                );
        }
        let mut list = column()
            .id(format!("dir-{home}"))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll();
        let mut groups: [Vec<(Id, &str)>; 6] = Default::default();
        for s in &env.scopes {
            if s.home == Some(home) {
                groups[1].push((s.id, "范围"))
            }
        }
        for r in &env.resources {
            if r.home == home {
                groups[if r.media == "text/markdown" { 2 } else { 3 }].push((r.id, &r.media))
            }
        }
        for i in &env.items {
            if i.home == home {
                groups[local_work_group(i.inbox)].push((i.id, "工作"))
            }
        }
        let local = groups
            .iter()
            .flatten()
            .map(|p| p.0)
            .collect::<BTreeSet<_>>();
        for m in env
            .members
            .iter()
            .filter(|m| m.scope == home && !local.contains(&m.item))
        {
            groups[5].push((m.item, "收录"))
        }
        for l in env
            .relations
            .iter()
            .filter(|r| r.source == home && r.kind == RelationKind::Describes)
        {
            if !local.contains(&l.target) && !groups[5].iter().any(|p| p.0 == l.target) {
                groups[5].push((l.target, "说明"))
            }
        }
        let focus = if split {
            self.room
                .directory_focus
                .filter(|(h, id)| *h == home && groups.iter().flatten().any(|(i, _)| i == id))
                .map(|(_, id)| id)
                .or_else(|| {
                    groups[2]
                        .first()
                        .or_else(|| groups.iter().flatten().next())
                        .map(|(id, _)| *id)
                })
        } else {
            None
        };
        if groups.iter().all(Vec::is_empty) {
            list = list.child(
                caption(if env.editable {
                    "这里还没有内容。可以新建工作、子范围或文档。"
                } else {
                    "当前范围没有可见内容。"
                })
                .p(px(17.)),
            );
        }
        for (idx, (name, items)) in [
            "收件箱",
            "子范围",
            "Markdown 文档",
            "资源",
            "工作项",
            "跨范围引用",
        ]
        .into_iter()
        .zip(groups)
        .enumerate()
        {
            if items.is_empty() {
                continue;
            }
            list = list.child(pane::group(format!("{name}   {}", items.len())).pl(px(18.)));
            for (id, kind) in items {
                list = list.child(self.object_row(env, home, id, (kind, idx != 5), focus, cx));
            }
        }
        pane = pane.child(list);
        if !split {
            pane = pane.child(
                caption(if env.editable {
                    "移动会改变归属。收录保留同一份内容，访问权限另行核对。"
                } else {
                    "仅显示当前身份可读的内容。按 Ctrl+K 查找正文并查看覆盖范围。"
                })
                .text_size(px(11.))
                .px(px(17.))
                .py_1(),
            );
        }
        let selected = focus.filter(|_| !self.room.directory_folded);
        if focus.is_some() && selected.is_none() {
            tools = tools
                .child(div().flex_1().min_w(px(10.)))
                .child(self.details_toggle(false, cx));
        }
        let pane = pane.child(tools);
        if let Some(id) = selected {
            row()
                .flex_1()
                .min_h_0()
                .gap_0()
                .items_stretch()
                .child(pane)
                .child(self.object_info(env, home, id, false, cx))
        } else {
            pane
        }
    }
}

// Both sides of a stale edit are source snapshots. Keep the original
// headings and checklist markers visible while resolving the conflict.
fn revision_source(text: &str) -> Div {
    div()
        .flex_none()
        .min_w_0()
        .whitespace_normal()
        .text_size(px(14.))
        .line_height(px(28.))
        .text_color(rgb(colors().text))
        .child(text.to_owned())
}

fn can_extract(env: &Environment, scope: Id, id: Id, revision: Id) -> bool {
    env.editable
        && env.resources.iter().any(|doc| {
            doc.id == id
                && doc.revision == revision
                && doc.home == scope
                && doc.media == "text/markdown"
        })
}
fn change_summary(
    env: &Environment,
    change: &ResourceEdit,
) -> Option<(&'static str, String, &'static str)> {
    // Confirm the original names and IDs even when the preview renders markup.
    let identified = |id| format!("{}  #{}", label(env, id), short(id));
    let result = match change {
        ResourceEdit::Move { id, home } => (
            "确认移动",
            format!("{} → {}", identified(*id), identified(*home)),
            "将改变对象的归属范围。请核对目标范围的读者和后续编辑位置。",
        ),
        ResourceEdit::Collect { scope, item } => (
            "确认收录",
            format!("{} → {}", identified(*item), identified(*scope)),
            "加入集合，保留原归属和原内容。收录不增加授权。",
        ),
        ResourceEdit::Remove { scope, item } => (
            "移出集合",
            format!("{} · {}", label(env, *scope), label(env, *item)),
            "只移除这条收录。原对象、工作历史与正文保留。",
        ),
        ResourceEdit::Link { item, resource } => (
            "关联为范围说明",
            format!("{} · {}", label(env, *item), label(env, *resource)),
            "获得此范围说明阅读权限的成员也可能读到这篇文档。",
        ),
        ResourceEdit::Unlink { id } => {
            let link = env
                .relations
                .iter()
                .find(|r| r.id == *id && r.kind == RelationKind::Describes)?;
            (
                "解除说明关联",
                format!("{} · {}", label(env, link.source), label(env, link.target)),
                "移除该条说明关系，保留文档原文和其他关联。",
            )
        }
        _ => return None,
    };
    Some(result)
}
impl Workbench {
    fn preview_resource_change(
        &mut self,
        base: Cursor,
        change: ResourceEdit,
        cx: &mut Context<Self>,
    ) {
        if self.room.editing() || self.form.is_some() || self.sending || self.offline.is_some() {
            return;
        }
        if !self
            .room
            .visible_env(&self.shown)
            .is_some_and(|e| e.editable && e.cursor == base && change_summary(e, &change).is_some())
        {
            self.error = Some("范围或对象已变化，请重新核对。".into());
        } else {
            self.room.library.menu = None;
            self.room.directory_menu = None;
            self.room.decision = Some((base, change));
        }
        cx.notify();
    }
    pub(super) fn confirm_resource_change(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((base, edit)) = self.room.decision.take() {
            self.mutate_room(base, edit, w, cx);
            cx.notify();
        }
    }
    pub(super) fn resource_confirmation(
        &self,
        env: &Environment,
        base: &Cursor,
        edit: &ResourceEdit,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let Some((verb, name, consequence)) = change_summary(env, edit) else {
            return column().p_5().child(caption("对象已变化。按 Esc 返回。"));
        };
        let mut pane = column()
            .px(px(page_inset(width)))
            .pt_5()
            .gap_3()
            .child(title(verb))
            .child(div().child(name))
            .child(caption(consequence));
        let mut actions =
            row()
                .flex_wrap()
                .child(
                    control("cancel-structure")
                        .child("返回")
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.room.decision = None;
                            cx.notify();
                        })),
                );
        if *base == env.cursor && self.can_write() && self.offline.is_none() && env.editable {
            let expected = (base.clone(), edit.clone());
            actions = actions.child(primary_button("confirm-structure", verb).on_click(
                cx.listener(move |a, _, w, cx| {
                    if a.room.decision.as_ref() == Some(&expected) {
                        a.confirm_resource_change(w, cx);
                    }
                }),
            ));
        } else {
            pane = pane.child(caption("当前无法提交，请先返回并核对工作区状态。"));
        }
        pane.child(actions)
    }
}

#[test]
fn extraction_needs_the_current_owned_markdown_revision() {
    let [scope, id, rev, other] = [1, 2, 3, 4].map(Id::from_u128);
    let mut env = super::test_environment(scope, id, rev);
    assert!(can_extract(&env, scope, id, rev));
    assert!(!can_extract(&env, other, id, rev));
    assert!(!can_extract(&env, scope, id, other));
    env.editable = false;
    assert!(!can_extract(&env, scope, id, rev));
    env.editable = true;
    env.resources[0].media = "text/plain".into();
    assert!(!can_extract(&env, scope, id, rev));
}
#[test]
fn collecting_removing_and_sharing_a_description_have_distinct_effects() {
    let [scope, id, rev] = [1, 2, 3].map(Id::from_u128);
    let env = super::test_environment(scope, id, rev);
    let impact = |edit| change_summary(&env, &edit).unwrap().2;
    assert!(impact(ResourceEdit::Collect { scope, item: id }).contains("不增加授权"));
    assert!(impact(ResourceEdit::Remove { scope, item: id }).contains("正文保留"));
    assert!(
        impact(ResourceEdit::Link {
            item: scope,
            resource: id
        })
        .contains("可能读到")
    );
    assert!(change_summary(&env, &ResourceEdit::Unlink { id }).is_none());
}

#[test]
fn picker_disambiguates_only_same_visible_titles_in_the_same_location() {
    let [a, b, c, d] = [1, 2, 3, 4].map(Id::from_u128);
    let repeated = picker_namesakes([
        (a, "工作 · 放映", "**字幕**"),
        (b, "工作 · 放映", "[字幕](#原文)"),
        (c, "工作 · 剪辑", "字幕"),
        (d, "范围 · 放映", "字幕"),
    ]);
    assert_eq!(repeated, BTreeSet::from([a, b]));
}

#[cfg(test)]
mod material_tests {
    use super::*;
    #[test]
    fn pages_accept_newer_unrelated_cursors_and_reject_a_changed_origin() {
        let scope = Id::new_v4();
        let day = Period::new(Scale::Day, "2026-12-21".parse().unwrap()).unwrap();
        let page = Operation::Write(day, Sheet::Plan);
        let id = day.id(scope, Sheet::Plan);
        let mut env: Environment = serde_json::from_value(serde_json::json!({
            "cursor":{"root":scope,"epoch":Id::new_v4(),"seq":1,"digest":"original"},
            "date":day.start,
            "scopes":[{"id":scope,"home":null,"rev":1,"name":"笔记","project":null}],
            "resources":[{"home":scope,"id":id,"media":"text/markdown","rev":1,
                "revision":Id::new_v4(),"hash":"content","len":10}],
            "labels":{}, "items":[], "members":[], "relations":[], "today":[], "editable":true
        }))
        .unwrap();
        let original = env.cursor.clone();
        for op in [page, Operation::Revise(id)] {
            let binding = EditSource::capture(&env, scope, op);
            let mut next = env.clone();
            next.cursor.seq += 1;
            next.cursor.digest = "another".into();
            assert!(binding.accepts(&original, &next, scope));
            next.editable = false;
            assert!(!binding.accepts(&original, &next, scope));
            next.editable = true;
            let mut restored = next.clone();
            restored.cursor.epoch = Id::new_v4();
            assert!(!binding.accepts(&original, &restored, scope));
            next.resources[0].revision = Id::new_v4();
            assert!(!binding.accepts(&original, &next, scope));
            next.resources.clear();
            assert!(!binding.accepts(&original, &next, scope));
            let empty = EditSource::capture(&next, scope, page);
            next.resources.clone_from(&env.resources);
            next.cursor.seq += 1;
            assert!(!empty.accepts(&original, &next, scope));
        }
        let existing = EditSource::capture(&env, scope, page);
        env.resources[0].home = Id::new_v4();
        assert!(!existing.accepts(&original, &env, scope));
    }
}
