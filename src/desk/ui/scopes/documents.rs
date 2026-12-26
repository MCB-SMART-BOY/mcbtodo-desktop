//! Window-local document tabs hold identities and offsets, never authority.
//! All content, names and relationships are reprojected from the visible inventory.
use super::*;
use directory::{label, short};
use gpui_kit::base::{ElementExt as _, SelectableText};

mod links;
mod tabs;
use links::{Outline, outline_of};

const PAGE_LINES: usize = 320;
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ReadingPlace {
    revision: Id,
    offset: gpui_kit::Point<gpui_kit::Pixels>,
    first: usize,
}

#[derive(Default)]
pub(super) struct Shelf {
    tabs: Vec<Id>,
    preview: Option<Id>,
    pinned: BTreeSet<Id>,
    offsets: BTreeMap<Id, ReadingPlace>,
}
impl Shelf {
    fn open(&mut self, id: Id, fix: bool) {
        if !self.tabs.contains(&id) {
            if !fix && let Some(replace) = self.preview.take() {
                self.remove(replace);
            }
            self.tabs.push(id);
            if !fix {
                self.preview = Some(id);
            }
        }
        if fix {
            self.fix(id)
        }
    }
    pub(super) fn fix(&mut self, id: Id) {
        if self.preview == Some(id) {
            self.preview = None;
        }
    }
    fn remove(&mut self, id: Id) -> Option<Id> {
        let index = self.tabs.iter().position(|v| *v == id)?;
        self.tabs.remove(index);
        self.fix(id);
        self.offsets.remove(&id);
        self.tabs.get(index).or_else(|| self.tabs.last()).copied()
    }
}

#[derive(Default)]
pub(super) struct Library {
    // A change of account replaces the window's entire Workbench. Scope
    // changes inside that account swap only the lightweight navigation state.
    current: Option<Id>,
    pub(super) shelf: Shelf,
    other: BTreeMap<Id, Shelf>,
    pub(super) drafts: BTreeMap<(Id, Id), Editor>,
    pub(super) scroll: ScrollHandle,
    place: Option<ReadingPlace>,
    strip: ScrollHandle,
    tree_scroll: ScrollHandle,
    pub(super) details: Option<bool>,
    pub(super) map: bool,
    current_index: Outline,
    pub(super) entry_dates: BTreeMap<Id, chrono::NaiveDate>,
    mentions: BTreeMap<Id, (Id, Vec<String>)>,
    folded: BTreeSet<&'static str>,
    pending_home: Option<(Id, Id)>,
    pub(super) narrow: bool,
}

impl Library {
    pub(super) fn position(&self) -> Option<ReadingPlace> {
        self.place.map(|p| ReadingPlace {
            offset: self.scroll.offset(),
            ..p
        })
    }
    pub(super) fn restore_place(&mut self, place: Option<ReadingPlace>) {
        self.place = place;
        self.scroll
            .set_offset(place.map(|p| p.offset).unwrap_or_default());
    }
    pub(super) fn leave(&mut self, id: Option<Id>) {
        if let (Some(id), Some(place)) = (id, self.position()) {
            self.shelf.offsets.insert(id, place);
        }
        self.place = None;
        self.map = false;
        self.current_index = Outline::default();
        self.scroll = ScrollHandle::new();
    }
    pub(super) fn reconcile(&mut self, env: &Environment, scope: Id) {
        self.entry_dates = journal::entry_dates(env, scope);
        let available: BTreeMap<_, _> = env.resources.iter().map(|r| (r.id, r.revision)).collect();
        self.shelf
            .tabs
            .retain(|id| available.contains_key(id) || self.drafts.contains_key(&(scope, *id)));
        self.shelf.preview = self.shelf.preview.filter(|id| self.shelf.tabs.contains(id));
        self.shelf.pinned.retain(|id| available.contains_key(id));
        self.shelf
            .offsets
            .retain(|id, place| available.get(id) == Some(&place.revision));
        self.mentions
            .retain(|id, (rev, _)| available.get(id) == Some(rev));
    }
    pub(super) fn loaded(&mut self, id: Id, revision: Id, text: &str, markdown: bool) {
        if self.place.is_none_or(|p| p.revision != revision) {
            self.restore_place(Some(ReadingPlace {
                revision,
                first: 0,
                offset: Default::default(),
            }));
        }
        self.current_index = outline_of(text, markdown);
        self.mentions
            .insert(id, (revision, self.current_index.links.clone()));
    }
    fn go_to_line(&mut self, index: usize) {
        if let Some(place) = &mut self.place {
            place.first = index / PAGE_LINES * PAGE_LINES;
            let line = index - place.first;
            self.scroll
                .scroll_to_top_of_item(if line == 0 { 0 } else { line + 1 });
        }
    }
    fn show_details(&self) -> bool {
        self.details.unwrap_or(!self.narrow)
    }
}

