//! Window locations are read-only bookmarks. They contain identities and
//! presentation state, never a second copy of a workspace or an edit request.
use super::*;
use chrono::NaiveDate;
use gpui_kit::{Pixels, Point};
use navigation::CalendarDetails;

#[derive(Clone, PartialEq)]
pub(super) struct Location {
    scope: Id,
    #[cfg(feature = "team")]
    run: Option<Id>,
    conversation: Option<Id>,
    page: Page,
    plan: Option<Id>,
    review_picker: bool,
    review_y: Option<(u64, Point<Pixels>, Point<Pixels>)>,
    week_strip: Option<(NaiveDate, u32, Point<Pixels>)>,
    journal_work: Option<Id>,
    date: Option<NaiveDate>,
    board: BoardPosition,
    chat_y: Option<Point<Pixels>>,
    room: Option<ui::scopes::Position>,
}

/// A Scope owns its current projection. Calendar date, selected plan, chat
/// and edit history are already preserved by Desk::enter_scope.
#[derive(Clone, PartialEq)]
struct BoardPosition {
    mode: Mode,
    calendar: navigation::Scale,
    canvas: ui::canvas::Lens,
    item: Option<Id>,
    filter: Filter,
    item_sort: navigation::ItemSort,
    selection: schedule::Selection,
    descendants: bool,
    query: String,
    details: CalendarDetails,
    compact: bool,
    hide: bool,
    detail_expanded: bool,
    plan_timeline: bool,
    review_board: bool,
    #[cfg(feature = "inbox")]
    inbox: Option<(Option<Id>, Option<ui::Origin>, Point<Pixels>)>,
    multi: bool,
    marked: Vec<Id>,
    list_y: Point<Pixels>,
    month_y: Point<Pixels>,
    #[cfg(feature = "team")]
    week_executor: Option<Option<mcbtodo_client::desk::Performer>>,
    week_expanded: bool,
    week_unit: f32,
    week_y: Point<Pixels>,
}

impl BoardPosition {
    fn capture(nav: &Navigation, desk: &Desk, week: &ScrollHandle) -> Self {
        Self {
            mode: nav.mode,
            calendar: nav.calendar,
            canvas: {
                // Local trials must never be reinstated by a bookmark.
                let mut lens = nav.canvas.clone();
                lens.forget_trial();
                lens
            },
            item: desk.focus,
            filter: nav.filter,
            item_sort: nav.item_sort,
            selection: nav.ranges.selection.clone(),
            descendants: nav.ranges.descendants,
            query: nav.query.clone(),
            details: nav.calendar_details,
            compact: nav.compact_details,
            hide: nav.hide_details,
            detail_expanded: nav.detail_expanded,
            plan_timeline: nav.plan_timeline,
            review_board: nav.review_board,
            #[cfg(feature = "inbox")]
            inbox: nav.in_inbox().then(|| {
                (
                    nav.inbox_focus,
                    nav.origin,
                    nav.inbox_list.0.borrow().base_handle.offset(),
                )
            }),
            multi: nav.multi,
            marked: nav.marked.clone(),
            list_y: nav.list.0.borrow().base_handle.offset(),
            month_y: nav.month_scroll.offset(),
            #[cfg(feature = "team")]
            week_executor: nav.week_executor.clone(),
            week_expanded: nav.week_expanded,
            week_unit: nav.week_unit,
            week_y: week.offset(),
        }
    }

