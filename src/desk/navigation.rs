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

#[derive(Default)]
pub(super) struct Navigation {
    pub mode: Mode,
    pub calendar: Scale,
    pub canvas: ui::canvas::Lens,
    pub calendar_details: CalendarDetails,
    pub filter: Filter,
    pub query: String,
    pub finding: bool,
    pub hide_details: bool,
    pub detail_width: Option<f32>,
    pub compact_details: bool,
    pub retain_selection: bool,
    pub list: UniformListScrollHandle,
    pub month_scroll: ScrollHandle,
    pub graph_viewport: ScrollHandle,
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
    row.item.block.is_some_and(|b| {
        b.start.with_timezone(&desk.zone).date_naive() <= desk.view.date
            && (b.end - chrono::Duration::nanoseconds(1))
                .with_timezone(&desk.zone)
                .date_naive()
                >= desk.view.date
    })
}

pub(super) fn on_day(row: &Row, desk: &Desk) -> bool {
    scheduled(row, desk) || row.item.due == Some(desk.view.date) || row.overdue || row.unscheduled
}

impl Navigation {
    pub fn matches_query(&self, item: &mcbtodo_client::model::workspace::WorkItem) -> bool {
        self.query.is_empty()
            || item.title.to_lowercase().contains(&self.query)
            || item.id.to_string().contains(&self.query)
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
        let rows = &desk.view.rows;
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
                        Filter::Completed => !r.item.status.is_active(),
                        #[cfg(feature = "inbox")]
                        Filter::Inbox => false,
                    }
            })
            .collect();
        if self.mode == Mode::Items {
            ids.sort_by_key(|&i| {
                (
                    !rows[i].item.status.is_active(),
                    rows[i].item.home != desk.scope,
                    rows[i].item.home,
                    self.item_group(&rows[i]),
                    rows[i].item.block.map(|b| b.start),
                    i,
                )
            });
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
                r.item.block.map(|b| b.start),
                r.item.due,
                !r.ready,
                i,
            )
        });
        ids
    }
    pub fn scroll_to(&self, desk: &Desk, indices: &[usize], n: usize) {
        let headers = if self.mode == Mode::Items && !self.multi {
            1 + indices
                .iter()
                .take(n + 1)
                .map(|&i| self.item_section(&desk.view.rows[i]))
                .collect::<Vec<_>>()
                .windows(2)
                .filter(|w| w[0] != w[1])
                .count()
        } else {
            0
        };
        self.list
            .scroll_to_item(n + headers, ScrollStrategy::Nearest);
    }
    pub fn reset_focus(&mut self, desk: &mut Desk) {
        self.reset_calendar();
        let indices = self.indices(desk);
        let rows = &desk.view.rows;
        let selected = indices
            .iter()
            .find(|&&i| rows[i].ready)
            .or_else(|| indices.iter().find(|&&i| rows[i].item.status.is_active()))
            .or(indices.first());
        desk.focus = selected.map(|&i| rows[i].item.id);
        self.list.scroll_to_item(0, ScrollStrategy::Top);
        self.clear_marks();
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
        #[cfg(feature = "team")]
        if mode != Mode::Week {
            self.week_executor = None;
        }
        self.mode = mode;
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
        let rows = &desk.view.rows;
        let mut notice = None;
        if self.filter != Filter::All || !self.query.is_empty() {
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
            .position(|&i| Some(rows[i].item.id) == desk.focus)
        {
            self.scroll_to(desk, &visible, n);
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
        self.remember();
        let page = if self.page == Page::Review {
            Page::Review
        } else {
            Page::Board
        };
        self.navigate(page, w, cx);
        if self.page != page {
            return;
        }
        let was_loading = self.needs_inventory();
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
        if self.form.is_some() || self.sending {
            return;
        }
        self.remember();
        self.select(id, cx);
        self.nav.calendar_details = CalendarDetails::Work;
        self.nav.hide_details = false;
        self.nav.compact_details = w.viewport_size().width < gpui_kit::px(layout::SPLIT);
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
        if self.sending || self.form.is_some() || !self.shown.can_write_work() {
            return;
        }
        let enable = !self.nav.multi;
        self.nav.clear_marks();
        self.nav.multi = enable;
        if enable && let Some(id) = self.shown.focus {
            self.mark(id, cx);
        }
        cx.notify();
    }
    pub(super) fn extend_selection(&mut self, step: isize, cx: &mut Context<Self>) {
        let distance = std::mem::take(&mut self.nav.repeat).max(1);
        let indices = self.nav.indices(&self.shown);
        let Some(mut i) = indices
            .iter()
            .position(|&j| Some(self.shown.view.rows[j].item.id) == self.shown.focus)
        else {
            return;
        };
        for _ in 0..distance {
            let Some(j) = i.checked_add_signed(step).filter(|&j| j < indices.len()) else {
                break;
            };
            i = j;
            let work = &self.shown.view.rows[indices[i]].item;
            if work.status.is_active() && !self.nav.marked.contains(&work.id) {
                self.nav.marked.push(work.id);
            }
        }
        self.select(self.shown.view.rows[indices[i]].item.id, cx);
        self.nav.scroll_to(&self.shown, &indices, i);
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
            .position(|&i| Some(self.shown.view.rows[i].item.id) == self.shown.focus)
            .map_or(0, |i| {
                i.saturating_add_signed(offset).min(indices.len() - 1)
            });
        self.select(self.shown.view.rows[indices[i]].item.id, cx);
        self.nav.scroll_to(&self.shown, &indices, i);
    }
    pub(super) fn details(&mut self, w: &mut Window, cx: &mut Context<Self>) {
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
            self.panels.journal_work = if self.panels.journal_work.is_none() {
                self.shown.focus
            } else {
                None
            };
        } else if w.viewport_size().width < gpui_kit::px(layout::SPLIT) {
            self.nav.compact_details = !self.nav.compact_details;
        } else {
            self.nav.hide_details = !self.nav.hide_details;
        }
        cx.notify();
    }
}