impl Room {
    pub(super) fn bind_library(&mut self, desk: &Desk) {
        let scope = desk.scope;
        if self.library.current == Some(scope) {
            return;
        }
        self.library.leave(self.document);
        self.document = None;
        self.loading = None;
        self.opened = None;
        if let Some(old) = self.library.current.replace(scope) {
            self.library
                .other
                .insert(old, std::mem::take(&mut self.library.shelf));
        }
        self.library.shelf = self.library.other.remove(&scope).unwrap_or_default();
        self.library.mentions.clear();
        self.library.entry_dates.clear();
        if let Some((home, id)) = self.library.pending_home.take()
            && home == scope
        {
            self.select_document(id, true);
        }
    }
    pub(super) fn select_document(&mut self, id: Id, fix: bool) {
        if self.document != Some(id) {
            self.select(Tab::Journal);
            self.document = Some(id);
            self.library
                .restore_place(self.library.shelf.offsets.get(&id).copied());
        }
        self.library.shelf.open(id, fix);
        if let Some(n) = self.library.shelf.tabs.iter().position(|t| *t == id) {
            self.library.strip.scroll_to_item(n + 1);
        }
    }
}

/// Directory membership is independent of both ownership and read permission.
/// Only the resident's already authorized resources can enter this set.
fn visible_documents(env: &Environment, scope: Id) -> Vec<Id> {
    let linked = env
        .members
        .iter()
        .filter(|m| m.scope == scope)
        .map(|m| m.item)
        .chain(
            env.relations
                .iter()
                .filter(|r| r.source == scope && r.kind == RelationKind::Describes)
                .map(|r| r.target),
        )
        .collect::<BTreeSet<_>>();
    env.resources
        .iter()
        .filter(|r| r.home == scope || linked.contains(&r.id))
        .map(|r| r.id)
        .collect()
}