    fn restore(self, nav: &mut Navigation, desk: &mut Desk, week: &ScrollHandle) -> Option<String> {
        #[cfg(feature = "team")]
        {
            nav.week_executor = self.week_executor;
        }
        nav.mode = self.mode;
        nav.calendar = self.calendar;
        nav.canvas = self.canvas;
        nav.query = self.query;
        nav.filter = self.filter;
        nav.item_sort = self.item_sort;
        nav.ranges.set(self.selection, self.descendants);
        nav.hide_details = self.hide;
        nav.detail_expanded = self.detail_expanded;
        nav.plan_timeline = self.plan_timeline;
        nav.review_board = self.review_board;
        #[cfg(feature = "inbox")]
        {
            let (focus, origin, offset) = self.inbox.unwrap_or_default();
            nav.origin = origin;
            nav.inbox_focus = focus;
            nav.inbox_list = UniformListScrollHandle::new();
            nav.inbox_list.0.borrow().base_handle.set_offset(offset);
        }
        nav.compact_details = self.compact;
        nav.calendar_details = self.details;
        if let CalendarDetails::Project(id) = self.details
            && !desk
                .scopes
                .iter()
                .any(|s| s.id == id && s.project.is_some())
        {
            nav.calendar_details = CalendarDetails::Work;
        }
        nav.clear_marks();
        nav.marked = self.marked;
        nav.multi = self.multi && !nav.marked.is_empty();
        let lost_marks = nav.retain_marks(desk);
        nav.list = UniformListScrollHandle::new();
        nav.list.0.borrow().base_handle.set_offset(self.list_y);
        nav.month_scroll.set_offset(self.month_y);
        nav.week_expanded = self.week_expanded;
        nav.week_unit = self.week_unit;
        week.set_offset(self.week_y);
        // A focused dependency can sit outside this day's schedule. Preserve
        // its ID when visible to the Scope, never substitute another row.
        desk.focus = self
            .item
            .filter(|&id| desk.view.rows.iter().any(|r| r.item.id == id));
        if self.item != desk.focus {
            nav.compact_details = false;
            nav.detail_expanded = false;
            Some("原工作已不在当前范围，请重新选择。".into())
        } else if nav.mode == Mode::Items
            && !nav.multi
            && !nav.in_inbox()
            && nav.clear_filtered_focus(desk, &nav.indices(desk))
        {
            Some("原工作已不符合当前筛选，请重新选择。".into())
        } else if lost_marks {
            Some("部分工作已不可排期，请核对选区。".into())
        } else {
            None
        }
    }
}

impl Location {
    pub(super) fn changes_scope(&self, desk: &Desk) -> bool {
        self.scope != desk.scope
    }

    pub(super) fn changes_chat(&self, desk: &Desk) -> bool {
        self.changes_scope(desk)
            || self
                .conversation
                .is_some_and(|id| id != desk.conversation_id())
    }

