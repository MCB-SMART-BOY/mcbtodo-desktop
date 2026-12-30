//! Window-local document tabs hold identities and offsets, never authority.
//! All content, names and relationships are reprojected from the visible inventory.
use super::*;
use directory::{label, short};
use gpui_kit::base::{ElementExt as _, SelectableText};

mod actions;
mod index;
mod links;
mod map;
mod reading;
mod tabs;
pub(super) use actions::{Menu, header_prefix};
pub(super) use map::MapPlace;
use prose::{Outline, outline_of};

#[derive(Default)]
struct Inspector {
    expanded: [Option<Id>; 4],
    hidden: bool,
    dock: Option<f32>,
    overlay: bool,
}

impl Inspector {
    fn visible(&self) -> bool {
        if self.dock.is_none() {
            self.overlay
        } else {
            !self.hidden
        }
    }
    fn toggle(&mut self) {
        if self.dock.is_none() {
            self.overlay = !self.overlay;
        } else {
            self.hidden = !self.hidden;
        }
    }
}

use gpui_kit::{ListAlignment, ListOffset, ListState, list};
#[derive(Clone, Copy, PartialEq)]
pub(super) struct ReadingPlace {
    revision: Id,
    offset: ListOffset,
    target: Option<usize>,
    hit_byte: Option<usize>,
}

#[derive(Default)]
pub(super) struct Shelf {
    tabs: Vec<Id>,
    recent: Option<Id>,
    preview: Option<Id>,
    pinned: BTreeSet<Id>,
    offsets: BTreeMap<Id, ReadingPlace>,
}
impl Shelf {
    fn open(&mut self, id: Id, fix: bool) {
        self.recent = Some(id);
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
    reader: Option<ListState>,
    spotlight: Option<usize>,
    place: Option<ReadingPlace>,
    strip: ScrollHandle,
    tree_scroll: UniformListScrollHandle,
    inspector: Inspector,
    pub(super) map: Option<map::ReferenceMap>,
    current_index: Outline,
    sections: reading::Sections,
    find: Option<reading::Find>,
    pending_line: Option<(Id, Id, usize)>,
    link_ticket: u64,
    pub(super) entry_dates: BTreeMap<Id, chrono::NaiveDate>,
    mentions: BTreeMap<Id, index::Mentions>,
    indexing: Option<(u64, Id, Id)>,
    failed: BTreeMap<Id, Id>,
    pending_index: Vec<(Id, Id)>,
    categories: BTreeMap<Id, &'static str>,

    pub(super) menu: Option<Menu>,
    folded: BTreeSet<&'static str>,
    pending_home: Option<(Id, Id)>,
}

impl Library {
    pub(super) fn position(&self) -> Option<ReadingPlace> {
        self.place.map(|p| ReadingPlace {
            offset: self
                .reader
                .as_ref()
                .map_or(p.offset, |r| self.source_offset(r.logical_scroll_top())),
            ..p
        })
    }
    pub(super) fn restore_place(&mut self, place: Option<ReadingPlace>) {
        self.place = place;
        if self.reader.is_some() {
            self.scroll_source(place.map(|p| p.offset).unwrap_or_default());
        }
    }
    pub(super) fn leave(&mut self, id: Option<Id>) {
        if let (Some(id), Some(place)) = (id, self.position()) {
            self.shelf.offsets.insert(id, place);
        }
        self.link_ticket = self.link_ticket.wrapping_add(1);
        self.place = None;
        self.close_map();
        self.menu = None;
        self.current_index = Outline::default();
        self.sections = Default::default();
        self.find = None;
        self.pending_line = None;
        self.reader = None;
        self.spotlight = None;
    }
    pub(super) fn reconcile(&mut self, env: &Environment, scope: Id) {
        self.entry_dates = journal::entry_dates(env, scope);
        let available: BTreeMap<_, _> = env.resources.iter().map(|r| (r.id, r.revision)).collect();
        if self
            .find
            .as_ref()
            .is_some_and(|f| available.get(&f.doc.0) != Some(&f.doc.1))
        {
            self.find = None;
            self.spotlight = None;
        }
        if self
            .pending_line
            .is_some_and(|(id, rev, _)| available.get(&id) != Some(&rev))
        {
            self.pending_line = None;
        }
        self.shelf
            .tabs
            .retain(|id| available.contains_key(id) || self.drafts.contains_key(&(scope, *id)));
        self.shelf.preview = self.shelf.preview.filter(|id| self.shelf.tabs.contains(id));
        self.shelf.pinned.retain(|id| available.contains_key(id));
        self.shelf
            .offsets
            .retain(|id, place| available.get(id) == Some(&place.revision));
        let visible = visible_documents(env, scope)
            .into_iter()
            .collect::<BTreeSet<_>>();
        self.mentions
            .retain(|id, entry| visible.contains(id) && available.get(id) == Some(&entry.revision));
        self.indexing = None;
        self.failed.clear();
        self.categories = tabs::document_groups(env, scope, &self.entry_dates);
        self.pending_index = env
            .resources
            .iter()
            .rev()
            .filter(|d| {
                d.media == "text/markdown"
                    && visible.contains(&d.id)
                    && !self.mentions.contains_key(&d.id)
            })
            .map(|d| (d.id, d.revision))
            .collect();
    }
    #[cfg(test)]
    fn loaded(&mut self, id: Id, revision: Id, text: &str, markdown: bool) {
        self.install(id, revision, outline_of(text, markdown));
    }

