//! One daemon-backed workspace. Background reads never hold the window.
//! The calendar and graph share an atomic ViewCache. The inspector loads
//! its entire neighborhood from a separate, version-checked daily query.
mod edit;
mod navigation;
mod planning;
mod reminders;
mod ui;

use std::time::Duration;

use chrono::{Datelike, NaiveDate};
use chrono_tz::Tz;
use gpui_kit::{
    App, AppContext as _, Context, KeyBinding, ScrollStrategy, UniformListScrollHandle, Window,
    actions,
};
use mcbtodo_client::daemon_client::{
    self, DependencyDetails, TimerOperation, VaultWatchStatus, ViewCache,
};
use mcbtodo_client::model::{CalendarItem, Id, InboxSummary, time::DateSpan};
use mcbtodo_client::model::{TimerState, TimerStatus};
use mcbtodo_client::model::{TuiTheme, WorkspacePaths};

use self::navigation::{Inspectors, Location, Schedule, Slot, Visit, neighbors};
mod palette;
use palette::Palette;

actions!(
    mcbtodo_desktop,
    [
        Quit,
        ResumeWindow,
        DiscardWindow,
        RailPrevious,
        RailNext,
        RailFirst,
        RailLast,
        RailActivate,
        ToggleRail,
        ToggleList,
        PrevPending,
        NextPending,
        PrevDay,
        NextDay,
        PrevMonth,
        NextMonth,
        CalendarDay,
        CalendarWeek,
        CalendarMonth,
        Today,
        Reload,
        Up,
        Down,
        First,
        Last,
        Open,
        Back,
        Forward,
        ToggleDetails,
        FindMarkdown,
        SearchUp,
        SearchDown,
        CloseSearch,
        Board,
        NextLane,
        Reminders,
        ReminderNew,
        ReminderReview,
        ReminderSave,
        ReminderClose,
        ReminderRefresh,
        ReminderNext,
        ReminderPrev,
        PlanOpen,
        PlanNew,
        PlanAppend,
        PlanUp,
        PlanDown,
        PlanPageUp,
        PlanPageDown,
        PlanToggle,
        PlanAdjust,
        PlanConfirm,
        PlanUndo,
        PlanReload,
        PlanCommit,
        PlanClose,
        PlanPrev,
        PlanNext,
        Agenda,
        Work,
        Graph,
        Review,
        Rename,
        Unschedule,
        Reopen,
        Undo,
        Link,
        Unlink,
        Prerequisite,
        Dependent,
        TimerToggle,
        TimerStop,
        SwitchAppearance,
        Add,
        FollowUp,
        Capture,
        Inbox,
        FileItem,
        Due,
        ScheduleBlock,
        MoveBlock,
        PrevBlock,
        NextBlock,
        Done,
        Confirm,
        Unlock,
        Cancel,
        MoreFields,
        Revise,
        ClearDate,
        Dismiss
    ]
);

const CHECK_WINDOW: &str = "McbCheckWindow";
const CONTEXT: &str = "McbTodo";
const RAIL_CONTEXT: &str = "MarkdownSidebar";
const SEARCHING: &str = "McbMarkdownSearch";
const PLANNING: &str = "McbPlan";
const PLAN_INPUT: &str = "McbPlanInput";
const PLAN_CONFIRM: &str = "McbPlanConfirm";
const EDITING: &str = "McbEdit";
const CHOOSING: &str = "McbChooseBlock";
const REMINDERS: &str = "McbReminderInbox";
const REMINDER_DRAFT: &str = "McbReminderDraft";
const REMINDER_CONFIRM: &str = "McbReminderConfirm";
const REMINDER_RESULT: &str = "McbReminderResult";