    // Resolve against the resident before changing either stack. Failure
    // leaves both the live Desk and the visible selection unchanged.
    pub(super) fn load(&self, desk: &mut Desk) -> anyhow::Result<bool> {
        // A bookmark identifies content, never a pending decision, even
        // when returning to the very same plan or its conversation.
        let dismiss = desk.confirm;
        if desk.scope == self.scope
            && !dismiss
            && self
                .conversation
                .is_none_or(|id| id == desk.conversation_id())
            && desk.pinned_date() == self.date
            && self
                .plan
                .is_none_or(|id| desk.plan.as_ref().map(|p| p.id) == Some(id))
        {
            return Ok(true);
        }
        let mut next = desk.clone();
        next.enter_scope(self.scope)?;
        if next.pinned_date() != self.date {
            next.set_day(self.date)?;
        }
        if let Some(id) = self.plan
            && next.plan.as_ref().map(|p| p.id) != Some(id)
        {
            next.select_plan(id)?;
        }
        if dismiss && next.confirm {
            next.with_feedback(|desk| desk.execute(DeskAction::Cancel))?;
        }
        // Changing the last active thread updates device-local state. Resolve
        // all fallible workspace lookups before making that selection.
        if let Some(id) = self.conversation
            && id != next.conversation_id()
        {
            next.execute_recorded(DeskAction::Switch(id))?;
        }
        *desk = next;
        Ok(true)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Direction {
    Back,
    Forward,
    Follow,
}

#[derive(Default)]
pub(super) struct Trail {
    scopes: HashMap<Id, BoardPosition>,
    back: Vec<Location>,
    ahead: Vec<Location>,
    pub(super) origin: Option<Location>,
}

impl Trail {
    fn push(stack: &mut Vec<Location>, value: Location) {
        if stack.last() == Some(&value) {
            return;
        }
        if stack.len() >= 100 {
            stack.remove(0);
        }
        stack.push(value);
    }
    pub fn available(&self, back: bool) -> bool {
        !(if back { &self.back } else { &self.ahead }).is_empty()
    }
}

impl Navigation {
    // A work can remain writable in the workspace after disappearing from
    // this list. Polling and restoring history must not pick a substitute.
    pub(super) fn item_focus_visible(&self, desk: &Desk, indices: &[usize]) -> bool {
        desk.focus
            .is_some_and(|id| indices.iter().any(|&i| self.rows(desk)[i].item.id == id))
    }

    fn clear_filtered_focus(&mut self, desk: &mut Desk, indices: &[usize]) -> bool {
        if desk.focus.is_none() || self.item_focus_visible(desk, indices) {
            return false;
        }
        desk.focus = None;
        self.compact_details = false;
        self.detail_expanded = false;
        true
    }

    fn reset_for_new_day(&mut self, previous: NaiveDate, desk: &mut Desk) -> bool {
        if previous == desk.view.date {
            return false;
        }
        // The deadline count opens the date inspector before the requested
        // day arrives. Refresh the day's selection without replacing that
        // inspector with the first work item chosen by reset_focus.
        let details = self.calendar_details;
        self.reset_focus(desk);
        match details {
            CalendarDetails::Date if matches!(self.mode, Mode::Week | Mode::Month) => {
                self.calendar_details = details;
            }
            CalendarDetails::Parallel { date, .. }
                if self.mode == Mode::Week && date == desk.view.date =>
            {
                self.calendar_details = details;
            }
            _ => {}
        }
        true
    }
}

impl Workbench {
    pub(super) fn location(&self) -> Location {
        Location {
            page: self.page,
            scope: self.shown.scope,
            #[cfg(feature = "team")]
            run: self.team_panel.selected_run(&self.shown),
            conversation: (self.page == Page::Chat).then(|| self.shown.conversation_id()),
            date: self.shown.pinned_date(),
            board: BoardPosition::capture(&self.nav, &self.shown, &self.week_scroll),
            plan: if self.page == Page::Review {
                self.shown.plan.as_ref().map(|p| p.id)
            } else {
                None
            },
            room: (self.page == Page::Scopes).then(|| self.room.position()),
            journal_work: self.panels.journal_work.filter(|id| {
                self.page == Page::Scopes && self.room.is_journal() && Some(*id) == self.shown.focus
            }),
            week_strip: self
                .panels
                .week_anchor
                .get()
                .map(|(day, width)| (day, width, self.panels.week_strip.offset())),
            review_picker: self.page == Page::Review && self.review_picker,
            review_y: (self.page == Page::Review && !self.shown.confirm && !self.review_picker)
                .then(|| {
                    (
                        self.shown.view.cursor.seq,
                        self.review_scroll.offset(),
                        self.comparison_scroll.offset(),
                    )
                }),
            chat_y: (!self.follow_latest).then(|| self.history.offset()),
        }
    }

    pub(super) fn reconcile_navigation(&mut self, desk: &mut Desk, traveling: bool, refresh: bool) {
        if self.shown.scope != desk.scope
            || self.shown.confirm != desk.confirm
            || self.shown.plan.as_ref().map(|p| p.id) != desk.plan.as_ref().map(|p| p.id)
        {
            self.review_scroll = ScrollHandle::new();
            self.comparison_scroll = ScrollHandle::new();
            self.nav.plan_timeline = false;
            self.nav.review_board = false;
        }
        if self.shown.focus != desk.focus {
            self.nav.detail_expanded = false;
        }
        let retain = std::mem::take(&mut self.nav.retain_selection);
        if desk.scope != self.shown.scope
            || desk.view.cursor != self.shown.view.cursor
            || desk.view.date != self.shown.view.date
        {
            self.nav.canvas.forget_trial();
        }
        if self.shown.scope != desk.scope {
            let old = BoardPosition::capture(&self.nav, &self.shown, &self.week_scroll);
            self.trail.scopes.insert(self.shown.scope, old);
            let saved = self.trail.scopes.remove(&desk.scope);
            if !traveling {
                let follow_graph = self.page == Page::Board && self.nav.mode == Mode::Graph;
                if let Some(saved) = saved {
                    self.notice = saved.restore(&mut self.nav, desk, &self.week_scroll);
                } else {
                    // First visit inherits the current view and the date passed
                    // by Desk, but never another Scope's filter or selection.
                    self.nav = Navigation {
                        mode: self.nav.mode,
                        calendar: self.nav.calendar,
                        hide_details: self.nav.hide_details,
                        detail_width: self.nav.detail_width,
                        ..Default::default()
                    };
                    self.week_scroll = ScrollHandle::new();
                    self.nav.reset_focus(desk);
                }
                // The scope picker changes the subject of the open graph. Only
                // history navigation should reinstate a saved local camera.
                if follow_graph {
                    self.nav.switch_view(Mode::Graph, desk);
                }
            }
            return;
        }
        // arrive() is authoritative for a Back/Forward jump, including the
        // case where the saved work disappeared.
        if traveling || self.sending {
            return;
        }
        // A day change reloads the bound board, which cannot hold a preview
        // from another home. Carry only its ID, never a substitute row. A
        // new inventory must still authorize it before we display any data.
        if (refresh || retain)
            && self.nav.filtering()
            && let Some(id) = self.shown.focus
            && self.nav.preview(id)
        {
            desk.focus = (self.shown.view.cursor == desk.view.cursor
                && Observation::capture(&self.shown).same_scope(desk))
            .then_some(id);
            if desk.focus.is_none() {
                self.nav.calendar_details = CalendarDetails::Date;
                self.panels.segment_focus = None;
            }
            return;
        }
        if !retain && self.nav.reset_for_new_day(self.shown.view.date, desk) {
            return;
        }
        let changed = self.shown.view.cursor != desk.view.cursor;
        if changed && self.nav.retain_marks(desk) {
            self.notice = Some("部分工作已不可排期，请核对选区。".into());
        }
        if refresh && self.shown.focus != desk.focus {
            // A poll can return a default row after reassignment. Never let
            // a pending shortcut or the next edit target that default.
            desk.focus = self
                .shown
                .focus
                .filter(|&id| desk.view.rows.iter().any(|r| r.item.id == id));
            if desk.focus.is_none() {
                if self.shown.focus.is_some() {
                    self.notice = Some("原工作已不在当前范围，请重新选择。".into());
                    self.nav.compact_details = false;
                }
                return;
            }
        }
        if (retain || self.shown.focus != desk.focus || changed)
            && self.nav.mode == Mode::Items
            && self.page == Page::Board
            && self.form.is_none()
        {
            let visible = self.nav.indices(desk);
            if let Some(i) = visible
                .iter()
                .position(|&i| Some(self.nav.rows(desk)[i].item.id) == desk.focus)
            {
                if retain || self.shown.focus != desk.focus {
                    self.nav.scroll_to(i);
                }
            } else if refresh
                && !self.nav.in_inbox()
                && self.nav.clear_filtered_focus(desk, &visible)
            {
                self.completing = None;
                self.notice = Some("原工作已不符合当前筛选，请重新选择。".into());
            } else if !refresh && !self.nav.multi && !self.nav.finding {
                self.nav.reset_focus(desk);
            }
        }
    }

    // Nested actions like "locate in day" (change mode + date) are a single jump.
    pub(super) fn remember(&mut self) {
        if self.trail.origin.is_none() && !self.sending && self.form.is_none() {
            self.trail.origin = Some(self.location());
        }
    }
    pub(super) fn finish_jump(&mut self) {
        if !self.sending
            && let Some(old) = self.trail.origin.take()
            && old != self.location()
        {
            Trail::push(&mut self.trail.back, old);
            self.trail.ahead.clear();
        }
    }
    pub(super) fn travel(&mut self, back: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending
            || self.form.is_some()
            || self.nav.shift.is_some()
            || self.offline.is_some()
            || self.room.editing()
        {
            return;
        }
        self.finish_jump();
        let stack = if back {
            &self.trail.back
        } else {
            &self.trail.ahead
        };
        let Some(target) = stack.last().cloned() else {
            return;
        };
        if self
            .unsent
            .get(&target.scope)
            .is_some_and(|s| s.form.is_some())
        {
            self.error = Some("目标范围有未保存的表单，请先从范围页继续编辑。".into());
            cx.notify();
            return;
        }
        let direction = if back {
            Direction::Back
        } else {
            Direction::Forward
        };
        self.submit(Source::Travel(direction, Box::new(target)), w, cx);
    }

    /// Follow a collected work across scopes by identity, even where another
    /// selection, date, or list filter was saved on the previous visit.
    pub(super) fn follow_work(
        &mut self,
        scope: Id,
        item: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || self.form.is_some()
            || self.nav.shift.is_some()
            || self.offline.is_some()
            || self.shown.focus != Some(item)
            || self.page != Page::Board
            || scope == self.shown.scope
        {
            return;
        }
        if self.unsent.get(&scope).is_some_and(|s| s.form.is_some()) {
            self.error = Some("目标范围有未保存的表单，请先从范围页继续编辑。".into());
            cx.notify();
            return;
        }
        self.finish_jump();
        let mut target = self.location();
        target.scope = scope;
        target.board.filter = Filter::All;
        target.board.selection = Default::default();
        target.board.descendants = false;
        #[cfg(feature = "team")]
        {
            target.board.week_executor = None;
        }
        target.board.query.clear();
        target.board.multi = false;
        target.board.marked.clear();
        target.board.details = CalendarDetails::Work;
        target.board.hide = false;
        target.board.compact = self.needs_detail_sheet(w);
        self.submit(Source::Travel(Direction::Follow, Box::new(target)), w, cx);
    }

    pub(super) fn arrive(
        &mut self,
        direction: Direction,
        old: Location,
        to: Location,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match direction {
            Direction::Back => {
                self.trail.back.pop();
                Trail::push(&mut self.trail.ahead, old);
            }
            Direction::Forward => {
                self.trail.ahead.pop();
                Trail::push(&mut self.trail.back, old);
            }
            Direction::Follow => {
                self.trail.ahead.clear();
                Trail::push(&mut self.trail.back, old);
            }
        }
        self.trail.origin = None;
        self.notice = to.board.restore(
            &mut self.nav,
            Arc::make_mut(&mut self.shown),
            &self.week_scroll,
        );
        if matches!(direction, Direction::Follow) && self.nav.mode == Mode::Items {
            let visible = self.nav.indices(&self.shown);
            if let Some(i) = visible
                .iter()
                .position(|&i| Some(self.agenda_rows()[i].item.id) == self.shown.focus)
            {
                self.nav.scroll_to(i);
            }
        }
        #[cfg(feature = "team")]
        if let Some(row) = self.selected() {
            let id = row.item.id;
            let run = to
                .run
                .filter(|key| row.item.execution.runs.iter().any(|r| r.id == *key));
            if run != to.run {
                self.notice = Some("原执行记录已无法查看，请重新核对。".into());
            }
            self.team_panel.select_run(id, run);
        }
        let review_board = self.nav.review_board;
        self.activate(to.page, w, cx);
        self.nav.review_board = review_board;
        self.panels.journal_work = to
            .journal_work
            .filter(|id| Some(*id) == self.shown.focus && self.selected().is_some());
        if let Some((day, width, offset)) = to.week_strip {
            self.panels.week_strip.set_offset(offset);
            self.panels.week_anchor.set(Some((day, width)));
        } else {
            self.panels.week_anchor.set(None);
        }
        if self.page == Page::Review {
            self.review_picker = to.review_picker && !self.shown.confirm;
            self.review_scroll = ScrollHandle::new();
            self.comparison_scroll = ScrollHandle::new();
            if let Some((seq, offset, comparison)) = to.review_y {
                if seq == self.shown.view.cursor.seq && !self.shown.confirm {
                    self.review_scroll.set_offset(offset);
                    self.comparison_scroll.set_offset(comparison);
                } else {
                    self.nav.plan_timeline = false;
                    self.nav.review_board = false;
                    self.notice = Some("工作区已变化，请从头核对计划。".into());
                }
            }
        }
        if self.page == Page::Chat {
            self.follow_latest = to.chat_y.is_none();
            self.history.set_offset(to.chat_y.unwrap_or_default());
        }
        if let Some(pos) = to.room {
            self.room.restore(pos);
        }
        cx.notify();
    }
}

impl Workbench {
    /// Carry the current place across windows, without cloning editor entities,
    /// an in-flight request or either side of the browser history.
    pub(super) fn independent_builder(
        &self,
    ) -> impl FnOnce(&mut Window, &mut Context<Self>) -> Self + 'static + use<> {
        let desk = self.shown.independent_view();
        let position = BoardPosition::capture(&self.nav, &self.shown, &self.week_scroll);
        let opening = Opening {
            chat: self.page == Page::Chat,
            ..Default::default()
        };
        move |w, cx| {
            let mut app = Workbench::new(desk, opening, w, cx);
            app.notice = position.restore(
                &mut app.nav,
                Arc::make_mut(&mut app.shown),
                &app.week_scroll,
            );
            app.nav.clear_marks();
            if app.nav.mode == Mode::Graph && !opening.chat {
                app.refresh_room(w, cx);
            }
            app
        }
    }

    #[cfg(not(target_os = "android"))]
    pub(super) fn spawn_view(&self, cx: &mut Context<Self>) {
        let build = self.independent_builder();
        let origin = cx.weak_entity();
        cx.defer(move |cx| {
            crate::windows::open(cx, build, move |error, cx| {
                let _ = origin.update(cx, |app, cx| {
                    app.error = Some(format!("无法打开新窗口 · {error}"));
                    cx.notify();
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{point, px};
    use mcbtodo_client::model::{
        WorkItemStatus,
        workspace::{Cursor, View, WorkItem},
    };

    const A: Id = Id::from_u128(11);
    const B: Id = Id::from_u128(12);
    const C: Id = Id::from_u128(13);

    fn board() -> Desk {
        let root = Id::from_u128(1);
        let view = View {
            cursor: Cursor {
                root,
                epoch: Id::from_u128(2),
                seq: 3,
                digest: String::new(),
            },
            timezone: "UTC".into(),
            date: "2026-12-18".parse().unwrap(),
            rows: [A, B, C]
                .into_iter()
                .map(|id| Row {
                    item: WorkItem {
                        extra_blocks: vec![],
                        execution: Default::default(),
                        id,
                        home: root,
                        rev: 1,
                        title: if id == B { "Beta" } else { "Alpha" }.into(),
                        status: WorkItemStatus::Todo,
                        inbox: false,
                        due: None,
                        block: (id == C).then(|| TimeBlock {
                            start: "2026-12-19T09:00:00Z".parse().unwrap(),
                            end: "2026-12-19T10:00:00Z".parse().unwrap(),
                        }),
                    },
                    requires: vec![],
                    dependents: vec![],
                    blocked_by: vec![],
                    outside_blockers: None,
                    ready: true,
                    today: false,
                    overdue: false,
                    yesterday: false,
                    unscheduled: id != C,
                })
                .collect(),
        };
        Desk::from_view(
            "socket".into(),
            "vault".into(),
            chrono_tz::UTC,
            Some(view.date),
            view,
        )
    }

    #[test]
    fn typing_and_cancelling_search_preserve_batch_order_and_restore_the_anchor() {
        let mut desk = board();
        desk.focus = Some(B);
        let mut nav = Navigation {
            mode: Mode::Items,
            finding: true,
            multi: true,
            marked: vec![C, B, A],
            search_origin: Some((Filter::All, String::new(), desk.focus)),
            ..Default::default()
        };
        nav.query = "alpha".into();
        nav.refilter(&mut desk, Some(B));
        assert_ne!(desk.focus, Some(B));
        assert_eq!(nav.marked, [C, B, A]);
        nav.query = "missing".into();
        nav.refilter(&mut desk, Some(B));
        assert_eq!(desk.focus, None);
        nav.cancel_search(&mut desk);
        assert_eq!(desk.focus, Some(B));
        assert!(nav.multi && !nav.finding && nav.query.is_empty());
        assert_eq!(nav.marked, [C, B, A]);
    }

    #[test]
    fn filtered_refresh_and_history_never_complete_a_hidden_work_or_its_neighbour() {
        let mut desk = board();
        let mut nav = Navigation {
            mode: Mode::Items,
            filter: Filter::Unscheduled,
            compact_details: true,
            detail_expanded: true,
            ..Default::default()
        };
        nav.reset_focus(&mut desk);
        assert_eq!(desk.focus, Some(A));
        let week = ScrollHandle::new();
        let saved = BoardPosition::capture(&nav, &desk, &week);
        let visible = nav.indices(&desk);
        assert!(nav.item_focus_visible(&desk, &visible));
        assert!(!nav.clear_filtered_focus(&mut desk, &visible));
        assert!(Submission::completion(&desk).is_some());

        // Another window scheduled A. It is still ready, still in the
        // workspace, and B would be valid if we implicitly reset focus.
        let view = Arc::make_mut(&mut desk.view);
        view.cursor.seq += 1;
        view.rows[0].item.block = view.rows[2].item.block;
        view.rows[0].unscheduled = false;
        let visible = nav.indices(&desk);
        assert_eq!(visible, [1]);
        assert!(!nav.item_focus_visible(&desk, &visible));
        assert!(nav.clear_filtered_focus(&mut desk, &visible));
        assert!(!nav.compact_details && !nav.detail_expanded);
        assert!(Submission::completion(&desk).is_none());

        assert!(saved.restore(&mut nav, &mut desk, &week).is_some());
        assert_eq!(desk.focus, None);
        assert!(Submission::completion(&desk).is_none());
        desk.focus = Some(B);
        assert!(nav.item_focus_visible(&desk, &visible));
        assert!(Submission::completion(&desk).is_some());
    }

    #[test]
    fn parallel_sheet_follows_its_date_and_reopens_from_the_history() {
        let mut nav = Navigation::default();
        let mut desk = board();
        let start = desk.view.date;
        let date = start.succ_opt().unwrap();
        let sheet = CalendarDetails::Parallel {
            date,
            start: 540,
            end: 600,
        };
        assert!(!nav.week_expanded);
        nav.week_expanded = true;
        nav.calendar_details = sheet;
        Arc::make_mut(&mut desk.view).date = date;
        assert!(nav.reset_for_new_day(start, &mut desk));
        assert!(nav.calendar_details == sheet);
        let week = ScrollHandle::new();
        let found = BoardPosition::capture(&nav, &desk, &week);
        nav.week_expanded = false;
        nav.calendar_details = CalendarDetails::Work;
        found.restore(&mut nav, &mut desk, &week);
        assert!(nav.week_expanded && nav.calendar_details == sheet);
        Arc::make_mut(&mut desk.view).date = start;
        assert!(nav.reset_for_new_day(date, &mut desk));
        assert!(nav.calendar_details != sheet);
    }

    #[test]
    fn deadline_count_keeps_the_date_inspector_when_another_day_arrives() {
        for mode in [Mode::Week, Mode::Month] {
            let mut desk = board();
            let mut nav = Navigation::default();
            nav.switch_view(mode, &mut desk);
            let start = desk.view.date;
            let next = start.succ_opt().unwrap();
            let rows = &mut Arc::make_mut(&mut desk.view).rows;
            rows[0].item.due = Some(next);
            rows[1].item.due = Some(next);
            desk.focus = Some(A);
            nav.calendar_details = CalendarDetails::Date;
            Arc::make_mut(&mut desk.view).date = next;
            assert!(nav.reset_for_new_day(start, &mut desk));
            assert!(nav.calendar_details == CalendarDetails::Date);
            assert_eq!(desk.focus, Some(C));

            desk.focus = Some(B);
            assert!(!nav.reset_for_new_day(next, &mut desk));
            assert_eq!(desk.focus, Some(B));
            assert!(nav.calendar_details == CalendarDetails::Date);

            // A month selection defaults to the date sheet, a week to the work.
            nav.calendar_details = CalendarDetails::Work;
            Arc::make_mut(&mut desk.view).date = start;
            assert!(nav.reset_for_new_day(next, &mut desk));
            assert!((nav.calendar_details == CalendarDetails::Date) == (mode == Mode::Month));
            assert_eq!(desk.focus, Some(A));
        }
    }

    #[test]
    fn calendar_tab_recovers_its_scale_through_other_views_and_history() {
        let mut desk = board();
        let mut nav = Navigation::default();
        let week = ScrollHandle::new();
        nav.switch_view(Mode::Month, &mut desk);
        nav.switch_view(Mode::Graph, &mut desk);
        let saved = BoardPosition::capture(&nav, &desk, &week);
        nav.switch_view(Mode::Week, &mut desk);
        nav.switch_view(Mode::Items, &mut desk);
        assert!(nav.calendar.tab().0 == Mode::Items);
        saved.restore(&mut nav, &mut desk, &week);
        assert!(nav.mode == Mode::Graph && nav.calendar.tab().0 == Mode::Month);
    }

    #[cfg(feature = "inbox")]
    #[test]
    fn review_from_inbox_uses_last_schedule_and_back_restores_the_note() {
        let mut desk = board();
        let week = ScrollHandle::new();
        for previous in [Mode::Week, Mode::Month, Mode::Items] {
            let mut nav = Navigation::default();
            nav.switch_view(previous, &mut desk);
            nav.mode = Mode::Items;
            nav.filter = Filter::Inbox;
            nav.query = B.to_string();
            let inbox = BoardPosition::capture(&nav, &desk, &week);
            nav.review_schedule(&mut desk);
            assert!(nav.mode == previous && nav.filter == Filter::All && nav.query.is_empty());
            assert!(!nav.indices(&desk).is_empty());
            inbox.restore(&mut nav, &mut desk, &week);
            assert!(nav.in_inbox() && nav.query == B.to_string());
            assert!(nav.calendar.tab().0 == previous);
        }
    }

    #[test]
    fn views_keep_selection_order_and_never_replace_an_off_day_focus() {
        let mut desk = board();
        desk.focus = Some(C);
        let mut nav = Navigation {
            mode: Mode::Items,
            query: "alpha".into(),
            marked: vec![C, A],
            multi: true,
            ..Default::default()
        };
        for mode in [Mode::Graph, Mode::Month, Mode::Week, Mode::Items] {
            nav.switch_view(mode, &mut desk);
            assert_eq!(desk.focus, Some(C));
            assert_eq!(desk.pinned_date(), Some(desk.view.date));
            assert_eq!(nav.marked, [C, A]);
            assert!(nav.multi && nav.calendar_details == CalendarDetails::Work);
            if mode == Mode::Week {
                assert_eq!(nav.indices(&desk), [0, 1]);
            }
        }
        assert_eq!(nav.query, "alpha");
        nav.switch_view(Mode::Graph, &mut desk);
        desk.focus = Some(B);
        assert!(nav.switch_view(Mode::Items, &mut desk).is_some());
        assert!(nav.query.is_empty());
        assert_eq!(desk.focus, Some(B));
    }

    #[test]
    fn scope_positions_restore_scroll_and_drop_ineligible_work_by_identity() {
        let mut desk = board();
        let mut nav = Navigation {
            mode: Mode::Graph,
            query: "alpha".into(),
            filter: Filter::Ready,
            marked: vec![C, A, B],
            multi: true,
            ..Default::default()
        };
        let week = ScrollHandle::new();
        week.set_offset(point(px(0.), px(-128.)));
        nav.month_scroll.set_offset(point(px(0.), px(-75.)));
        nav.canvas.camera.pan = point(px(-210.), px(-87.));
        nav.canvas.camera.scale = 1.5;
        nav.list
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-12.)));
        let saved = BoardPosition::capture(&nav, &desk, &week);
        nav = Navigation::default();
        week.set_offset(Default::default());
        let rows = &mut std::sync::Arc::make_mut(&mut desk.view).rows;
        rows.remove(0);
        rows[0].item.status = WorkItemStatus::Completed;
        desk.focus = Some(B);
        assert!(saved.restore(&mut nav, &mut desk, &week).is_some());
        assert!(nav.mode == Mode::Graph && nav.filter == Filter::Ready);
        assert_eq!(nav.query, "alpha");
        assert_eq!(week.offset().y, px(-128.));
        assert_eq!(nav.list.0.borrow().base_handle.offset().y, px(-12.));
        assert_eq!(nav.month_scroll.offset().y, px(-75.));
        assert_eq!(nav.canvas.camera.pan, point(px(-210.), px(-87.)));
        assert_eq!(nav.canvas.camera.scale, 1.5);
        assert!(nav.multi);
        assert_eq!(nav.marked, [C]);
        assert_eq!(desk.focus, None);
    }

    #[test]
    fn history_never_restores_confirmation_even_on_same_review_or_chat() {
        let mut desk = board();
        desk.send_ephemeral("讨论记录").unwrap();
        let messages = desk.messages.clone();
        let cursor = desk.view.cursor.clone();
        let mut location = Location {
            scope: desk.scope,
            #[cfg(feature = "team")]
            run: None,
            conversation: None,
            page: Page::Review,
            plan: None,
            review_picker: false,
            review_y: None,
            journal_work: None,
            week_strip: None,
            date: desk.pinned_date(),
            board: BoardPosition::capture(&Navigation::default(), &desk, &ScrollHandle::new()),
            chat_y: Default::default(),
            room: None,
        };
        desk.confirm = true;
        location.load(&mut desk).unwrap();
        assert!(!desk.confirm);
        desk.confirm = true;
        location.page = Page::Chat;
        location.load(&mut desk).unwrap();
        assert!(!desk.confirm);
        location.page = Page::Board;
        location.load(&mut desk).unwrap();
        assert!(!desk.confirm);
        location.page = Page::Review;
        location.load(&mut desk).unwrap();
        assert!(!desk.confirm && desk.messages == messages);
        assert_eq!(desk.view.cursor, cursor);
    }
}