    pub(super) fn install(&mut self, id: Id, revision: Id, index: Outline) {
        let place = self
            .position()
            .filter(|p| p.revision == revision)
            .unwrap_or(ReadingPlace {
                revision,
                offset: Default::default(),
                target: None,
                hit_byte: None,
            });
        self.current_index = index;
        self.find = None;
        self.sections = reading::Sections::new(&self.current_index, self.skip_title());
        self.spotlight = None;
        // The header replaces a leading H1. Each other row covers one complete
        // Markdown block, so arbitrary file line numbers never divide a table or fence.
        let reader = ListState::new(self.sections.count, ListAlignment::Top, px(300.));
        reader.scroll_to(place.offset);
        self.reader = Some(reader);
        self.place = Some(place);
        if let Some((doc, rev, line)) = self.pending_line.take()
            && (doc, rev) == (id, revision)
        {
            self.go_to_line(line);
            self.spotlight = self.place.and_then(|p| p.target);
        }
        self.mentions.insert(
            id,
            index::Mentions::from_outline(revision, &self.current_index),
        );
        self.failed.remove(&id);
    }
    fn leading_title(&self) -> Option<&str> {
        let block = self.current_index.blocks.first()?;
        if !block.heading || block.line != 0 {
            return None;
        }
        let (depth, name) = self.current_index.headings.get(&0)?;
        (*depth == 1).then_some(name.as_str())
    }

    fn skip_title(&self) -> usize {
        usize::from(self.leading_title().is_some())
    }
    fn go_to_line(&mut self, index: usize) {
        if self.reader.is_some() {
            let item_ix = if self.current_index.blocks.is_empty() {
                index.saturating_add(1).min(self.current_index.plain.len())
            } else {
                let end = self
                    .current_index
                    .blocks
                    .partition_point(|b| b.line <= index);
                end.saturating_sub(self.skip_title())
            };
            if self.sections.closed.remove(&item_ix) {
                self.sections.rebuild();
                self.reset_list();
            }
            if let Some(place) = &mut self.place {
                place.target = Some(item_ix);
                place.hit_byte = None;
            }
            self.scroll_source(ListOffset {
                item_ix,
                offset_in_item: px(0.),
            });
        }
    }
    pub(super) fn reading_byte(&self) -> Option<usize> {
        let list = self.reader.as_ref()?;
        let slot = self
            .place
            .and_then(|place| place.target)
            .filter(|ix| {
                self.sections
                    .visible(*ix)
                    .and_then(|i| list.bounds_for_item(i))
                    .is_some_and(|bounds| bounds.intersects(&list.viewport_bounds()))
            })
            .unwrap_or_else(|| self.source_offset(list.logical_scroll_top()).item_ix);
        if let Some(place) = self.place
            && place.target == Some(slot)
            && let Some(byte) = place.hit_byte
        {
            return Some(byte);
        }
        if slot == 0 {
            return Some(0);
        }
        if let Some(line) = self.current_index.plain.get(slot - 1) {
            return Some(line.start);
        }
        let block = self
            .current_index
            .blocks
            .get(slot - 1 + self.skip_title())?;
        Some(block.bytes.start)
    }
    fn close_map(&mut self) {
        self.map = None;
        self.inspector.overlay = false;
    }
    // All three views share the same dock. Neither switching from the reader
    // to its graph nor shrinking the window may replace the content.
    pub(super) fn resize(&mut self, width: f32, viewport: f32) {
        let detail = crate::components::detail_width(viewport);
        self.inspector.dock = (width - detail >= map::MIN_CANVAS).then_some(detail);
        if self.inspector.dock.is_some() {
            self.inspector.overlay = false;
        }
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
        self.library.indexing = None;
        self.library.failed.clear();
        self.library.pending_index.clear();
        self.library.categories.clear();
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
            self.library.strip.scroll_to_item(n);
        }
    }
}