pub fn bind_keys(cx: &mut App) {
    macro_rules! bind {
        ($($action:ident: [$($key:literal),+]),+ $(,)?) => {
            cx.bind_keys([$($(KeyBinding::new($key, $action, Some(CONTEXT)),)+)+]);
        }
    }
    bind! {
        ToggleRail: ["ctrl-alt-b"], ToggleList: ["ctrl-shift-b"],
        PrevPending: ["ctrl-up"], NextPending: ["ctrl-down"],
        Board: ["w"], NextLane: ["tab"], PlanOpen: ["p"], PlanNew: ["z"],
        Quit: ["q"], PrevDay: ["left","h"], NextDay: ["right","l"],
        CalendarDay: ["ctrl-1"], CalendarWeek: ["ctrl-2"], CalendarMonth: ["ctrl-3"],
        PrevMonth: ["[","pageup"], NextMonth: ["]","pagedown"], Today: ["t"],
        Reload: ["r","f5"], Up: ["up","k"], Down: ["down","j"], Open: ["enter"],
        First: ["home"], Last: ["end"],
        Back: ["escape","ctrl-o","alt-left"], Forward: ["alt-right"], FindMarkdown:["ctrl-k","cmd-k"], ToggleDetails: ["f4"], Agenda: ["f7"], Work: ["f8"], Graph: ["f9"],
        Prerequisite: ["g d"], Dependent: ["g r"], TimerToggle: ["ctrl-t"], TimerStop: ["ctrl-alt-t"], SwitchAppearance: ["ctrl-shift-t"],
        Add: ["a"], FollowUp: ["f"], Capture: ["c"], Inbox: ["i"],
        FileItem: ["ctrl-enter"], Due: ["d"], ScheduleBlock: ["s"], MoveBlock: ["m"], Done: ["x"],
        Dismiss: ["ctrl-l"], Unlock:["u"], Reminders:["ctrl-r"],
        Review: ["v", "f6"], Rename: ["e"], Unschedule: ["n"], Reopen: ["o"],
        Undo: ["ctrl-z"], Link: ["b"], Unlink: ["shift-b"],
    }
    cx.bind_keys([
        KeyBinding::new("escape", Back, Some(RAIL_CONTEXT)),
        KeyBinding::new("ctrl-alt-b", ToggleRail, Some(RAIL_CONTEXT)),
        KeyBinding::new("ctrl-k", FindMarkdown, Some(RAIL_CONTEXT)),
        KeyBinding::new("cmd-k", FindMarkdown, Some(RAIL_CONTEXT)),
        KeyBinding::new("ctrl-t", TimerToggle, Some(RAIL_CONTEXT)),
        KeyBinding::new("ctrl-shift-t", SwitchAppearance, Some(RAIL_CONTEXT)),
        KeyBinding::new("ctrl-alt-t", TimerStop, Some(RAIL_CONTEXT)),
        KeyBinding::new("up", RailPrevious, Some(RAIL_CONTEXT)),
        KeyBinding::new("shift-tab", RailPrevious, Some(RAIL_CONTEXT)),
        KeyBinding::new("down", RailNext, Some(RAIL_CONTEXT)),
        KeyBinding::new("tab", RailNext, Some(RAIL_CONTEXT)),
        KeyBinding::new("home", RailFirst, Some(RAIL_CONTEXT)),
        KeyBinding::new("end", RailLast, Some(RAIL_CONTEXT)),
        KeyBinding::new("enter", RailActivate, Some(RAIL_CONTEXT)),
        KeyBinding::new("space", RailActivate, Some(RAIL_CONTEXT)),
        KeyBinding::new("up", SearchUp, Some(SEARCHING)),
        KeyBinding::new("down", SearchDown, Some(SEARCHING)),
        KeyBinding::new("escape", CloseSearch, Some(SEARCHING)),
    ]);
    for context in [
        RAIL_CONTEXT,
        SEARCHING,
        CONTEXT,
        PLANNING,
        PLAN_INPUT,
        PLAN_CONFIRM,
        EDITING,
        CHOOSING,
        REMINDERS,
        REMINDER_DRAFT,
        REMINDER_CONFIRM,
        REMINDER_RESULT,
    ] {
        cx.bind_keys([
            KeyBinding::new("ctrl-q", Quit, Some(context)),
            KeyBinding::new("ctrl-w", Quit, Some(context)),
            KeyBinding::new("cmd-w", Quit, Some(context)),
            KeyBinding::new("cmd-q", Quit, Some(context)),
        ]);
    }
    cx.bind_keys([
        KeyBinding::new("escape", ResumeWindow, Some(CHECK_WINDOW)),
        KeyBinding::new("ctrl-d", DiscardWindow, Some(CHECK_WINDOW)),
        KeyBinding::new("escape", ReminderClose, Some(REMINDERS)),
        KeyBinding::new("escape", ReminderClose, Some(REMINDER_DRAFT)),
        KeyBinding::new("escape", ReminderClose, Some(REMINDER_CONFIRM)),
        KeyBinding::new("escape", ReminderClose, Some(REMINDER_RESULT)),
        KeyBinding::new("a", ReminderNew, Some(REMINDERS)),
        KeyBinding::new("r", ReminderRefresh, Some(REMINDERS)),
        KeyBinding::new("left", ReminderPrev, Some(REMINDERS)),
        KeyBinding::new("right", ReminderNext, Some(REMINDERS)),
        KeyBinding::new("enter", ReminderReview, Some(REMINDER_DRAFT)),
        KeyBinding::new("ctrl-enter", ReminderSave, Some(REMINDER_CONFIRM)),
        KeyBinding::new("escape", PlanClose, Some(PLANNING)),
        KeyBinding::new("escape", PlanClose, Some(PLAN_CONFIRM)),
        KeyBinding::new("escape", PlanClose, Some(PLAN_INPUT)),
        KeyBinding::new("pageup", PlanPageUp, Some(PLANNING)),
        KeyBinding::new("pagedown", PlanPageDown, Some(PLANNING)),
        KeyBinding::new("pageup", PlanPageUp, Some(PLAN_CONFIRM)),
        KeyBinding::new("pagedown", PlanPageDown, Some(PLAN_CONFIRM)),
        KeyBinding::new("enter", PlanConfirm, Some(PLAN_INPUT)),
        KeyBinding::new("enter", PlanConfirm, Some(PLANNING)),
        KeyBinding::new("ctrl-enter", PlanCommit, Some(PLAN_CONFIRM)),
        KeyBinding::new("r", PlanReload, Some(PLANNING)),
        KeyBinding::new("u", PlanUndo, Some(PLANNING)),
        KeyBinding::new("space", PlanToggle, Some(PLANNING)),
        KeyBinding::new("j", PlanDown, Some(PLANNING)),
        KeyBinding::new("k", PlanUp, Some(PLANNING)),
        KeyBinding::new("up", PlanUp, Some(PLANNING)),
        KeyBinding::new("down", PlanDown, Some(PLANNING)),
        KeyBinding::new("left", PlanPrev, Some(PLANNING)),
        KeyBinding::new("right", PlanNext, Some(PLANNING)),
        KeyBinding::new("a", PlanAppend, Some(PLANNING)),
        KeyBinding::new("e", PlanAdjust, Some(PLANNING)),
        KeyBinding::new("enter", Confirm, Some(EDITING)),
        KeyBinding::new("escape", Cancel, Some(EDITING)),
        KeyBinding::new("ctrl-d", ClearDate, Some(EDITING)),
        KeyBinding::new("ctrl-m", MoreFields, Some(EDITING)),
        KeyBinding::new("ctrl-e", Revise, Some(EDITING)),
        KeyBinding::new("up", PrevBlock, Some(CHOOSING)),
        KeyBinding::new("k", PrevBlock, Some(CHOOSING)),
        KeyBinding::new("down", NextBlock, Some(CHOOSING)),
        KeyBinding::new("j", NextBlock, Some(CHOOSING)),
        KeyBinding::new("enter", Confirm, Some(CHOOSING)),
        KeyBinding::new("escape", Cancel, Some(CHOOSING)),
    ]);
}

