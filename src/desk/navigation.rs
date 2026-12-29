//! Selection and filters belong to the window. Dates and edits go through Desk.
use super::*;
use chrono::{Days, Months, NaiveDate};
use std::collections::HashSet;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Week,
    Month,
    Items,
    Graph,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Scale {
    #[default]
    Week,
    Month,
    Items,
}

impl Scale {
    pub(super) fn tab(self) -> (Mode, &'static str) {
        match self {
            Self::Items => (Mode::Items, "F8"),
            Self::Week => (Mode::Week, "F6"),
            Self::Month => (Mode::Month, "F7"),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Filter {
    #[default]
    All,
    Active,
    Review,
    Unscheduled,
    Ready,
    Waiting,
    Completed,
    #[cfg(feature = "team")]
    Agents,
    #[cfg(feature = "team")]
    PendingReview,
    #[cfg(feature = "team")]
    Running,
    #[cfg(feature = "inbox")]
    Inbox,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum CalendarDetails {
    #[default]
    Work,
    Date,
    Parallel {
        date: NaiveDate,
        start: u32,
        end: u32,
    },
    Project(Id),
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum ItemSort {
    #[default]
    Group,
    Deadline,
    Start,
    Title,
}

#[derive(Default)]
pub(super) struct Navigation {
    pub ranges: schedule::Ranges,
    pub mode: Mode,
    pub calendar: Scale,
    pub canvas: ui::canvas::Lens,
    pub calendar_details: CalendarDetails,
    pub filter: Filter,
    pub item_sort: ItemSort,
    pub query: String,
    pub finding: bool,
    pub search_origin: Option<(Filter, String, Option<Id>)>,
    pub hide_details: bool,
    pub detail_expanded: bool,
    pub expanded_links: [Option<Id>; 2],
    pub hide_item_keys: bool,
    pub inspected_change: Option<(Id, usize, Id)>,
    pub confirmed_slot: Option<TimeBlock>,
    pub plan_timeline: bool,
    pub review_board: bool,
    #[cfg(feature = "inbox")]
    pub inbox_focus: Option<Id>,
    #[cfg(feature = "inbox")]
    pub origin: Option<ui::Origin>,
    #[cfg(feature = "inbox")]
    pub inbox_list: UniformListScrollHandle,
    pub detail_width: Option<f32>,
    pub compact_details: bool,
    pub retain_selection: bool,
    pub list: UniformListScrollHandle,
    pub month_scroll: ScrollHandle,
    pub graph_viewport: ScrollHandle,
    pub graph_list: UniformListScrollHandle,
    pub week_unit: f32,
    pub week_expanded: bool,
    #[cfg(feature = "team")]
    pub week_executor: Option<Option<mcbtodo_client::desk::Performer>>,
    pub multi: bool,
    pub repeat: usize,
    pub shift: Option<(NaiveDate, NaiveDate)>,
    pub marked: Vec<Id>,
}

pub(super) fn unscheduled(row: &Row) -> bool {
    row.item.status.is_active() && !row.item.inbox && row.item.block.is_none()
}

pub(super) fn scheduled(row: &Row, desk: &Desk) -> bool {
    day_block(row, desk).is_some()
}

pub(super) fn day_block(row: &Row, desk: &Desk) -> Option<TimeBlock> {
    row.item
        .blocks_on(desk.view.date, desk.zone)
        .min_by_key(|b| b.start)
}

pub(super) fn on_day(row: &Row, desk: &Desk) -> bool {
    scheduled(row, desk) || row.item.due == Some(desk.view.date) || row.overdue || row.unscheduled
}

impl Navigation {
    pub(super) fn in_inbox(&self) -> bool {
        #[cfg(feature = "inbox")]
        {
            self.mode == Mode::Items && self.filter == Filter::Inbox
        }
        #[cfg(not(feature = "inbox"))]
        {
            false
        }
    }

    // The inbox is a separate page built on the item list. Its UUID filter
    // must never be applied to work rows alongside a plan. History captures
    // it before switching and can restore the exact note on Back.
    #[cfg(feature = "inbox")]
    pub(super) fn review_schedule(&mut self, desk: &mut Desk) {
        if self.in_inbox() {
            self.switch_view(self.calendar.tab().0, desk);
        }
    }

    pub fn matches_query(&self, item: &mcbtodo_client::model::workspace::WorkItem) -> bool {
        self.query.is_empty()
            || item.title.to_lowercase().contains(&self.query)
            || item.id.to_string().contains(
                self.query
                    .strip_prefix('#')
                    .filter(|s| !s.is_empty())
                    .unwrap_or(&self.query),
            )
            || {
                #[cfg(feature = "team")]
                {
                    item.execution
                        .assignment
                        .executor
                        .as_ref()
                        .is_some_and(|p| team::label(p).to_lowercase().contains(&self.query))
                }
                #[cfg(not(feature = "team"))]
                {
                    false
                }
            }
    }

    pub fn indices(&self, desk: &Desk) -> Vec<usize> {
        let day = desk.view.date;
        let rows = self.rows(desk);
        if self.mode == Mode::Graph {
            return (0..rows.len()).collect();
        }
        let mut ids: Vec<_> = (0..rows.len())
            .filter(|&i| {
                let r = &rows[i];
                if self.mode != Mode::Items {
                    return on_day(r, desk);
                }
                self.matches_query(&r.item)
                    && match self.filter {
                        Filter::All => true,
                        Filter::Active => r.item.status.is_active() && !r.item.inbox,
                        #[cfg(feature = "team")]
                        Filter::Agents => matches!(
                            &r.item.execution.assignment.executor,
                            Some(mcbtodo_client::desk::Performer::Agent(_))
                        ),
                        #[cfg(feature = "team")]
                        Filter::Running => {
                            team::has_status(r, mcbtodo_client::desk::RunStatus::Running)
                        }
                        #[cfg(feature = "team")]
                        Filter::PendingReview => {
                            team::has_status(r, mcbtodo_client::desk::RunStatus::PendingReview)
                        }
                        Filter::Review => r.overdue || r.unscheduled,
                        Filter::Unscheduled => unscheduled(r),
                        Filter::Ready => r.ready,
                        Filter::Waiting => r.item.status.is_active() && !r.ready,
                        Filter::Completed => {
                            r.item.status == mcbtodo_client::model::WorkItemStatus::Completed
                        }
                        #[cfg(feature = "inbox")]
                        Filter::Inbox => false,
                    }
            })
            .collect();
        if self.mode == Mode::Items {
            // Navigation, shift ranges and % use the same visual order.
            // A new sort must never change the user's existing batch order.
            match self.item_sort {
                ItemSort::Group => ids.sort_by_key(|&i| {
                    (
                        !rows[i].item.status.is_active(),
                        rows[i].item.home != desk.scope,
                        rows[i].item.home,
                        self.item_group(&rows[i]),
                        rows[i].item.blocks().map(|b| b.start).min(),
                        i,
                    )
                }),
                ItemSort::Deadline => ids.sort_by_key(|&i| {
                    let r = &rows[i].item;
                    (r.due.is_none(), r.due, r.id)
                }),
                ItemSort::Start => ids.sort_by_key(|&i| {
                    let r = &rows[i].item;
                    (r.block.is_none(), r.blocks().map(|b| b.start).min(), r.id)
                }),
                ItemSort::Title => ids.sort_by_key(|&i| {
                    let r = &rows[i].item;
                    (r.title.as_str(), r.id)
                }),
            }
            return ids;
        }
        ids.sort_by_key(|&i| {
            let r = &rows[i];
            let group = if scheduled(r, desk) {
                0
            } else if r.yesterday {
                1
            } else if r.overdue {
                2
            } else if r.item.due == Some(day) {
                3
            } else if r.unscheduled {
                4
            } else {
                5
            };
            (
                group,
                day_block(r, desk).or(r.item.block).map(|b| b.start),
                r.item.due,
                !r.ready,
                i,
            )
        });
        ids
    }
    pub fn scroll_to(&self, n: usize) {
        self.list.scroll_to_item(n, ScrollStrategy::Nearest);
    }
    pub fn reveal_cursor(&self, desk: &Desk) {
        if self.mode != Mode::Items || self.in_inbox() {
            return;
        }
        let visible = self.indices(desk);
        if let Some(i) = visible
            .iter()
            .position(|&i| Some(self.rows(desk)[i].item.id) == desk.focus)
        {
            self.scroll_to(i);
        }
    }

    pub fn reset_focus(&mut self, desk: &mut Desk) {
        self.reset_calendar();
        let indices = self.indices(desk);
        let rows = self.rows(desk);
        let selected = indices
            .iter()
            .find(|&&i| rows[i].ready)
            .or_else(|| indices.iter().find(|&&i| rows[i].item.status.is_active()))
            .or(indices.first());
        desk.focus = selected.map(|&i| rows[i].item.id);
        self.list.scroll_to_item(0, ScrollStrategy::Top);
        self.clear_marks();
    }
    // Filtering changes only the visible projection. Keep the ordered batch
    // (including temporarily hidden rows) and restore the cursor by identity.
    pub fn refilter(&mut self, desk: &mut Desk, origin: Option<Id>) {
        self.repeat = 0;
        let visible = self.indices(desk);
        let position = |id| {
            visible
                .iter()
                .position(|&i| self.rows(desk)[i].item.id == id)
        };
        let current = origin
            .and_then(position)
            .or_else(|| desk.focus.and_then(position));
        let n = current.unwrap_or(0);
        desk.focus = visible.get(n).map(|&i| self.rows(desk)[i].item.id);
        if desk.focus.is_some() {
            self.scroll_to(n);
        }
    }

    pub fn cancel_search(&mut self, desk: &mut Desk) {
        let mut anchor = None;
        if self.finding
            && let Some((filter, query, focus)) = self.search_origin.take()
        {
            self.filter = filter;
            self.query = query;
            anchor = focus;
        } else {
            self.query.clear();
        }
        self.finding = false;
        self.refilter(desk, anchor);
    }

    pub fn clear_marks(&mut self) {
        self.marked.clear();
        self.shift = None;
        self.repeat = 0;
        self.multi = false;
    }
    // Marks are an ordered input to scheduling, not row numbers or a set of
    // positions in the current projection. Never re-order them on a refresh.
    pub(super) fn retain_marks(&mut self, desk: &Desk) -> bool {
        let count = self.marked.len();
        if count == 0 {
            return false;
        }
        if !desk.can_write_work() {
            self.clear_marks();
            return true;
        }
        let selectable: HashSet<_> = desk
            .view
            .rows
            .iter()
            .filter(|r| r.item.status.is_active() && !r.item.inbox)
            .map(|r| r.item.id)
            .collect();
        self.marked.retain(|id| selectable.contains(id));
        if self.marked.is_empty() {
            self.clear_marks();
        }
        count != self.marked.len()
    }

    /// Preserve the identity across representations. A search in the work
    /// list is local to that list. Never let it silently retarget an edit
    /// after following a dependency, or discard a deliberate multi-selection.
    pub(super) fn switch_view(&mut self, mode: Mode, desk: &mut Desk) -> Option<String> {
        #[cfg(feature = "inbox")]
        if self.filter == Filter::Inbox {
            self.filter = Filter::All;
            self.query.clear();
        }
        #[cfg(feature = "team")]
        if mode != Mode::Week {
            self.week_executor = None;
        }
        self.mode = mode;
        if mode == Mode::Graph {
            self.canvas.open_overview();
        }
        self.calendar = match mode {
            Mode::Items => Scale::Items,
            Mode::Week => Scale::Week,
            Mode::Month => Scale::Month,
            Mode::Graph => self.calendar,
        };
        self.compact_details = false;
        self.repeat = 0;
        self.reset_calendar();
        if desk.focus.is_some() {
            self.calendar_details = CalendarDetails::Work;
        }
        if mode != Mode::Items {
            return None;
        }
        let mut visible = self.indices(desk);
        let mut notice = None;
        if self.filter != Filter::All || !self.query.is_empty() {
            let rows = self.rows(desk);
            let matches: HashSet<_> = visible.iter().map(|&i| rows[i].item.id).collect();
            if desk
                .focus
                .iter()
                .chain(&self.marked)
                .any(|id| !matches.contains(id))
            {
                self.filter = Filter::All;
                self.query.clear();
                visible = self.indices(desk);
                notice = Some("已清除筛选，显示选中的工作。".into());
            }
        }
        if let Some(n) = visible
            .iter()
            .position(|&i| Some(self.rows(desk)[i].item.id) == desk.focus)
        {
            self.scroll_to(n);
        } else if desk.focus.is_none() && !self.multi {
            self.reset_focus(desk);
        }
        notice
    }
    fn reset_calendar(&mut self) {
        self.calendar_details = if self.mode == Mode::Month {
            CalendarDetails::Date
        } else {
            CalendarDetails::Work
        };
    }
}

impl Workbench {
    pub(super) fn set_mode(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.nav.shift.is_some() || self.room.editing() {
            return;
        }
        if self.form.is_some() {
            self.navigate(Page::Board, w, cx);
            return;
        }
        let review = self.page == Page::Review;
        let compact = review && self.panes(w.viewport_size().width.to_f64() as f32).center <= 0.;
        if compact && self.shown.confirm {
            self.notice = Some("请先按 Esc 退出提交确认，再切换视图。".into());
            cx.notify();
            return;
        }
        self.remember();
        let return_to_review = review || (self.page == Page::Board && self.nav.review_board);
        let page = if review && !compact {
            Page::Review
        } else {
            Page::Board
        };
        self.navigate(page, w, cx);
        if self.page != page {
            return;
        }
        let was_loading = self.needs_inventory();
        self.nav.review_board = return_to_review;
        if compact {
            self.nav.hide_details = true;
            self.nav.compact_details = false;
        }
        self.panels.peek = None;
        self.notice = self.nav.switch_view(mode, Arc::make_mut(&mut self.shown));
        if !was_loading && self.needs_inventory() {
            self.refresh_room(w, cx);
        }
    }
    pub(super) fn find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || self.page == Page::Review
            || self.room.editing()
            || self.nav.shift.is_some()
        {
            return;
        }
        self.remember();
        self.nav.search_origin = Some((self.nav.filter, self.nav.query.clone(), self.shown.focus));
        self.nav.filter = Filter::All;
        self.set_mode(Mode::Items, w, cx);
        self.nav.finding = true;
        self.search.update(cx, |s, cx| {
            s.set_value(self.nav.query.clone(), w, cx);
            s.focus(w, cx);
            s.select_all(w, cx);
        });
        cx.notify();
    }
    pub(super) fn shift_day(
        &mut self,
        delta: i32,
        month: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Date changes normally reset focus. Never drop an ordered batch
        // just because an arrow or PageDown reached the calendar.
        if self.nav.multi || self.form.is_some() || self.sending {
            return;
        }
        let date = self.shown.view.date;
        let dest = if month || self.nav.mode == Mode::Month {
            if delta < 0 {
                date.checked_sub_months(Months::new(1))
            } else {
                date.checked_add_months(Months::new(1))
            }
        } else {
            let days = Days::new(if self.nav.mode == Mode::Week { 7 } else { 1 });
            if delta < 0 {
                date.checked_sub_days(days)
            } else {
                date.checked_add_days(days)
            }
        };
        if let Some(day) = dest {
            if self.nav.mode == Mode::Items {
                self.nav.retain_selection = true;
            }
            self.set_date(day, w, cx);
        }
    }
    pub(super) fn set_date(&mut self, date: NaiveDate, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_none() && !self.sending {
            self.submit(Source::Button(DeskAction::Day(Some(date))), w, cx);
        }
    }
    pub(super) fn go_day(&mut self, date: NaiveDate, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.form.is_some() || self.room.editing() || self.nav.shift.is_some() {
            return;
        }
        if self.page != Page::Board || !matches!(self.nav.mode, Mode::Week | Mode::Month) {
            self.set_mode(Mode::Week, w, cx);
        }
        if matches!(self.nav.mode, Mode::Week | Mode::Month) {
            self.show_date(date, w, cx);
        }
    }
    pub(super) fn pick_event(
        &mut self,
        id: Id,
        date: NaiveDate,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.choose_appointment(id, date, None, w, cx);
    }

    pub(super) fn choose_appointment(
        &mut self,
        id: Id,
        date: NaiveDate,
        anchor: Option<gpui_kit::Bounds<gpui_kit::Pixels>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some() || self.sending {
            return;
        }
        self.remember();
        self.select(id, cx);
        self.nav.calendar_details = CalendarDetails::Work;
        if let Some(anchor) = anchor
            && self.list_key() == Some(layout::ListKey::Schedule)
            && !self
                .panels
                .schedule_detail
                .visible(!self.needs_detail_sheet(w))
        {
            self.panels.peek = Some((id, anchor));
        } else {
            self.request_details(w);
        }
        if date != self.shown.view.date {
            self.nav.retain_selection = true;
            self.set_date(date, w, cx);
        }
    }
    pub(super) fn place_event(
        &mut self,
        id: Id,
        block: TimeBlock,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.form.is_some() || self.sending || !self.shown.can_write_work() {
            return;
        }
        self.nav.calendar_details = CalendarDetails::Work;
        self.select(id, cx);
        let start = block.start.to_rfc3339();
        let end = block.end.to_rfc3339();
        self.submit(Source::Button(DeskAction::Schedule { start, end }), w, cx)
    }
    pub(super) fn rename(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(r) = self.selected() {
            self.edit(
                "编辑标题",
                FormKind::Rename,
                &FormValue::Text(r.item.title.clone()),
                w,
                cx,
            );
        }
    }
    pub(super) fn deadline(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let date = self
            .selected()
            .and_then(|r| r.item.due)
            .unwrap_or(self.shown.view.date);
        self.edit(
            "截止日期",
            FormKind::Due,
            &FormValue::Due(Some(date)),
            w,
            cx,
        );
    }
    pub(super) fn toggle_selection(&mut self, cx: &mut Context<Self>) {
        if self.sending
            || self.form.is_some()
            || !self.shown.can_write_work()
            || self.nav.in_inbox()
        {
            return;
        }
        let enable = !self.nav.multi;
        if enable
            && !self
                .agenda_rows()
                .iter()
                .any(|r| !self.nav.preview(r.item.id) && r.item.status.is_active() && !r.item.inbox)
        {
            return;
        }
        self.nav.clear_marks();
        self.nav.multi = enable;
        if enable && let Some(id) = self.shown.focus {
            self.mark(id, cx);
        }
        // Toggling batch mode removes or inserts section headings. Reproject
        // the cursor into the new virtual row sequence before the next input.
        self.nav.reveal_cursor(&self.shown);
        cx.notify();
    }
    pub(super) fn extend_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let distance = std::mem::take(&mut self.nav.repeat).max(1);
        let indices = self.nav.indices(&self.shown);
        let Some(mut i) = indices
            .iter()
            .position(|&j| Some(self.agenda_rows()[j].item.id) == self.shown.focus)
        else {
            return;
        };
        for _ in 0..distance {
            let Some(j) = i.checked_add_signed(step).filter(|&j| j < indices.len()) else {
                break;
            };
            i = j;
            let work = &self.agenda_rows()[indices[i]].item;
            if !self.nav.preview(work.id)
                && work.status.is_active()
                && !self.nav.marked.contains(&work.id)
            {
                self.nav.marked.push(work.id);
            }
        }
        self.select(self.agenda_rows()[indices[i]].item.id, cx);
        self.nav.scroll_to(i);
    }

    pub(super) fn mark(&mut self, id: Id, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || !self
                .shown
                .view
                .rows
                .iter()
                .any(|r| r.item.id == id && r.item.status.is_active())
        {
            return;
        }
        self.nav.repeat = 0;
        if let Some(i) = self.nav.marked.iter().position(|x| *x == id) {
            self.nav.marked.remove(i);
        } else {
            self.nav.marked.push(id);
        }
        self.select(id, cx);
    }
    pub(super) fn move_selection(&mut self, offset: isize, cx: &mut Context<Self>) {
        let indices = self.nav.indices(&self.shown);
        if indices.is_empty() {
            return;
        }
        let i = indices
            .iter()
            .position(|&i| Some(self.agenda_rows()[i].item.id) == self.shown.focus)
            .map_or(0, |i| {
                i.saturating_add_signed(offset).min(indices.len() - 1)
            });
        self.select(self.agenda_rows()[indices[i]].item.id, cx);
        self.nav.scroll_to(i);
    }
    pub(super) fn request_details(&mut self, w: &Window) {
        let sheet = self.needs_detail_sheet(w);
        if self.list_key() == Some(layout::ListKey::Schedule) {
            self.panels.peek = None;
            if !self.panels.schedule_detail.visible(!sheet) {
                self.panels.schedule_detail.toggle(!sheet);
            }
        } else {
            self.nav.hide_details = false;
            self.nav.compact_details = sheet;
        }
    }

    pub(super) fn toggle_schedule_pin(&mut self, cx: &mut Context<Self>) {
        self.panels.schedule_detail.toggle_pin();
        self.panels.peek = None;
        self.persist_pin(cx);
    }

    fn persist_pin(&mut self, cx: &mut Context<Self>) {
        if let Err(error) = self.panels.save_pin() {
            self.error = Some(format!("未能保存详情栏偏好。{error}"));
        }
        cx.notify();
    }

    pub(super) fn details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.review_can_fold(w.viewport_size().width.into()) {
            self.panels.review_folded = !self.panels.review_folded;
            cx.notify();
            return;
        }
        if self
            .form
            .as_ref()
            .is_some_and(|form| form.page == self.page)
        {
            self.panels.fold_form = !self.panels.fold_form;
            if self.panels.fold_form {
                w.focus(&self.focus, cx);
            } else {
                self.field.update(cx, |s, cx| s.focus(w, cx));
            }
        } else if self.page == Page::Scopes {
            if self.panels.journal_work.is_none() && self.toggle_resource_details(cx) {
                return;
            }
            self.panels.journal_work = if self.panels.journal_work.is_none() {
                self.shown.focus
            } else {
                None
            };
        } else if self.list_key() == Some(layout::ListKey::Schedule) {
            self.panels.peek = None;
            let dock = !self.needs_detail_sheet(w);
            let pin = self.panels.schedule_detail.pinned();
            self.panels.schedule_detail.toggle(dock);
            if pin != self.panels.schedule_detail.pinned() {
                self.persist_pin(cx);
            }
            w.focus(&self.focus, cx);
        } else if self.needs_detail_sheet(w) {
            self.nav.compact_details = !self.nav.compact_details;
        } else {
            self.nav.hide_details = !self.nav.hide_details;
        }
        cx.notify();
    }
}