use mcbtodo_client::desk::environment::visible_documents;
/// Directory membership is independent of both ownership and read permission.
/// Only the resident's already authorized resources can enter this set.
struct VisibleDocument {
    id: Id,
    revision: Id,
    markdown: bool,
}

fn visible_entries(env: &Environment, scope: Id) -> impl Iterator<Item = VisibleDocument> {
    let visible = visible_documents(env, scope)
        .into_iter()
        .collect::<BTreeSet<_>>();
    env.resources
        .iter()
        .filter(move |r| visible.contains(&r.id))
        .map(|r| VisibleDocument {
            id: r.id,
            revision: r.revision,
            markdown: r.media == "text/markdown",
        })
}

impl Workbench {
    pub(in crate::desk) fn resource_titles(&self) -> Vec<(Id, String)> {
        let Some(env) = self.room.visible_env(&self.shown) else {
            return Vec::new();
        };
        visible_documents(env, self.shown.scope)
            .into_iter()
            .map(|id| {
                let name = self
                    .room
                    .library
                    .title(env, id)
                    .map(str::to_owned)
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
        if self.sending
            || self.form.is_some()
            || self.room.decision.is_some()
            || self.room.composing(cx)
        {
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
        self.room.library.close_map();
        if let Some((row, _)) = self
            .document_targets()
            .into_iter()
            .find(|(_, target)| *target == layout::DrawerTarget::Resource(id))
        {
            self.reveal_document_target(row);
        }
        self.error = None;
        self.navigate(Page::Scopes, w, cx);
        cx.notify();
    }
    pub(in crate::desk) fn open_journal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let shelf = &self.room.library.shelf;
        let docs = self.resource_titles();
        if let Some(id) = shelf
            .recent
            .filter(|id| shelf.tabs.contains(id) && docs.iter().any(|x| x.0 == *id))
            .or_else(|| docs.first().map(|x| x.0))
        {
            self.open_resource(id, w, cx);
        } else {
            self.open_room_tab(Tab::Journal, w, cx);
        }
    }
    pub(in crate::desk) fn open_resource_map(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let documents = self.resource_titles();
        let work = if self.page == Page::Board && self.nav.mode == Mode::Graph {
            self.graph_focus().map(|r| r.item.id)
        } else {
            None
        };
        if let (Some(work), Some(env)) = (work, self.room.visible_env(&self.shown)) {
            let linked = env
                .relations
                .iter()
                .filter(|r| r.kind == RelationKind::Describes && r.source == work)
                .map(|r| r.target)
                .collect::<BTreeSet<_>>();
            let mut sources = documents
                .iter()
                .map(|v| v.0)
                .filter(|id| linked.contains(id));
            if let Some(id) = sources.next() {
                self.map_for_work(work, id, sources.next().is_some(), w, cx);
                return;
            }
        }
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
            self.notice = Some("当前范围暂无已载入的资料。请从目录打开原文。".into());
            cx.notify();
            return;
        };
        if self.sending || self.form.is_some() || self.room.decision.is_some() {
            return;
        }
        self.select_map_node(id, w, cx);
        if work.is_some() {
            self.notice = Some("这项工作没有当前范围内的关联资料，已显示当前范围的引用图。".into());
        }
        cx.notify();
    }
    pub(in crate::desk::ui) fn resource_details_open(&self) -> bool {
        self.room.library.inspector.visible()
    }

    pub(in crate::desk) fn toggle_resource_details(&mut self, cx: &mut Context<Self>) -> bool {
        if self.page != Page::Scopes || self.panels.journal_work.is_some() || self.form.is_some() {
            return false;
        }
        if self.room.editing()
            || self.room_modal_open()
            || self.room.picker.is_some()
            || self.room.decision.is_some()
        {
            return true;
        }
        let wide = self.panes(self.viewport_width()).paper_width() >= SPLIT_WIDTH;
        match self.room.tab {
            Tab::Journal => self.room.library.inspector.toggle(),
            Tab::Directory if wide => self.room.directory_folded ^= true,
            _ if self.room.browsing() => return true,
            _ if wide => self.room.sets_folded ^= true,
            _ => {
                let sets = &mut self.room.sets;
                sets.options = !sets.options && !sets.detail;
                sets.detail = false;
            }
        }
        cx.notify();
        true
    }
    pub(super) fn dismiss_document_layer(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.room.is_journal() {
            return false;
        }
        let lib = &mut self.room.library;
        if lib.menu.take().is_some() {
            cx.notify();
            return true;
        }
        if lib.inspector.overlay {
            lib.inspector.overlay = false;
        } else if lib.map.is_some() {
            lib.close_map();
        } else if lib.find.take().is_some() {
            lib.spotlight = None;
            w.focus(&self.focus, cx);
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
            "f" if !self.room.is_resource_map() => {
                if let Some(place) = self.room.library.place {
                    self.start_find(id, place.revision, w, cx);
                }
            }
            "o" => self.open_room_tab(Tab::Journal, w, cx),
            "e" => self.revise_document(id, w, cx),
            "w" => {
                if let Some((doc, revision, _)) = &self.room.opened
                    && *doc == id
                {
                    self.edit_object(Operation::Extract(id, *revision), w, cx);
                }
            }
            "i" if self.room.is_resource_map() => self.toggle_map_list(cx),
            "g" if self.room.is_resource_map() => self.open_resource(id, w, cx),
            "g" => self.open_resource_map(w, cx),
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
        if self.sending || self.room.composing(cx) {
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
        self.room.library.close_map();
        self.room.library.find = None;
        if let Some(editor) = self.room.library.drafts.remove(&(self.shown.scope, id)) {
            editor.field.update(cx, |s, cx| s.focus(w, cx));
            self.room.editor = Some(editor);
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
            let value = title;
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
        #[cfg(feature = "inbox")]
        if let Some(actions) = self.filed_mail_controls(item, cx) {
            links = links.child(actions);
        }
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
                    .child(icon(Icon::File, colors().subtle))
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
                        if (a.shown.focus == Some(item) || a.inbox_selected(item))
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

        let Some((opened, rev, _)) = &self.room.opened else {
            return column().p_5().child(caption("正在读取原文…"));
        };
        let Some(doc) = env
            .resources
            .iter()
            .find(|d| d.id == id && *opened == id && *rev == d.revision)
        else {
            return column().p_5().child(caption("正在核对当前版本…"));
        };
        let editor = self
            .room
            .editor
            .as_ref()
            .filter(|e| e.in_reader(&self.room, &self.shown));
        let editable = env.editable
            && doc.home == self.shown.scope
            && self.offline.is_none()
            && self.can_write()
            && !lib.drafts.contains_key(&(self.shown.scope, id));
        if editor.is_none_or(|e| matches!(e.document, DocumentEdit::Checklist(_))) {
            let Some(state) = lib.reader.clone() else {
                return column();
            };
            let revision = *rev;
            let owner = cx.weak_entity();
            let origin = prose::Origin {
                id,
                revision,
                edit: editable.then_some(Operation::Revise(id)),
            };
            return column()
                .flex_1()
                .children(
                    editor
                        .is_none()
                        .then(|| self.reading_tools(id, revision, center, cx)),
                )
                .text_size(px(14.))
                .line_height(px(28.))
                .child(
                    column()
                        .flex_1()
                        .child(
                            list(state, move |slot, _, cx| {
                                owner
                                    .update(cx, |a, cx| a.reader_row(slot, origin, center, cx))
                                    .unwrap_or_else(|_| div())
                                    .into_any_element()
                            })
                            .size_full(),
                        )
                        .contain_text_selection(format!("document-{id}-{rev}")),
                );
        }
        self.document_editor(
            editor.unwrap(),
            self.document_actions(env, id, doc.home, None, cx),
            center,
            cx,
        )
    }

    fn locate_passage(&mut self, line: usize, cx: &mut Context<Self>) {
        let lib = &mut self.room.library;
        lib.go_to_line(line);
        lib.spotlight = lib.place.and_then(|place| place.target);
        lib.link_ticket = lib.link_ticket.wrapping_add(1);
        let ticket = lib.link_ticket;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(2200))
                .await;
            let _ = this.update(cx, |a, cx| {
                let lib = &mut a.room.library;
                if lib.link_ticket == ticket {
                    lib.spotlight = None;
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn document_actions(
        &self,
        env: &Environment,
        id: Id,
        home: Id,
        meta: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Div {
        let lib = &self.room.library;
        let mut actions = row()
            .flex_none()
            .min_w_0()
            .gap(px(5.))
            .child(crate::icons::icon_at(Icon::Folder, colors().muted, 14.))
            .child(
                caption(scope_caption(&self.shown, home))
                    .min_w_0()
                    .max_w(gpui_kit::relative(0.35))
                    .truncate(),
            )
            .child(crate::icons::icon_at(Icon::Right, colors().muted, 12.))
            .child(
                caption(self.document_group(id))
                    .min_w_0()
                    .flex_1()
                    .truncate(),
            )
            .children(meta);
        let pinned = lib.shelf.pinned.contains(&id);
        actions = actions.child(
            control("pin-doc")
                .size(px(26.))
                .px_0()
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(if pinned {
                        "取消置顶"
                    } else {
                        "置顶文档"
                    })
                    .build(w, cx)
                })
                .aria_label(if pinned {
                    "取消置顶"
                } else {
                    "置顶文档"
                })
                .child(self.pin_icon(pinned))
                .on_click(cx.listener(move |a, _, _, cx| a.toggle_pin(id, cx))),
        );
        if home != self.shown.scope && env.scopes.iter().any(|s| s.id == home) {
            let origin = home;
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
        actions
    }
    fn reader_row(
        &self,
        slot: usize,
        origin: prose::Origin,
        center: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let prose::Origin { id, revision, edit } = origin;
        let Some(env) = self.room.visible_env(&self.shown) else {
            return div();
        };
        let Some((opened, rev, text)) = &self.room.opened else {
            return div();
        };
        if self.read_denied || self.room.document != Some(id) || (*opened, *rev) != (id, revision) {
            return div();
        }
        let Some(doc) = env
            .resources
            .iter()
            .find(|d| d.id == id && d.revision == revision)
        else {
            return div();
        };
        let editor = self
            .room
            .editor
            .as_ref()
            .filter(|e| e.in_reader(&self.room, &self.shown));
        let text = match editor.map(|e| &e.document) {
            Some(DocumentEdit::Checklist(pending)) => pending,
            _ => text,
        };
        let lib = &self.room.library;
        let editable = edit.is_some();
        let Some(slot) = lib.sections.source(slot) else {
            return div();
        };
        let mut row_base = column().w_full().flex_none().px(px(reading_inset(center)));
        if lib.spotlight == Some(slot) {
            row_base = row_base.bg(rgb(colors().selected_tint));
        }
        let scale = reading_scale(center);
        if let Some(n) = slot.checked_sub(1) {
            if let Some(block) = lib.current_index.blocks.get(n + lib.skip_title()) {
                let content = self.prose_block(block, text, origin, cx);
                if lib.sections.ends.contains_key(&slot) && editor.is_none() {
                    return row_base.child(
                        row()
                            .gap_1()
                            .child(self.section_button(id, revision, slot, cx))
                            .child(content.flex_1().min_w_0()),
                    );
                }
                return row_base.child(content);
            }
            if let Some(line) = lib
                .current_index
                .plain
                .get(n)
                .and_then(|range| text.get(range.clone()))
            {
                return row_base.min_h(px(28.)).child(
                    SelectableText::new(("passage", n), line.to_owned()).document_order(n as u64),
                );
            }
            let mut tail = row_base.pb(px(80. + scale * 20.));
            if text.is_empty() {
                tail = tail.child(caption("此版本没有正文。"));
            }
            if editor.is_none() {
                let mut tools = row().flex_none().flex_wrap().child(
                    control("document-map")
                        .child(icon(Icon::Graph, colors().accent))
                        .child("知识图谱")
                        .on_click(cx.listener(|a, _, w, cx| {
                            a.document_key("g", w, cx);
                        })),
                );
                if editable && doc.media == "text/markdown" {
                    tools = tools.child(
                        outline("extract")
                            .child(icon(Icon::Plus, colors().muted))
                            .keep_text_selection("selected-passage")
                            .child("提取工作…")
                            .on_click(cx.listener(move |a, _, w, cx| {
                                a.edit_object(Operation::Extract(id, revision), w, cx)
                            })),
                    );
                }
                tail = tail.mt(px(8.)).child(pane::rule()).child(tools);
            }
            return tail;
        }
        let detail = if editable {
            format!("{} 字   ·   第 {} 版", lib.current_index.chars, doc.rev)
        } else if doc.home == self.shown.scope {
            format!("第 {} 版   ·   只读", doc.rev)
        } else {
            "收录 · 在归属范围编辑".to_owned()
        };
        let meta = (center >= 490. || !editable)
            .then(|| caption(detail).min_w_0().truncate().text_size(px(12.)));
        let actions = self.document_actions(env, id, doc.home, meta, cx);
        let heading = lib
            .leading_title()
            .map(str::to_owned)
            .or_else(|| env.labels.get(&id).cloned())
            .unwrap_or_else(|| format!("资料 · {}", short(id)));
        row_base.pt(px(14. + scale * 16.)).child(actions).child(
            note_title(center)
                .mt(px(12.))
                .mb(px(14.))
                .child(crate::reading::inline(&heading)),
        )
    }
    pub(super) fn reader_can_toggle(&self) -> bool {
        !self.room.editing() && self.panels.journal_work.is_none() && self.form.is_none()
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
        let show = !(lib.inspector.dock.is_none() && self.room.editing())
            && self.resource_details_open()
            && self.panels.journal_work.is_none()
            && self.form.is_none()
            && (!self.room.editing()
                || self.room_modal_open()
                || self
                    .room
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.in_reader(&self.room, &self.shown)));
        let split = show && lib.inspector.dock.is_some();
        let dock_width = lib.inspector.dock.unwrap_or_default();
        let center = if split { width - dock_width } else { width };
        // A standalone reader only needs outgoing titles, not the reverse index.
        let references = self
            .room
            .document
            .filter(|_| show || lib.map.is_some())
            .map(|_| lib.references(env, self.shown.scope));
        let page = match (self.room.document, references.as_ref(), &lib.map) {
            (Some(id), Some(index), Some(map)) => {
                self.resource_map(env, index, map, id, center, cx)
            }
            (Some(id), _, _) => self.resource_sheet(env, id, center, cx),
            _ => self.journal_view(env, center, height, cx),
        };
        let main = column().relative().flex_1().child(tabs).child(page);
        if !show {
            return main;
        }
        let name = if self.room.document.is_some() {
            "文档检查器"
        } else {
            "本期概览"
        };
        let contents = column()
            .id(format!("document-details-{:?}", self.room.document))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .p(px(17.));
        let details = if let (Some(id), Some(index)) = (self.room.document, references.as_ref()) {
            self.document_info(env, index, id, cx)
        } else {
            self.period_info(env, cx)
        };
        let actual = if split {
            dock_width
        } else if width < 560. {
            width
        } else {
            330.
        };
        let mut panel = pane::frame(Role::Inspect, actual)
            .child(pane::header(name))
            .child(contents.child(details));
        if self.reader_can_toggle() {
            let mut footer = pane::footer();
            if let Some(id) = self.room.document {
                footer = footer.child(
                    control("discuss-document")
                        .aria_label("在会话中询问文档")
                        .child(icon(Icon::Chat, colors().subtle))
                        .child("询问文档")
                        .on_click(cx.listener(move |a, _, w, cx| a.ask_document(id, w, cx))),
                );
            }
            panel = panel.child(
                footer
                    .child(div().flex_1())
                    .child(self.details_toggle(true, cx)),
            );
        }
        if !split {
            return main.child(
                pane::overlay()
                    .child(
                        pane::scrim("dismiss-document-inspector").on_click(cx.listener(
                            |a, _, _, cx| {
                                cx.stop_propagation();
                                a.room.library.inspector.overlay = false;
                                cx.notify();
                            },
                        )),
                    )
                    .child(
                        panel
                            .id("temporary-document-inspector")
                            .shadow(flyout_shadow()),
                    ),
            );
        }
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
                offset: Default::default(),
                target: None,
                hit_byte: None,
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
    fn a_docked_inspector_always_leaves_a_complete_graph_and_the_same_size_reader() {
        let mut library = Library::default();
        for width in 480..=1550 {
            let viewport = width as f32;
            let rail = crate::components::rail_width(viewport, false);
            let paper = viewport - rail - crate::components::trailing_gutter(viewport) - 2.;
            library.resize(paper, viewport);
            let dock = library.inspector.dock;
            assert!(dock.is_none_or(|d| paper - d >= map::MIN_CANVAS));
            if matches!(width, 838 | 839) {
                assert!(dock.is_none());
            }
            if matches!(width, 956 | 957 | 967 | 968 | 1350) {
                assert_eq!(dock, Some(crate::components::detail_width(viewport)));
            }
            library.map = Some(map::ReferenceMap::default());
            library.resize(paper, viewport);
            assert_eq!(library.inspector.dock, dock);
            library.close_map();
        }
    }

    #[test]
    fn temporary_inspector_never_changes_the_docked_preference() {
        let mut lib = Library::default();
        lib.resize(1100., 1350.);
        assert!(lib.inspector.visible());
        lib.map = Some(map::ReferenceMap::default());
        for width in [779., 780., 810.] {
            lib.resize(width, width + 59.);
            assert!(!lib.inspector.visible());
            lib.inspector.toggle();
            assert!(lib.inspector.visible());
            lib.inspector.toggle();
        }
        lib.inspector.toggle();
        lib.close_map();
        assert!(!lib.inspector.visible());
        lib.resize(1100., 1350.);
        assert!(lib.inspector.visible());
        lib.inspector.toggle();
        lib.resize(500., 559.);
        lib.inspector.toggle();
        lib.resize(1100., 1350.);
        assert!(!lib.inspector.visible());
    }

    #[test]
    fn a_new_revision_never_inherits_the_previous_block_or_offset() {
        let [id, rev, next] = [1, 2, 3].map(Id::from_u128);
        let mut library = Library::default();
        let text = "正文\n\n".repeat(400);
        library.loaded(id, rev, &text, true);
        library.go_to_line(660);
        let current = library.position().unwrap();
        assert_eq!(current.offset.item_ix, 331);
        library.leave(Some(id));
        library.restore_place(Some(current));
        library.loaded(id, rev, &text, true);
        assert_eq!(library.position().unwrap().offset.item_ix, 331);
        library.loaded(id, next, "短文", true);
        let reset = library.position().unwrap();
        assert_eq!(reset.offset.item_ix, 0);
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