fn should_roll(live: Option<NaiveDate>, selected: NaiveDate, today: NaiveDate) -> bool {
    live == Some(selected) && selected != today
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CloseAction {
    Window,
    Reminder,
    Plan,
    Editor,
}

pub struct WorkspaceApp {
    paths: WorkspacePaths,
    timezone: Tz,
    workspace_zone: Tz,
    theme: TuiTheme,
    palette: Palette,
    day: NaiveDate,
    live_day: Option<NaiveDate>,
    cache: ViewCache,
    schedule: Schedule,
    calendar: ui::calendar::Calendar,
    location: Location,
    history: Vec<Visit>,
    forward: Vec<Visit>,
    rail_folded: bool,
    rail_open: bool,
    rail_cursor: usize,
    rail_scroll: gpui_kit::ScrollHandle,
    inspectors: Inspectors,
    graph_anchor: Option<DependencyDetails>,
    search: Option<ui::search::Query>,
    details: Option<DependencyDetails>,
    inbox: Vec<InboxSummary>,
    reminders: Option<reminders::Inbox>,
    board: planning::Board,
    review: Vec<mcbtodo_client::model::ReviewItem>,
    review_task: Option<gpui_kit::Task<()>>,
    review_error: Option<String>,
    review_counts: [usize; 3],
    inbox_task: Option<gpui_kit::Task<()>>,
    inbox_error: Option<String>,
    editor: Option<edit::Editor>,
    window_title: &'static str,
    notice: Option<edit::Notice>,
    pending: bool,
    load_error: Option<String>,
    watch: Option<VaultWatchStatus>,
    detail_error: Option<String>,
    timer: Option<TimerStatus>,
    timer_error: Option<String>,
    timer_task: Option<gpui_kit::Task<()>>,
    timer_writing: bool,
    viewport: gpui_kit::Size<gpui_kit::Pixels>,
    close_focus: Option<(CloseAction, gpui_kit::FocusHandle)>,
    drafts: std::collections::HashMap<edit::DraftKey, edit::Draft>,
    focus_handle: gpui_kit::FocusHandle,
    list_scroll: UniformListScrollHandle,
    edges_scroll: [UniformListScrollHandle; 2],
    // Replacing a task drops its receiver, even when returning to an earlier
    // selection before that selection's first request has finished.
    views_task: Option<gpui_kit::Task<()>>,
    detail_task: Option<gpui_kit::Task<()>>,
    open_after_read: bool,
    _tick: gpui_kit::Task<()>,
}

impl WorkspaceApp {
    pub fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        paths: WorkspacePaths,
        timezone: Tz,
        workspace_zone: Tz,
        theme: TuiTheme,
        opening: crate::Opening,
    ) -> Self {
        let weak = cx.weak_entity();
        crate::windows::guard_close(window, cx, move |w, cx| {
            weak.update(cx, |app, cx| app.can_close(w, cx))
                .unwrap_or(true)
        });
        let zone = if !opening.agenda {
            workspace_zone
        } else {
            timezone
        };
        let day = opening
            .date
            .unwrap_or_else(|| chrono::Utc::now().with_timezone(&zone).date_naive());
        let mut app = Self {
            paths,
            timezone,
            workspace_zone,
            theme,
            palette: Palette::for_choice(theme),
            day,
            live_day: opening.date.is_none().then_some(day),
            cache: ViewCache::default(),
            schedule: Schedule::default(),
            calendar: Default::default(),
            location: if opening.review {
                Location::Review(None)
            } else if opening.agenda {
                Location::Day(None)
            } else {
                Location::Board(0, None)
            },
            board: planning::Board::default(),
            history: Vec::new(),
            forward: Vec::new(),
            rail_folded: false,
            rail_open: false,
            rail_cursor: 0,
            rail_scroll: Default::default(),
            inspectors: Default::default(),
            graph_anchor: None,
            search: None,
            details: None,
            inbox: Vec::new(),
            reminders: None,
            review: Vec::new(),
            review_task: None,
            review_error: None,
            review_counts: [0; 3],
            inbox_task: None,
            inbox_error: None,
            editor: None,
            window_title: "",
            notice: None,
            pending: true,
            load_error: None,
            watch: None,
            detail_error: None,
            timer: None,
            timer_error: None,
            timer_task: None,
            timer_writing: false,
            viewport: window.viewport_size(),
            close_focus: None,
            drafts: Default::default(),
            focus_handle: cx.focus_handle(),
            list_scroll: UniformListScrollHandle::new(),
            edges_scroll: Default::default(),
            views_task: None,
            detail_task: None,
            open_after_read: false,
            _tick: cx.spawn(async move |this, cx| {
                let mut poll_plans = false;
                loop {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    let Some(entity) = this.upgrade() else { break };
                    let paths = entity.update(cx, |app, cx| {
                        poll_plans = !poll_plans;
                        if poll_plans
                            && matches!(app.location, Location::Board(..))
                            && app.board.panel.is_none()
                        {
                            app.read_plans(cx);
                        }
                        if app.live_day.is_some()
                            && app.board.panel.is_none()
                            && !app.pending
                            && app.editor.is_none()
                            && app.reminders.is_none()
                            && matches!(
                                app.location,
                                Location::Board(..) | Location::Day(_) | Location::Review(_)
                            )
                        {
                            let today = app.today();
                            if should_roll(app.live_day, app.day, today) {
                                app.go_to_today(today, cx);
                            }
                        }
                        app.run_timer(TimerOperation::Status, cx);
                        app.paths.clone()
                    });
                    drop(entity);
                    let observed = cx
                        .background_spawn(
                            async move { daemon_client::vault_watch_status(&paths).ok() },
                        )
                        .await;
                    let _ = this.update(cx, |app, cx| {
                        if app.pending {
                            return;
                        }
                        if observed.is_some()
                            && (app.watch != observed
                                || app.load_error.is_some()
                                || (matches!(app.location, Location::Board(..))
                                    && app.board.error.is_some()))
                        {
                            app.reload(cx);
                        } else if observed.is_none() && app.watch.take().is_some() {
                            cx.notify();
                        }
                    });
                }
            }),
        };
        app.reload(cx);
        window.focus(&app.focus_handle, cx);
        app
    }

    fn grid_start(&self) -> NaiveDate {
        Self::month_start(self.day)
    }

    fn month_start(day: NaiveDate) -> NaiveDate {
        let first = day.with_day(1).unwrap();
        first - chrono::Duration::days(i64::from(first.weekday().num_days_from_monday()))
    }

    fn reload(&mut self, cx: &mut Context<Self>) {
        self.open_after_read = false;
        if matches!(self.location, Location::Board(..)) {
            // The workbench already contains the day's rows and write
            // revisions. Only build the six-week projection when requested.
            self.run_timer(TimerOperation::Status, cx);
            self.read_board(cx);
            self.read_plans(cx);
            return;
        }
        self.board.loading = None;
        self.board.data = None;
        if matches!(self.location, Location::Inbox(_)) {
            self.read_inbox(cx);
        }
        self.run_timer(TimerOperation::Status, cx);
        self.pending = true;
        self.load_error = None;
        let paths = self.paths.clone();
        let start = self.grid_start();
        let window = DateSpan::new(start, start + chrono::Duration::days(41)).unwrap();
        let request = daemon_client::view_request(&self.cache, self.timezone.name(), window);
        self.views_task = Some(cx.spawn(async move |this, cx| {
            // Sample before fetching. An edit during the read must still
            // invalidate it on the next probe.
            let (watch, result) = cx
                .background_spawn(async move {
                    let watch = daemon_client::vault_watch_status(&paths).ok();
                    (watch, daemon_client::fetch_view_update(&paths, request))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.pending = false;
                let old = app.cache.version();
                match result.and_then(|update| update.apply(&mut app.cache)) {
                    Ok(()) => {
                        app.watch = watch;
                        if old != app.cache.version() || app.schedule.start != Some(start) {
                            app.schedule = Schedule::build(&app.cache, start, app.timezone);
                        }
                        if matches!(app.location, Location::Review(_)) {
                            app.read_review(cx);
                        } else if matches!(app.location, Location::Inbox(_) | Location::Board(..)) {
                            cx.notify();
                        } else {
                            app.graph_anchor = None;
                            app.locate(app.location, cx);
                        }
                    }
                    Err(err) => {
                        app.load_error = Some(err.to_string());
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    // The daily query and the date grid have independent versions. Finish
    // selecting the work UUID before asking for its editable revision.
    fn read_review(&mut self, cx: &mut Context<Self>) {
        let paths = self.paths.clone();
        let day = self.day;
        self.review_error = None;
        self.review_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { daemon_client::review(&paths, day) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.review_task = None;
                let Location::Review(previous) = app.location else {
                    return;
                };
                if app.day != day {
                    return;
                }
                let id = match result {
                    Ok(rows) => {
                        let id = previous
                            .filter(|id| rows.iter().any(|r| r.item.id == *id))
                            .or_else(|| rows.first().map(|r| r.item.id));
                        app.review_counts =
                            rows.iter()
                                .fold([0; 3], |[overdue, yesterday, unscheduled], row| {
                                    [
                                        overdue + usize::from(row.overdue),
                                        yesterday + usize::from(row.yesterday),
                                        unscheduled + usize::from(row.unscheduled),
                                    ]
                                });
                        app.review = rows;
                        id
                    }
                    Err(error) => {
                        app.review.clear();
                        app.review_error = Some(error.to_string());
                        None
                    }
                };
                app.locate(Location::Review(id), cx);
            });
        }));
        cx.notify();
    }

    fn rows(&self) -> &[usize] {
        self.schedule.day(self.day)
    }

    fn agenda_row(&self, index: usize) -> &CalendarItem {
        &self.cache.calendar()[self.rows()[index]]
    }

    fn selected_work(&self) -> Option<Id> {
        match self.location {
            Location::Board(..) => self.location.id().filter(|id| {
                self.board
                    .data
                    .as_ref()
                    .is_some_and(|b| b.revisions.contains_key(id))
            }),
            Location::Day(_) => self
                .location
                .id()
                .filter(|id| self.schedule.work.contains_key(id)),
            _ => self.location.id(),
        }
    }

    fn locate(&mut self, location: Location, cx: &mut Context<Self>) {
        self.open_after_read = false;
        if self.location.id() != location.id() {
            self.inspectors.expanded = [false; 2];
        }
        if let Location::Graph {
            root,
            edge: Some(_),
        } = location
        {
            if self.details.as_ref().is_some_and(|d| d.item.id == root) {
                self.graph_anchor = self.details.take();
            } else if self
                .graph_anchor
                .as_ref()
                .is_some_and(|d| d.item.id != root)
            {
                self.graph_anchor = None;
            }
        } else {
            self.graph_anchor = None;
        }
        let opened_board = matches!(location, Location::Board(..))
            && !matches!(self.location, Location::Board(..));
        if matches!(self.location, Location::Board(..)) && !matches!(location, Location::Board(..))
        {
            self.location = location;
            self.detail_task = None;
            self.details = None;
            self.reload(cx);
            return;
        }
        if !matches!(location, Location::Board(..)) {
            self.board.loading = None;
            self.board.data = None;
        }
        let opened_inbox =
            matches!(location, Location::Inbox(_)) && !matches!(self.location, Location::Inbox(_));
        let opened_review = matches!(location, Location::Review(_))
            && !matches!(self.location, Location::Review(_));
        if !matches!(location, Location::Review(_)) {
            self.review_task = None;
            self.review.clear();
        }
        self.location = match location {
            Location::Day(key) => {
                // Resolve an explicit list/board choice *after* the initial
                // board → calendar fetch. Never edit the day's first unrelated item.
                let (day, slot) = self.schedule.calendar_target(
                    self.cache.calendar(),
                    self.day,
                    key,
                    self.calendar.view != ui::calendar::View::Day,
                );
                if day != self.day {
                    self.restore(
                        Visit {
                            day,
                            location: Location::Day(slot),
                            view: self.calendar.view,
                        },
                        cx,
                    );
                    return;
                }
                Location::Day(slot)
            }
            Location::Work(id) => {
                Location::Work(self.schedule.restore_work(self.cache.graph(), id))
            }
            graph => graph,
        };
        if opened_inbox {
            self.read_inbox(cx);
        }
        self.detail_task = None;
        self.detail_error = None;
        self.details = None;
        if opened_board {
            self.read_board(cx);
            self.read_plans(cx);
            return;
        }
        if opened_review {
            self.read_review(cx);
            return;
        }
        self.reveal();
        cx.notify();
        if self.board_summary().is_some() {
            return;
        }
        let Some(id) = self.selected_work() else {
            return;
        };
        let paths = self.paths.clone();
        // A graph keeps the anchor stable while the inspector follows the
        // selected UUID. History can restore an edge without its former anchor.
        let root = match self.location {
            Location::Graph {
                root,
                edge: Some(_),
            } if self.graph_anchor.is_none() => Some(root),
            _ => None,
        };
        self.detail_task = Some(cx.spawn(async move |this, cx| {
            let (anchor, result) = cx
                .background_spawn(async move {
                    let anchor = root.map(|root| daemon_client::dependency_details(&paths, root));
                    (anchor, daemon_client::dependency_details(&paths, id))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.selected_work() != Some(id) {
                    return;
                }
                let open = std::mem::take(&mut app.open_after_read);
                if let Some(anchor) = anchor {
                    match anchor {
                        Ok(d) if neighbors(&d).any(|r| r.id == id) => app.graph_anchor = Some(d),
                        Ok(_) => {
                            app.location = Location::Graph {
                                root: id,
                                edge: None,
                            };
                            app.note("依赖已经变化，已定位原选中工作。", cx);
                        }
                        Err(error) => {
                            app.location = Location::Graph {
                                root: id,
                                edge: None,
                            };
                            app.note(format!("无法读取原中心项 · {error}"), cx);
                        }
                    }
                }
                match result {
                    Ok(details) => {
                        if matches!(app.location, Location::Board(..))
                            && app.board.data.as_ref().and_then(|b| b.revisions.get(&id))
                                != Some(&details.revision)
                        {
                            app.detail_error = Some("工作项已变更，按 R 重新读取。".into());
                            cx.notify();
                            return;
                        }
                        if matches!(app.location, Location::Review(_))
                            && app
                                .index()
                                .is_none_or(|i| app.review[i].revision != details.revision)
                        {
                            app.detail_error = Some("工作项已变更，按 R 重新读取。".into());
                            cx.notify();
                            return;
                        }
                        app.details = Some(details);
                        if open
                            && app.search.is_none()
                            && app.editor.is_none()
                            && app.close_focus.is_none()
                            && !app.rail_open
                            && app.board.panel.is_none()
                            && app.reminders.is_none()
                        {
                            app.locate_work(id, cx);
                        } else {
                            app.reveal();
                        }
                    }
                    Err(err) => app.detail_error = Some(err.to_string()),
                }
                cx.notify();
            });
        }));
    }

    fn graph_details(&self) -> Option<&DependencyDetails> {
        let Location::Graph { root, .. } = self.location else {
            return None;
        };
        self.graph_anchor
            .as_ref()
            .or(self.details.as_ref())
            .filter(|d| d.item.id == root)
    }

    fn index(&self) -> Option<usize> {
        match self.location {
            Location::Board(lane, slot) => self.board.index(lane, slot?),
            Location::Review(id) => self.review.iter().position(|row| Some(row.item.id) == id),
            Location::Inbox(id) => self.inbox.iter().position(|row| Some(row.id) == id),
            Location::Day(key) => self
                .rows()
                .iter()
                .position(|&i| Some(Slot::from(&self.cache.calendar()[i])) == key),
            Location::Work(id) => self.schedule.work.get(&id?).copied(),
            Location::Graph { edge, .. } => {
                neighbors(self.graph_details()?).position(|r| Some(r.id) == edge)
            }
        }
    }

    fn reveal(&self) {
        if let Location::Board(lane, _) = self.location {
            self.board.columns.scroll_to_item(lane);
        }
        let Some(index) = self.index() else { return };
        if let Location::Board(lane, _) = self.location {
            self.board.scroll[lane].scroll_to_item(index, ScrollStrategy::Nearest);
        } else if matches!(self.location, Location::Graph { .. }) {
            let split = self.graph_details().unwrap().prerequisites.len();
            let side = usize::from(index >= split);
            self.edges_scroll[side].scroll_to_item(index - split * side, ScrollStrategy::Nearest);
        } else {
            self.list_scroll
                .scroll_to_item(index, ScrollStrategy::Nearest);
        }
    }

    fn list_location(&self, i: usize) -> Option<Location> {
        Some(match self.location {
            Location::Day(_) => Location::Day(Some(Slot::from(
                self.cache.calendar().get(*self.rows().get(i)?)?,
            ))),
            Location::Work(_) => Location::Work(Some(self.cache.graph().get(i)?.id)),
            Location::Review(_) => Location::Review(Some(self.review.get(i)?.item.id)),
            Location::Inbox(_) => Location::Inbox(Some(self.inbox.get(i)?.id)),
            Location::Board(..) | Location::Graph { .. } => return None,
        })
    }

    fn select_index(&mut self, i: usize, cx: &mut Context<Self>) {
        match self.location {
            Location::Board(lane, _) => self.select_board(lane, i, cx),
            Location::Graph { root, .. } => {
                if let Some(id) = self
                    .graph_details()
                    .and_then(|d| neighbors(d).nth(i))
                    .map(|r| r.id)
                {
                    self.locate(
                        Location::Graph {
                            root,
                            edge: Some(id),
                        },
                        cx,
                    );
                }
            }
            _ => {
                if let Some(location) = self.list_location(i) {
                    self.locate(location, cx);
                }
            }
        }
    }

    fn today(&self) -> NaiveDate {
        let zone = if matches!(self.location, Location::Board(..) | Location::Review(_)) {
            self.workspace_zone
        } else {
            self.timezone
        };
        chrono::Utc::now().with_timezone(&zone).date_naive()
    }

    fn go_to_today(&mut self, today: NaiveDate, cx: &mut Context<Self>) {
        self.select_day(today, cx);
        self.live_day = Some(today);
    }

    fn select_day(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        self.live_day = None;
        let target = match self.location {
            Location::Board(lane, _) => Location::Board(lane, None),
            Location::Review(_) => Location::Review(None),
            _ => Location::Day(None),
        };
        self.jump(day, target, cx);
    }

    fn horizontal(&mut self, right: bool, cx: &mut Context<Self>) {
        if matches!(self.location, Location::Graph { .. }) {
            if let Some(details) = self.graph_details() {
                if right && !details.dependents.is_empty() {
                    self.select_index(details.prerequisites.len(), cx);
                } else if !right && !details.prerequisites.is_empty() {
                    self.select_index(0, cx);
                }
            }
        } else {
            self.select_day(
                self.day + chrono::Duration::days(if right { 1 } else { -1 }),
                cx,
            );
        }
    }

    fn len(&self) -> usize {
        match self.location {
            Location::Graph { .. } => self
                .graph_details()
                .map_or(0, |d| d.prerequisites.len() + d.dependents.len()),
            Location::Board(lane, _) => self.board.len(lane),
            Location::Day(_) => self.rows().len(),
            Location::Work(_) => self.cache.graph().len(),
            Location::Inbox(_) => self.inbox.len(),
            Location::Review(_) => self.review.len(),
        }
    }

    fn show_graph(&mut self, id: Id, cx: &mut Context<Self>) {
        self.edges_scroll = Default::default();
        self.jump(
            self.day,
            Location::Graph {
                root: id,
                edge: None,
            },
            cx,
        );
    }

    fn run_timer(&mut self, operation: TimerOperation, cx: &mut Context<Self>) {
        let status = operation == TimerOperation::Status;
        if self.timer_writing || status && self.timer_task.is_some() {
            return;
        }
        self.timer_writing = !status;
        let paths = self.paths.clone();
        self.timer_task = Some(cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move { daemon_client::timer(&paths, operation) })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.timer_task = None;
                app.timer_writing = false;
                match result {
                    Ok(status) => {
                        app.timer = Some(status);
                        app.timer_error = None;
                    }
                    Err(err) => app.timer_error = Some(err.to_string()),
                }
                cx.notify();
            });
        }));
    }
}