impl Workbench {
    pub(in crate::desk) fn resource_titles(&self) -> Vec<(Id, String)> {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return Vec::new();
        };
        visible_documents(env, self.shown.scope)
            .into_iter()
            .map(|id| {
                let name = env
                    .labels
                    .get(&id)
                    .cloned()
                    .unwrap_or_else(|| format!("资料 · {}", short(id)));
                (id, name)
            })
            .collect()
    }
    pub(in crate::desk) fn open_resource(
        &mut self,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.preview_resource(id, true, w, cx)
    }
    pub(super) fn preview_resource(
        &mut self,
        id: Id,
        fix: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.form.is_some() || self.room.decision.is_some() {
            return;
        }
        if !self
            .room
            .visible_env(&self.shown)
            .is_some_and(|e| e.resources.iter().any(|r| r.id == id))
        {
            self.error = Some("当前位置已不可用。".into());
            cx.notify();
            return;
        }
        if self
            .room
            .editor
            .as_ref()
            .is_some_and(|e| matches!(e.op, Operation::Revise(_)))
        {
            self.hold_document(w, cx);
        }
        if !self.room_navigation_ready(cx) {
            return;
        }
        self.remember();
        self.panels.journal_work = None;
        self.room.select_document(id, fix);
        self.room.library.map = false;
        self.error = None;
        self.navigate(Page::Scopes, w, cx);
        cx.notify();
    }
    pub(in crate::desk) fn open_resource_map(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let documents = self.resource_titles();
        let selected = self
            .room
            .document
            .filter(|id| documents.iter().any(|r| r.0 == *id))
            .or_else(|| {
                self.room
                    .library
                    .shelf
                    .tabs
                    .iter()
                    .rev()
                    .find(|id| documents.iter().any(|r| r.0 == **id))
                    .copied()
            })
            .or_else(|| documents.first().map(|r| r.0));
        let Some(id) = selected else {
            self.notice = Some("当前范围暂无已载入的资料。请从目录与集合打开原文。".into());
            cx.notify();
            return;
        };
        if self.sending || self.form.is_some() || self.room.decision.is_some() {
            return;
        }
        self.open_resource(id, w, cx);
        if self.room.document == Some(id) && !self.room.editing() {
            self.room.library.map = true;
        }
        cx.notify();
    }
    pub(in crate::desk::ui) fn resource_details_open(&self) -> bool {
        self.room.library.show_details()
    }

    pub(in crate::desk) fn toggle_resource_details(&mut self, cx: &mut Context<Self>) -> bool {
        if self.page != Page::Scopes
            || !self.room.is_journal()
            || self.panels.journal_work.is_some()
            || self.room.editing()
            || self.form.is_some()
            || self.room.decision.is_some()
        {
            return false;
        }
        let lib = &mut self.room.library;
        lib.details = Some(!lib.show_details());
        cx.notify();
        true
    }
    pub(super) fn dismiss_document_layer(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.room.is_journal() {
            return false;
        }
        let lib = &mut self.room.library;
        if lib.narrow && lib.show_details() {
            lib.details = Some(false);
        } else if lib.map {
            lib.map = false;
        } else {
            return false;
        }
        cx.notify();
        true
    }
    pub(super) fn document_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(id) = self.room.document else {
            return false;
        };
        match key {
            "o" => self.open_room_tab(Tab::Journal, w, cx),
            "e" => self.revise_document(id, w, cx),
            "w" => {
                if let Some((doc, revision, _)) = &self.room.opened
                    && *doc == id
                {
                    self.edit_object(Operation::Extract(id, *revision), w, cx);
                }
            }
            "g" => {
                self.remember();
                self.room.library.map = !self.room.library.map;
            }
            "x" => self.close_document(id, w, cx),
            "[" | "]" => {
                let tabs = &self.room.library.shelf.tabs;
                if let Some(index) = tabs.iter().position(|v| *v == id) {
                    let next = if key == "[" {
                        (index + tabs.len() - 1) % tabs.len()
                    } else {
                        (index + 1) % tabs.len()
                    };
                    self.open_resource(tabs[next], w, cx);
                }
            }
            _ => return false,
        }
        cx.notify();
        true
    }
    pub(super) fn hold_document(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(editor) = self.room.editor.as_ref()
            && let Operation::Revise(id) = editor.op
        {
            let mut editor = self.room.editor.take().unwrap();
            editor.discard = false;
            if editor.dirty(cx) {
                self.room.library.shelf.fix(id);
                self.room.library.drafts.insert((editor.scope, id), editor);
                self.notice = Some("草稿仅保留在这个窗口，离开前请保存。".into());
            }
            w.focus(&self.focus, cx);
            cx.notify();
        }
    }
    pub(super) fn revise_document(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.editing()
            || self.room.document != Some(id)
            || self.form.is_some()
            || self.sending
        {
            return;
        }
        if let Some(editor) = self.room.library.drafts.remove(&(self.shown.scope, id)) {
            editor.field.update(cx, |s, cx| s.focus(w, cx));
            self.room.editor = Some(editor);
            self.room.library.map = false;
            self.notice = None;
            cx.notify();
        } else {
            self.edit_object(Operation::Revise(id), w, cx);
        }
    }
    pub(super) fn new_document(
        &mut self,
        heading: Option<String>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.room.editing() {
            return;
        }
        let id = Id::new_v4();
        self.edit_object(Operation::Note(id), w, cx);
        if let Some(edit) = &self.room.editor
            && let Some(title) = heading
        {
            let value = format!("# {title}\n\n");
            edit.field.update(cx, |s, cx| {
                s.set_value(value.clone(), w, cx);
                s.set_cursor_position(end_of_input(&value), w, cx);
            });
        }
    }
    fn close_document(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.form.is_some() {
            return;
        }
        if self.room.editing() {
            self.error = Some("请先保存、保留草稿或取消编辑。".into());
            cx.notify();
            return;
        }
        if self
            .room
            .library
            .drafts
            .contains_key(&(self.shown.scope, id))
        {
            self.open_resource(id, w, cx);
            self.revise_document(id, w, cx);
            self.error = Some("这篇资料有未保存的修改。可以先保存，或按 Esc 核对是否放弃。".into());
            cx.notify();
            return;
        }
        let active = self.room.document == Some(id);
        if active {
            self.room.select(Tab::Journal);
            self.panels.journal_work = None;
        }
        let next = self.room.library.shelf.remove(id);
        if active && let Some(next) = next {
            self.room.select_document(next, true);
        }
        cx.notify();
    }

    pub(in crate::desk) fn work_resource_links(&self, item: Id, cx: &mut Context<Self>) -> Div {
        let mut links = column().flex_none();
        let Some(env) = self.room.visible_env(&self.shown) else {
            return links;
        };
        for relation in env
            .relations
            .iter()
            .filter(|r| r.source == item && r.kind == RelationKind::Describes)
        {
            let Some(doc) = env.resources.iter().find(|r| r.id == relation.target) else {
                continue;
            };
            let (id, rev) = (doc.id, doc.revision);
            links = links.child(
                row()
                    .id(format!("source-{id}"))
                    .min_h(px(32.))
                    .text_size(px(12.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("查看手账来源").build(w, cx)
                    })
                    .child(icon(Icon::Book, colors().subtle))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(colors().accent))
                            .child(label(env, id)),
                    )
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if a.shown.focus == Some(item)
                            && a.form.is_none()
                            && !a.shown.confirm
                            && a.offline.is_none()
                            && a.room.visible_env(&a.shown).is_some_and(|e| {
                                e.relations.iter().any(|r| {
                                    r.source == item
                                        && r.kind == RelationKind::Describes
                                        && r.target == id
                                }) && e.resources.iter().any(|r| r.id == id && r.revision == rev)
                            })
                        {
                            a.open_resource(id, w, cx)
                        }
                    })),
            );
        }
        links
    }
    fn resource_sheet(
        &self,
        env: &Environment,
        id: Id,
        center: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let lib = &self.room.library;
        let Some((opened, rev, text)) = &self.room.opened else {
            return column().p_5().child(caption("正在读取原文…"));
        };
        let Some(doc) = env
            .resources
            .iter()
            .find(|d| d.id == id && *opened == id && *rev == d.revision)
        else {
            return column().p_5().child(caption("正在核对当前版本…"));
        };
        let editable = env.editable && doc.home == self.shown.scope && self.offline.is_none();
        let mut actions = row()
            .flex_none()
            .gap(px(7.))
            .text_size(px(12.))
            .flex_wrap()
            .child(
                control("return-to-period")
                    .px_1()
                    .child(icon(Icon::Left, colors().muted))
                    .child("手账")
                    .on_click(cx.listener(|a, _, w, cx| a.open_room_tab(Tab::Journal, w, cx))),
            )
            .child(
                caption(format!(" /   {}", scope_caption(&self.shown, doc.home)))
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(11.)),
            );
        let pinned = lib.shelf.pinned.contains(&id);
        actions = actions.child(
            control("pin-doc")
                .child(if pinned { "取消置顶" } else { "置顶" })
                .on_click(cx.listener(move |a, _, _, cx| {
                    if a.room.document == Some(id) {
                        let shelf = &mut a.room.library.shelf;
                        shelf.fix(id);
                        if !shelf.pinned.remove(&id) {
                            shelf.pinned.insert(id);
                        }
                        cx.notify();
                    }
                })),
        );
        let map_button = control("document-map")
            .child(icon(Icon::Graph, colors().accent))
            .child(if lib.map {
                "返回原文"
            } else {
                "资料链接"
            })
            .on_click(cx.listener(|a, _, w, cx| {
                a.document_key("g", w, cx);
            }));
        if editable || lib.drafts.contains_key(&(self.shown.scope, id)) {
            let editing = lib.drafts.contains_key(&(self.shown.scope, id));
            actions = actions.child(
                outline("revise")
                    .child(if editing { "继续草稿" } else { "编辑" })
                    .on_click(cx.listener(move |a, _, w, cx| a.revise_document(id, w, cx))),
            );
        } else if doc.home != self.shown.scope && env.scopes.iter().any(|s| s.id == doc.home) {
            let origin = doc.home;
            actions = actions.child(outline("open-home").child("前往归属范围").on_click(
                cx.listener(move |a, _, w, cx| {
                    if !a.sending
                        && a.form.is_none()
                        && !a.room.editing()
                        && a.room.document == Some(id)
                        && a.room.visible_env(&a.shown).is_some_and(|e| {
                            e.resources.iter().any(|r| r.id == id && r.home == origin)
                        })
                    {
                        a.remember();
                        a.room.library.pending_home = Some((origin, id));
                        a.choose_scope(origin, Page::Scopes, w, cx);
                    }
                }),
            ));
        }
        let mut footer = row().flex_none().flex_wrap().text_size(px(12.));
        if editable && doc.media == "text/markdown" {
            let revision = *rev;
            footer = footer.child(
                outline("extract")
                    .child(icon(Icon::Plus, colors().muted))
                    .keep_text_selection("selected-passage")
                    .child("提取工作…")
                    .on_click(cx.listener(move |a, _, w, cx| {
                        a.edit_object(Operation::Extract(id, revision), w, cx)
                    })),
            );
        }
        let paper = column().flex_1();
        if lib.map {
            return paper
                .child(actions.px_4().pt_3().child(map_button))
                .child(self.resource_map(env, id, center, cx))
                .child(footer.px_4().pb_4());
        }
        footer = footer
            .mt(px(18.))
            .pt(px(18.))
            .border_t_1()
            .border_color(rgb(colors().rule))
            .child(map_button);
        let first = lib.place.map_or(0, |p| p.first);
        let lines = lib.current_index.lines;
        let heading = lib
            .current_index
            .headings
            .get(&0)
            .filter(|(level, _)| *level == 1)
            .map(|(_, name)| name.to_owned())
            .or_else(|| env.labels.get(&id).cloned())
            .unwrap_or_else(|| format!("资料 · {}", short(id)));
        // The heading occupies one child. Outline targets retain one child per source line.
        let mut reading = note_sheet(center)
            .id(format!("reading-{id}"))
            .overflow_y_scroll()
            .track_scroll(&lib.scroll)
            .text_size(px(14.))
            .line_height(px(28.))
            .child(
                column()
                    .flex_none()
                    .mb(px(5.))
                    .child(actions)
                    .child(
                        note_title(center)
                            .mt(px(12.))
                            .mb(px(18.))
                            .child(heading.clone()),
                    )
                    .child(
                        caption(format!(
                            "{}    ·    第 {} 版    ·    {} 字节    ·    {}",
                            directory::revision_label(&doc.media),
                            doc.rev,
                            doc.len,
                            if editable {
                                "归属范围"
                            } else if doc.home == self.shown.scope {
                                "只读"
                            } else {
                                "收录 · 在归属范围编辑"
                            }
                        ))
                        .text_size(px(11.))
                        .line_height(px(16.)),
                    ),
            );
        let titles = if lib.current_index.links.is_empty() {
            links::Titles::new()
        } else {
            links::titles(env, self.shown.scope)
        };
        for (index, line) in text.lines().enumerate().skip(first).take(PAGE_LINES) {
            // A journal may use its first plain line as the display title.
            // Keep its original line slot for the outline and revision offsets.
            if index == 0
                && line == heading
                && doc.media == "text/markdown"
                && !line.starts_with(['-', '*', '>', '#', ' ', '\t', '`', '~'])
            {
                reading = reading.child(div().flex_none());
            } else {
                reading = reading.child(self.document_line(index, line, &titles, editable, cx));
            }
        }
        if text.is_empty() {
            reading = reading.child(caption("此版本没有正文。"));
        }
        let mut paper = paper.child(
            reading
                .child(footer)
                .contain_text_selection(format!("document-{id}-{rev}-{first}")),
        );
        if lines > PAGE_LINES {
            let mut foot = row()
                .flex_none()
                .h(px(38.))
                .px_3()
                .child(caption(format!(
                    "第 {} – {} 行 / 共 {lines} 行",
                    first + 1,
                    (first + PAGE_LINES).min(lines)
                )))
                .child(div().flex_1());
            for (name, next) in [
                ("上一页", first.checked_sub(PAGE_LINES)),
                (
                    "下一页",
                    (first + PAGE_LINES < lines).then_some(first + PAGE_LINES),
                ),
            ] {
                if let Some(next) = next {
                    let rev = *rev;
                    foot = foot.child(control(name).child(name).on_click(cx.listener(
                        move |a, _, _, cx| {
                            if a.room.document == Some(id)
                                && a.room.library.place.is_some_and(|p| p.revision == rev)
                            {
                                a.room.library.go_to_line(next);
                                cx.notify();
                            }
                        },
                    )));
                }
            }
            paper = paper.child(foot);
        }
        paper
    }
    pub(super) fn reading_view(
        &self,
        env: &Environment,
        tabs: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let lib = &self.room.library;
        let show = (self.room.document.is_none() || self.room.opened.is_some())
            && lib.show_details()
            && self.panels.journal_work.is_none()
            && self.form.is_none()
            && !self.room.editing();
        let split = show && !lib.narrow;
        let center = if split { width - DETAIL_WIDTH } else { width };
        let mut main = column().flex_1().child(tabs);
        if !show || split {
            main = main.child(if let Some(id) = self.room.document {
                self.resource_sheet(env, id, center, cx)
            } else {
                self.journal_view(env, center, height, cx)
            });
        }
        if !show {
            return main;
        }
        let name = if self.room.document.is_some() {
            "文档检查器"
        } else {
            "本期概览"
        };
        let heading = detail_header(name).child(
            control("close-document-panel")
                .px_1()
                .aria_label("收起侧栏 · F4")
                .child(icon(Icon::Close, colors().muted))
                .on_click(cx.listener(|a, _, _, cx| {
                    a.toggle_resource_details(cx);
                })),
        );
        let contents = column()
            .id("document-details")
            .flex_1()
            .overflow_y_scroll()
            .p(px(17.));
        let details = if let Some(id) = self.room.document {
            self.document_info(env, id, cx)
        } else {
            self.period_info(env, cx)
        };
        if !split {
            return main.child(contents.child(heading.px_0().mb_3()).child(details));
        }
        let panel = column()
            .flex_none()
            .w(px(DETAIL_WIDTH))
            .border_l_1()
            .border_color(rgb(colors().border))
            .child(heading)
            .child(contents.child(details));
        row()
            .flex_1()
            .items_stretch()
            .gap_0()
            .min_w_0()
            .min_h_0()
            .child(main)
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::Member;

    #[test]
    fn only_unfixed_previews_are_replaced_and_closing_returns_the_nearest_tab() {
        let [first, preview, edited, last] = [1, 2, 3, 4].map(Id::from_u128);
        let mut shelf = Shelf::default();
        shelf.open(first, true);
        shelf.open(preview, false);
        shelf.offsets.insert(
            preview,
            ReadingPlace {
                revision: preview,
                first: 0,
                offset: Default::default(),
            },
        );
        shelf.open(edited, false);
        assert_eq!(shelf.tabs, [first, edited]);
        assert!(!shelf.offsets.contains_key(&preview));
        shelf.fix(edited);
        shelf.open(last, false);
        shelf.open(first, false);
        assert_eq!(shelf.preview, Some(last));
        assert_eq!(shelf.tabs, [first, edited, last]);
        shelf.open(last, true);
        assert_eq!(shelf.preview, None);
        assert_eq!(shelf.remove(edited), Some(last));
        assert_eq!(shelf.remove(last), Some(first));
        assert_eq!(shelf.remove(first), None);
        assert!(shelf.tabs.is_empty());
    }

    #[test]
    fn history_keeps_navigation_and_excludes_body_and_confirmation() {
        let [id, rev] = [1, 2].map(Id::from_u128);
        let mut room = Room::default();
        room.select_document(id, true);
        room.library.details = Some(true);
        room.library.map = true;
        room.opened = Some((id, rev, "old".into()));
        let pos = room.position();
        room.home();
        room.restore(pos);
        assert_eq!(room.document, Some(id));
        assert_eq!(room.library.details, Some(true));
        assert!(room.library.map);
        assert!(room.opened.is_none());
        assert!(room.decision.is_none());
        assert!(room.loading.is_none());
    }

    #[test]
    fn a_new_revision_never_inherits_the_previous_page_or_offset() {
        let [id, rev, next] = [1, 2, 3].map(Id::from_u128);
        let mut library = Library::default();
        let text = "正文\n".repeat(PAGE_LINES + 2);
        library.loaded(id, rev, &text, true);
        library.go_to_line(PAGE_LINES + 1);
        let current = library.position().unwrap();
        assert_eq!(current.first, PAGE_LINES);
        library.leave(Some(id));
        library.restore_place(Some(current));
        library.loaded(id, rev, &text, true);
        assert_eq!(library.position().unwrap().first, PAGE_LINES);
        library.loaded(id, next, "短文", true);
        let reset = library.position().unwrap();
        assert_eq!(reset.first, 0);
        assert_eq!(reset.revision, next);
        assert_eq!(reset.offset, Default::default());
    }
    #[test]
    fn membership_neither_grants_access_nor_allows_stale_mentions() {
        let [scope, other, id, rev, other_id, missing] = [1, 2, 3, 4, 5, 6].map(Id::from_u128);
        let mut env = super::super::test_environment(scope, id, rev);
        let mut other_doc = env.resources[0].clone();
        other_doc.home = other;
        other_doc.id = other_id;
        env.resources.push(other_doc);
        env.members.push(Member {
            scope,
            item: missing,
        });
        assert_eq!(visible_documents(&env, scope), [id]);
        env.members.push(Member {
            scope,
            item: other_id,
        });
        assert_eq!(visible_documents(&env, scope), [id, other_id]);

        let mut lib = Library::default();
        lib.shelf.open(id, true);
        lib.shelf.open(other_id, false);
        lib.shelf.pinned.insert(other_id);
        lib.loaded(id, rev, "[[资料]]", true);
        lib.loaded(other_id, rev, "[[资料]]", true);
        lib.reconcile(&env, scope);
        assert_eq!(lib.mentions.len(), 2);
        env.resources.pop();
        env.resources[0].revision = Id::new_v4();
        lib.reconcile(&env, scope);
        assert_eq!(lib.shelf.tabs, [id]);
        assert!(lib.shelf.pinned.is_empty());
        assert!(lib.shelf.preview.is_none());
        assert!(lib.mentions.is_empty());
    }
}
