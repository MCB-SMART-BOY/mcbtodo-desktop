//! The dropdown has a temporary cursor. In the workspace every view and
//! every write follows the same active Desk, including the root.
use super::*;
use chrome::{control, outline};
use gpui_kit::component::input::{Textarea, TextareaState};
use mcbtodo_client::desk::environment::Environment;
use mcbtodo_client::model::workspace::{Cursor, RelationKind, Scope};
use std::collections::{BTreeMap, BTreeSet};
pub(super) mod boundary;
mod directory;
mod documents;
mod journal;
use mcbtodo_client::desk::journal::{Page as Sheet, Period, Scale};
pub(super) mod sets;
#[cfg(all(target_os = "linux", feature = "vault-sources"))]
mod sources;

#[cfg(not(feature = "inbox"))]
const INBOX_HINT: &str = "请先将收件箱条目整理为工作，再安排时间。";

#[cfg(not(feature = "inbox"))]
fn dismiss_inbox_hint(notice: &mut Option<String>) {
    if notice.as_deref() == Some(INBOX_HINT) {
        *notice = None;
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(in crate::desk) enum Tab {
    #[default]
    Directory,
    Journal,
    Boundary,
    Matrix,
    References,
    #[cfg(all(target_os = "linux", feature = "vault-sources"))]
    Sources,
}
#[derive(Clone, Copy)]
enum Operation {
    Child,
    Rename,
    Markdown,
    Text,
    Revise(Id),
    Note(Id),
    Write(Period, Sheet),
    Entry(journal::Entry),
    Extract(Id, Id),
}
struct Editor {
    source: directory::EditSource,
    base: Cursor,
    scope: Id,
    op: Operation,
    field: Entity<TextareaState>,
    initial: String,
    discard: bool,
}
impl Editor {
    fn dirty(&self, cx: &App) -> bool {
        self.field.read(cx).value().as_ref() != self.initial.as_str()
    }
}
#[derive(Clone, Copy, PartialEq)]
pub(in crate::desk) struct Position {
    tab: Tab,
    document: Option<Id>,
    sheet: (Scale, Option<chrono::NaiveDate>, Sheet),
    scroll: gpui_kit::Point<gpui_kit::Pixels>,
    resource_place: Option<documents::ReadingPlace>,
    sets: Option<sets::Lens>,
    directory_focus: Option<(Id, Id)>,
    matrix: gpui_kit::Point<gpui_kit::Pixels>,
    references: gpui_kit::Point<gpui_kit::Pixels>,
    map: bool,
    details: Option<bool>,
}
#[derive(Default)]
pub(in crate::desk) struct Room {
    tab: Tab,
    journal: journal::Book,
    #[cfg(all(target_os = "linux", feature = "vault-sources"))]
    sources: sources::Sources,
    pub(super) inventory: Option<Environment>,
    #[cfg(feature = "inbox")]
    pub(super) inbox: Vec<usize>,
    #[cfg(feature = "inbox")]
    pub(in crate::desk) moved_inbox: Option<(Id, Id)>,
    pub(super) inventory_error: Option<String>,
    observed_scope: Option<Id>,
    pub(in crate::desk) load: u64,
    editor: Option<Editor>,
    picker: Option<Option<Id>>,
    directory_focus: Option<(Id, Id)>,
    // History only carries an object ID. The current environment must
    // independently authorize the revision before any content is shown.
    document: Option<Id>,
    library: documents::Library,
    decision: Option<(Cursor, ResourceEdit)>,
    loading: Option<(Id, Id)>,
    opened: Option<(Id, Id, String)>,
    sets: sets::Lens,
    matrix_scroll: ScrollHandle,
    reference_scroll: ScrollHandle,
    pub(super) jump: Option<(Id, Id, bool)>,
}
fn wants_inventory(page: Page, mode: Mode, local: bool) -> bool {
    page == Page::Scopes
        || (matches!(page, Page::Board | Page::Review)
            && (local || mode == Mode::Graph || (cfg!(feature = "inbox") && mode == Mode::Items)))
}

impl Room {
    // A renewed grant may expose fewer documents even when the board cursor
    // and date have not moved. Keep local edits, never the old read model.
    pub(in crate::desk) fn invalidate_access(&mut self) {
        let drafts = std::mem::take(&mut self.library.drafts);
        *self = Self {
            tab: self.tab,
            editor: self.editor.take(),
            load: self.load.wrapping_add(1),
            ..Default::default()
        };
        self.library.drafts = drafts;
    }

    // A Scope read can finish after Escape has returned to the board.
    // Its reply, including an error, belongs only to the requesting views.
    fn accepts_load(&self, ticket: u64, scope: Id, wanted: bool) -> bool {
        ticket == self.load && self.observed_scope == Some(scope) && wanted
    }
    /// A lookup may open a document before the directory has ever been opened.
    pub(super) fn accept_inventory(&mut self, desk: &Desk, env: Environment) {
        if env.cursor != desk.view.cursor || env.date != desk.view.date {
            return;
        }
        self.bind_library(desk);
        self.observed_scope = Some(desk.scope);
        self.sets.bind(&env, desk.scope);
        #[cfg(feature = "inbox")]
        {
            self.inbox = super::agenda::inbox_indices(&env, desk.scope);
        }
        self.library.reconcile(&env, desk.scope);
        self.inventory = Some(env);
        self.inventory_error = None;
    }
    pub(in crate::desk) fn visible_env(&self, desk: &Desk) -> Option<&Environment> {
        self.inventory.as_ref().filter(|env| {
            self.observed_scope == Some(desk.scope)
                && env.cursor == desk.view.cursor
                && env.date == desk.view.date
        })
    }
    pub(in crate::desk) fn tab(&self) -> Tab {
        self.tab
    }
    pub(in crate::desk) fn show_home(&mut self) {
        self.select(Tab::Journal);
        self.journal
            .restore((Scale::Day, None, Sheet::Note), Default::default());
    }
    pub(in crate::desk) fn position(&self) -> Position {
        Position {
            tab: self.tab,
            document: self.document,
            sheet: self.journal.position(),
            scroll: self.journal.scroll.offset(),
            resource_place: self.library.position(),
            sets: (!self.browsing()).then(|| self.sets.bookmark()),
            directory_focus: self.directory_focus,
            matrix: self.matrix_scroll.offset(),
            references: self.reference_scroll.offset(),
            map: self.library.map,
            details: self.library.details,
        }
    }
    pub(in crate::desk) fn restore(&mut self, pos: Position) {
        self.select(pos.tab);
        if let Some(mut sets) = pos.sets {
            if let (Some(env), Some(scope)) = (&self.inventory, self.observed_scope) {
                sets.bind(env, scope);
            }
            self.sets = sets;
        }
        if let Some(id) = pos.document {
            self.select_document(id, true);
            self.library.restore_place(pos.resource_place);
            self.library.map = pos.map;
        }
        self.library.details = pos.details;
        self.directory_focus = pos.directory_focus;
        self.matrix_scroll.set_offset(pos.matrix);
        self.reference_scroll.set_offset(pos.references);
        self.journal.restore(pos.sheet, pos.scroll);
    }
    pub(in crate::desk) fn is_journal(&self) -> bool {
        self.tab == Tab::Journal
    }
    pub(in crate::desk) fn source_loading(&self) -> bool {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.tab == Tab::Sources {
            return self.sources.loading();
        }
        false
    }
    pub(in crate::desk) fn finish_edit(&mut self) {
        // This hook only fires for an acknowledged write. The destination
        // remains an identity until the new inventory validates the revision.
        if let Some(Editor {
            op: Operation::Note(id),
            ..
        }) = self.editor.take()
        {
            self.select_document(id, true);
        }
        self.picker = None;
    }

    pub(in crate::desk) fn unsaved(&self, cx: &App) -> bool {
        self.draft_count(cx) != 0
    }
    fn active_draft(&self, cx: &App) -> Option<Id> {
        self.editor
            .as_ref()
            .filter(|edit| edit.dirty(cx) || edit.field.read(cx).is_composing())
            .map(|edit| edit.scope)
    }
    pub(in crate::desk) fn draft_count(&self, cx: &App) -> usize {
        self.library.drafts.len() + usize::from(self.active_draft(cx).is_some())
    }
    pub(in crate::desk) fn draft_scopes(&self, cx: &App) -> Vec<Id> {
        self.library
            .drafts
            .keys()
            .map(|(scope, _)| *scope)
            .chain(self.active_draft(cx))
            .collect()
    }
    pub(in crate::desk) fn editing(&self) -> bool {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.sources.composing() {
            return true;
        }
        self.editor.is_some()
    }
    pub(super) fn home(&mut self) {
        self.select(Tab::Directory);
    }
    fn browsing(&self) -> bool {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.tab == Tab::Sources {
            return true;
        }
        matches!(self.tab, Tab::Directory | Tab::Journal)
    }
    fn select(&mut self, tab: Tab) {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        {
            self.sources = Default::default();
        }
        self.library.leave(self.document);
        self.decision = None;
        self.tab = tab;
        self.picker = None;
        self.document = None;
        self.loading = None;
        self.opened = None;
        self.sets.detail = false;
        self.sets.options = false;
        if self.browsing() || tab == Tab::References {
            self.sets.trial = None;
        }
        if tab == Tab::Boundary && self.sets.pair.1 == 3 {
            self.sets.pair = (0, 1);
        }
    }
}
const DETAIL_WIDTH: f32 = 278.;
const TAB_HEIGHT: f32 = 41.;
const BAR_HEIGHT: f32 = 45.;

fn detail_header(name: &'static str) -> Div {
    row()
        .h(px(BAR_HEIGHT))
        .px(px(15.))
        .gap(px(7.))
        .flex_none()
        .border_b_1()
        .border_color(rgb(colors().border))
        .child(title(name).text_size(px(13.)).flex_1())
}

fn note_sheet(width: f32) -> Div {
    let compact = width < 620.;
    let inset = if compact {
        17.
    } else {
        (width - 800.).max(0.) / 2. + width.min(800.) * 0.08
    };
    column()
        .flex_1()
        .px(px(inset))
        .pt(px(if compact { 21. } else { 34. }))
        .pb(px(if compact { 80. } else { 100. }))
}

fn note_title(width: f32) -> Div {
    div()
        .text_size(px(if width < 620. { 23. } else { 29. }))
        .line_height(px(if width < 620. { 32. } else { 40. }))
        .font_weight(FontWeight::SEMIBOLD)
}

fn page_inset(width: f32) -> f32 {
    ((width - 792.) / 2.).max(if width < 600. { 19. } else { 42. })
}

impl Workbench {
    pub(in crate::desk) fn needs_inventory(&self) -> bool {
        !self.read_denied
            && wants_inventory(
                self.page,
                self.nav.mode,
                self.shown.is_owner() && self.shown.session_id().is_none(),
            )
    }

    fn room_navigation_ready(&mut self, cx: &mut Context<Self>) -> bool {
        if self.sending || self.nav.shift.is_some() {
            return false;
        }
        if self.room.editor.as_ref().is_some_and(|edit| edit.dirty(cx)) {
            self.error = Some("还有未保存的文字。按 Ctrl ↵ 保存，或按 Esc 取消。".into());
            cx.notify();
            return false;
        }
        self.room.editor = None;
        true
    }
    pub(in crate::desk) fn open_home(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() || self.shown.confirm {
            self.error = Some("请先完成编辑或退出当前确认，再返回首页。".into());
            cx.notify();
            return;
        }
        if !self.room_navigation_ready(cx) {
            return;
        }
        if self.offline.is_some() {
            self.error = Some("请重新连接后再打开主页。".into());
            cx.notify();
            return;
        }
        self.remember();
        self.scope_picker = false;
        self.submit(Source::Home, w, cx);
    }
    pub(in crate::desk) fn open_room_tab(
        &mut self,
        tab: Tab,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.as_ref().is_some_and(|f| f.page == Page::Scopes)
            || !self.room_navigation_ready(cx)
        {
            return;
        }
        self.remember();
        self.room.select(tab);
        self.panels.journal_work = None;
        #[cfg(not(feature = "inbox"))]
        dismiss_inbox_hint(&mut self.notice);
        self.navigate(Page::Scopes, w, cx);
    }
    pub(in crate::desk) fn refresh_room(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.read_denied || self.room.visible_env(&self.shown).is_some() {
            return;
        }
        // Inbox membership belongs to the old inventory, even on a live refresh.
        #[cfg(not(feature = "inbox"))]
        dismiss_inbox_hint(&mut self.notice);
        // A new scope never inherits the previous scope's preview or document body.
        // An explicit “原归属” jump is replayed only after the destination is accepted.
        self.room.bind_library(&self.shown);
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        {
            self.room.sources = Default::default();
        }
        self.room.observed_scope = Some(self.shown.scope);
        self.room.decision = None;
        self.room.inventory = None;
        self.room.inventory_error = None;
        self.room.loading = None;
        self.room.picker = None;
        self.room.sets.trial = None;
        self.room.load += 1;
        let ticket = self.room.load;
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { desk.environment_if_current() })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app
                    .room
                    .accepts_load(ticket, app.shown.scope, app.needs_inventory())
                {
                    return;
                }
                match result {
                    Ok(Some(env))
                        if env.cursor == app.shown.view.cursor
                            && env.date == app.shown.view.date =>
                    {
                        app.room.accept_inventory(&app.shown, env);
                    }
                    Ok(_) => return,
                    Err(e) if app.page == Page::Scopes || app.nav.mode == Mode::Graph => {
                        app.error = Some(format!("{e:#}"));
                    }
                    Err(e) => app.room.inventory_error = Some(format!("{e:#}")),
                }
                cx.notify()
            });
        })
        .detach();
    }
    pub(in crate::desk) fn finish_room_jump(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "inbox")]
        if let Some((home, id)) = self.room.moved_inbox.take()
            && home == self.shown.scope
        {
            self.set_mode(Mode::Items, w, cx);
            self.nav.filter = Filter::Inbox;
            self.clear_search(w, cx);
            // Ignore any selection restored from an earlier visit. Only the
            // exact moved ID can resolve in the refreshed destination inventory.
            self.nav.inbox_focus = Some(id);
            self.nav.query = id.to_string();
            self.nav.inbox_list.scroll_to_item(0, ScrollStrategy::Top);
            self.nav.hide_details = false;
            self.nav.compact_details = self.needs_detail_sheet(w);
            self.notice = Some("收件已移入当前范围，按原编号定位。".into());
            return;
        }
        if let Some((scope, work, graph)) = self.room.jump.take()
            && scope == self.shown.scope
        {
            if !self.shown.view.rows.iter().any(|r| r.item.id == work) {
                self.error = Some("原工作已无法查看，请重新选择。".into());
                cx.notify();
                return;
            }
            self.inspect_visible_work(work, w, cx);
            if graph {
                self.set_mode(Mode::Graph, w, cx);
            }
        }
    }
    fn open_item(&mut self, id: Id, graph: bool, w: &mut Window, cx: &mut Context<Self>) {
        let item = self
            .room
            .visible_env(&self.shown)
            .and_then(|env| env.items.iter().find(|item| item.id == id));
        if item.is_some_and(|item| item.inbox) {
            #[cfg(feature = "inbox")]
            self.show_inbox(id, w, cx);
            #[cfg(not(feature = "inbox"))]
            {
                self.notice = Some(INBOX_HINT.into());
            }
            cx.notify();
            return;
        }
        if self.shown.view.rows.iter().any(|r| r.item.id == id) {
            self.inspect_visible_work(id, w, cx);
            if graph {
                self.set_mode(Mode::Graph, w, cx);
            }
        } else if let Some(item) = item {
            let home = item.home;
            self.room.jump = Some((home, id, graph));
            self.choose_scope(home, Page::Board, w, cx);
        }
    }
    pub(super) fn dismiss_room(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.sending {
            return true;
        }
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.room.tab == Tab::Sources && self.dismiss_source(w, cx) {
            return true;
        }
        if self.room.decision.take().is_some() {
            cx.notify();
            return true;
        }
        if !self.room.editing() && self.dismiss_document_layer(cx) {
            return true;
        }
        if let Some(edit) = &mut self.room.editor
            && edit.dirty(cx)
            && !edit.discard
        {
            edit.discard = true;
            self.error = Some("还有未保存的文字。再次按 Esc 放弃修改，或按 Ctrl ↵ 保存。".into());
            cx.notify();
            return true;
        }
        if self.room.editor.take().is_some() {
            w.focus(&self.focus, cx);
        } else if self.room.picker.take().is_none() {
            if self.room.document.is_some() {
                self.room.select(Tab::Journal);
            } else if self.room.sets.detail {
                self.room.sets.detail = false;
            } else if self.room.sets.options {
                self.room.sets.options = false;
            } else if self.room.tab != Tab::Directory {
                self.room.home();
            } else {
                return false;
            }
        }
        self.error = None;
        cx.notify();
        true
    }
    pub(super) fn toggle_sets(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.remember();
        if self.page == Page::Scopes && !self.room.browsing() {
            self.room.home();
            self.navigate(Page::Board, w, cx);
        } else {
            self.room.select(Tab::Boundary);
            if self.page != Page::Scopes {
                self.navigate(Page::Scopes, w, cx);
            }
            cx.notify();
        }
    }
    pub(super) fn enter_room(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.editing() || self.form.as_ref().is_some_and(|f| f.page == Page::Scopes) {
            return;
        }
        if self.room.decision.is_some() {
            self.confirm_resource_change(w, cx);
            return;
        }
        if let Some(id) = self.room.document {
            self.revise_document(id, w, cx);
        } else if self.room.tab == Tab::Journal {
            self.edit_journal_page(self.room.journal.page(), w, cx);
        } else if self.room.tab == Tab::Directory {
            if let Some((id, _, _)) = &self.room.opened {
                self.edit_object(Operation::Revise(*id), w, cx);
            } else if self.room.picker.is_none() && self.room.document.is_none() {
                self.choose_scope(self.shown.scope, Page::Chat, w, cx);
            }
        } else {
            self.scope_key("enter", w, cx)
        }
    }
    fn select_neighbor(&mut self, by: isize, w: &mut Window, cx: &mut Context<Self>) {
        let scopes = &self.shown.scopes;
        if let Some(index) = scopes.iter().position(|s| s.id == self.shown.scope)
            && let Some(scope) = scopes.get(index.saturating_add_signed(by))
            && scope.id != self.shown.scope
        {
            self.choose_scope(scope.id, Page::Scopes, w, cx);
        }
    }
    pub(super) fn room_step(&mut self, by: isize, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.editing()
            || self.sending
            || self.form.as_ref().is_some_and(|f| f.page == Page::Scopes)
        {
            return;
        }
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.room.tab == Tab::Sources {
            self.source_step(by, cx);
            return;
        }
        if !self.room.browsing()
            && self.panes(f32::from(w.viewport_size().width)).paper_width() < 930.
        {
            self.room.sets.options = false;
            self.room.sets.detail = false;
        }
        if self.room.browsing() {
            self.select_neighbor(by, w, cx);
        } else if self.room.tab == Tab::References {
            let width = self
                .panes(w.viewport_size().width.to_f64() as f32)
                .paper_width();
            if let Some(env) = &self.room.inventory
                && let Some(index) = self.room.sets.step_reference(env, width, by)
            {
                self.room.reference_scroll.scroll_to_item(index);
                cx.notify();
            }
        } else if let Some(env) = &self.room.inventory {
            let index = self.room.sets.step(env, self.room.tab, by);
            if self.room.tab == Tab::Matrix {
                self.room.matrix_scroll.scroll_to_item(index);
            }
            cx.notify();
        }
    }
    pub(super) fn scope_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.room.editing()
            || self.sending
            || self.form.as_ref().is_some_and(|f| f.page == Page::Scopes)
        {
            return;
        }
        if self.room.decision.is_some() {
            return;
        }
        if self.room.document.is_some() && self.document_key(key, w, cx) {
            return;
        }
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.room.tab == Tab::Sources && !matches!(key, "0" | "1" | "2" | "3" | "4" | "d" | "b")
        {
            self.source_key(key, w, cx);
            return;
        }
        if self.room.browsing() && self.journal_key(key, w, cx) {
            return;
        }
        match key {
            "f4" if self.room.is_journal() => self.details(w, cx),
            "0" => {
                self.remember();
                self.room.home()
            }
            "1" => self.open_room_tab(Tab::Boundary, w, cx),
            "2" => self.open_room_tab(Tab::Matrix, w, cx),
            "3" => self.open_room_tab(Tab::References, w, cx),
            #[cfg(all(target_os = "linux", feature = "vault-sources"))]
            "4" => self.open_room_tab(Tab::Sources, w, cx),
            "o" if !self.room.browsing()
                && self.panes(f32::from(w.viewport_size().width)).paper_width() < 930. =>
            {
                let sets = &mut self.room.sets;
                sets.options = !sets.options && !sets.detail;
                sets.detail = false;
            }
            "j" | "k" => self.room_step(if key == "j" { 1 } else { -1 }, w, cx),
            "r" if !self.room.browsing() => {
                self.room.sets = sets::Lens::default();
                if let Some(env) = &self.room.inventory {
                    self.room.sets.bind(env, self.shown.scope);
                }
            }
            "n" if self.room.browsing() => self.edit_object(Operation::Child, w, cx),
            "m" if self.room.browsing() => self.edit_object(Operation::Markdown, w, cx),
            "a" if self.room.browsing() => self.room_add(w, cx),
            "c" => self.choose_scope(self.shown.scope, Page::Chat, w, cx),
            _ if !self.room.browsing() => self.query_key(key, w, cx),
            _ => return,
        }
        cx.notify();
    }
    pub(super) fn fit_sets(&mut self, width: f32) {
        if self.page == Page::Scopes
            && self.room.tab == Tab::Boundary
            && (width < 760.
                || self
                    .room
                    .inventory
                    .as_ref()
                    .is_some_and(|e| self.room.sets.dense(e)))
        {
            self.room.select(Tab::Matrix);
        }
    }
    pub(super) fn scopes(&mut self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.room.tab == Tab::Sources {
            self.prepare_sources(cx);
        }
        self.room.library.narrow = width < 780.;
        self.load_journal(cx);
        self.load_document(cx);
        if self.room.is_journal() && self.room.document.is_none() {
            self.room.journal.prepare_scroll();
        }
        let root = column().flex_1().w_full().bg(rgb(colors().panel));
        let documents = self
            .room
            .is_journal()
            .then(|| self.document_tabs(width, cx));
        if let Some(editor) = &self.room.editor
            && (!self
                .room
                .journal
                .can_edit_inline(editor, self.shown.view.date)
                || self.room.inventory.is_none()
                || self
                    .room
                    .visible_env(&self.shown)
                    .is_none_or(|env| !editor.source.accepts(&editor.base, env, editor.scope)))
        {
            return root
                .children(documents)
                .child(self.editor(editor, width, height, cx));
        }
        let Some(env) = self.room.visible_env(&self.shown) else {
            return root.children(documents).child(
                row().p_5().child(caption("正在核对工作区…")).child(
                    outline("load-again")
                        .child("重新读取")
                        .on_click(cx.listener(|a, _, w, cx| {
                            a.error = None;
                            a.refresh_room(w, cx)
                        })),
                ),
            );
        };
        let Some(scope) = env.scopes.iter().find(|s| s.id == self.shown.scope) else {
            return root
                .children(documents)
                .child(caption("当前范围已不可见，请重新选择。").p_4());
        };
        if let Some((base, edit)) = &self.room.decision {
            return root
                .children(documents)
                .child(self.resource_confirmation(env, base, edit, width, cx));
        }
        if let Some(tabs) = documents {
            return root.child(self.reading_view(env, tabs, width, height - TAB_HEIGHT, cx));
        }
        let mut switch = chrome::segments();
        for (tab, label) in [
            (Tab::Directory, "目录"),
            (Tab::Boundary, "边界"),
            (Tab::Matrix, "成员"),
            (Tab::References, "引用"),
            #[cfg(all(target_os = "linux", feature = "vault-sources"))]
            (Tab::Sources, "来源"),
        ] {
            switch = switch.child(
                chrome::segment(
                    label,
                    self.room.tab == tab,
                    if width < 540. { 49. } else { 74. },
                )
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.room.tab != tab {
                        app.open_room_tab(tab, w, cx);
                    }
                })),
            );
        }
        let mut tabs = row()
            .h(px(BAR_HEIGHT))
            .px_4()
            .flex_none()
            .border_b_1()
            .border_color(rgb(colors().border));
        if width >= 540. {
            tabs = tabs
                .child(title("目录与集合").text_size(px(15.)))
                .child(div().w(px(9.)));
        }
        tabs = tabs.child(switch).child(div().flex_1());
        if !self.room.browsing() && width < 930. {
            let active = self.room.sets.options || self.room.sets.detail;
            tabs = tabs.child(
                outline("set-options")
                    .child(if active {
                        "返回列表   O"
                    } else {
                        "集合选项   O"
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.scope_key("o", w, cx))),
            );
        } else if width >= 690. {
            tabs = tabs.child(caption(scope_caption(&self.shown, scope.id)).truncate());
        }
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        if self.room.tab == Tab::Sources {
            return root.child(tabs).child(self.source_view(env, width, cx));
        }
        if !self.room.browsing() {
            return root.child(tabs).child(self.query_page(
                env,
                width,
                (height - BAR_HEIGHT).max(0.),
                cx,
            ));
        }
        root.child(self.contents(scope, env, tabs, width, width < 670. || height < 525., cx))
    }
    pub(super) fn open_scopes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.room.editing() || self.nav.shift.is_some() {
            return;
        }
        self.picker_scope = self.shown.scope;
        self.scope_picker = true;
        self.completing = None;
        self.move_scope(0, cx);
        w.focus(&self.focus, cx);
        cx.notify();
    }
    pub(super) fn dismiss_scopes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.scope_picker = false;
        if self.page == Page::Chat && self.settings.is_none() {
            self.input.update(cx, |s, cx| s.focus(w, cx));
        } else if self.form.is_some() {
            self.field.update(cx, |s, cx| s.focus(w, cx));
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }
    fn library_has_draft(&self, id: Id) -> bool {
        self.room.library.drafts.keys().any(|(home, _)| *home == id)
    }
    pub(super) fn pick_scope(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || !self.shown.scopes.iter().any(|s| s.id == id) {
            return;
        }
        self.dismiss_scopes(w, cx);
        if id == self.shown.scope {
            return;
        }
        let target = if self.page == Page::Scopes {
            Page::Scopes
        } else if self.page == Page::Chat {
            Page::Chat
        } else {
            Page::Board
        };
        self.choose_scope(id, target, w, cx);
    }
    pub(super) fn manage_scopes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.open_room_tab(Tab::Directory, w, cx);
    }
    pub(super) fn scope_menu(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let choices = self.scope_options(cx);
        let panel = column()
            .absolute()
            .left(px((width - 364.).clamp(12., 182.)))
            .top(px(46.))
            .w(px((width - 24.).min(352.)))
            .h(px((self.shown.scopes.len() as f32 * 46. + 109.)
                .min(height - 72.)
                .min(540.)))
            .occlude()
            .bg(crate::components::frosted_surface())
            .shadow(crate::components::flyout_shadow())
            .border_1()
            .border_color(rgb(colors().border))
            .rounded_xl()
            .overflow_hidden()
            .child(
                row()
                    .flex_none()
                    .h(px(48.))
                    .px_4()
                    .child(title("切换范围").flex_1())
                    .child(caption("↑ ↓ 选择    ↵ 进入")),
            )
            .child(choices)
            .child(
                row()
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(colors().border))
                    .p_3()
                    .child(
                        control("environment")
                            .w_full()
                            .text_color(rgb(colors().accent))
                            .child(icon(Icon::Scope, colors().accent))
                            .child("管理范围、文档和资源")
                            .child(div().flex_1())
                            .child(chrome::key("Ctrl S"))
                            .on_click(cx.listener(|app, _, w, cx| app.manage_scopes(w, cx))),
                    ),
            );
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .id("dismiss-scopes")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_click(cx.listener(|app, _, w, cx| app.dismiss_scopes(w, cx))),
            )
            .child(panel)
    }
    fn scope_option(&self, index: usize, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let scope = &desk.scopes[index];
        let id = scope.id;
        let selected = id == self.picker_scope;
        // The server sends a pre-order traversal. Show only visible parents,
        // capping visual indentation so deeply nested names still fit.
        let mut parent = scope.home;
        let mut indent = 0.;
        for ancestor in desk.scopes[..index].iter().rev() {
            if parent.is_none() || indent >= 90. {
                break;
            }
            if Some(ancestor.id) == parent {
                indent += 18.;
                parent = ancestor.home;
            }
        }
        let mut entry = row()
            .id(("scope-entry", index))
            .h(px(42.))
            .w_full()
            .gap_3()
            .pl(px(12. + indent))
            .pr_2()
            .rounded_md()
            .cursor_pointer()
            .bg(rgb(if selected {
                colors().select
            } else {
                colors().panel
            }))
            .hover(move |v| {
                v.bg(rgb(if selected {
                    colors().select
                } else {
                    colors().hover
                }))
            })
            .child(if scope.home.is_none() {
                icon(Icon::Scope, colors().accent)
            } else {
                icon(
                    Icon::Folder,
                    if selected {
                        colors().accent
                    } else {
                        colors().muted
                    },
                )
            })
            .child(div().flex_1().truncate().child(scope.name.clone()))
            .on_click(cx.listener(move |app, _: &gpui_kit::ClickEvent, w, cx| {
                app.pick_scope(id, w, cx);
            }));
        if id == desk.scope {
            entry = entry.child(icon(Icon::Check, colors().accent));
        } else if self.has_draft(id) || self.library_has_draft(id) {
            entry = entry.child(caption("草稿").text_color(rgb(colors().amber)));
        } else if scope.project.is_some() {
            entry = entry.child(icon(Icon::Calendar, colors().muted));
        }
        div().h(px(46.)).px_3().child(entry)
    }

    fn scope_options(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        uniform_list(
            "scope-options",
            self.shown.scopes.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter(|&i| i < app.shown.scopes.len())
                    .map(|i| app.scope_option(i, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scope_scroll)
        .w_full()
        .flex_1()
    }
}

#[cfg(not(feature = "inbox"))]
#[test]
fn refreshing_inbox_membership_only_dismisses_the_inbox_hint() {
    let mut notice = Some(INBOX_HINT.to_string());
    dismiss_inbox_hint(&mut notice);
    assert!(notice.is_none());
    notice = Some("已创建".into());
    dismiss_inbox_hint(&mut notice);
    assert_eq!(notice.as_deref(), Some("已创建"));
}

#[cfg(test)]
fn test_environment(scope: Id, id: Id, revision: Id) -> Environment {
    serde_json::from_value(serde_json::json!({
        "cursor":{"root":scope,"epoch":Id::new_v4(),"seq":1,"digest":"original"},
        "date":"2026-12-22",
        "scopes":[{"id":scope,"home":null,"rev":1,"name":"资料","project":null}],
        "resources":[{"home":scope,"id":id,"media":"text/markdown","rev":1,
            "revision":revision,"hash":"content","len":10}],
        "items":[],"labels":{},"members":[],"relations":[],"today":[],"editable":true
    }))
    .unwrap()
}

#[test]
fn leaving_scope_view_discards_late_replies_before_they_mask_a_draft() {
    let scope = Id::from_u128(1);
    let room = Room {
        observed_scope: Some(scope),
        load: 3,
        ..Room::default()
    };
    assert!(room.accepts_load(3, scope, true));
    assert!(!room.accepts_load(3, scope, false));
    assert!(!room.accepts_load(3, Id::from_u128(2), true));
    assert!(!room.accepts_load(2, scope, true));
    assert!(wants_inventory(Page::Scopes, Mode::Week, false));
    assert!(!wants_inventory(Page::Board, Mode::Week, false));
    assert!(wants_inventory(Page::Board, Mode::Week, true));
    assert!(!wants_inventory(Page::Chat, Mode::Graph, true));
    assert!(wants_inventory(Page::Board, Mode::Graph, false));
    assert!(wants_inventory(Page::Review, Mode::Graph, false));
    assert_eq!(
        wants_inventory(Page::Board, Mode::Items, false),
        cfg!(feature = "inbox")
    );
}
