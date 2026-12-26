//! Commands, menus and the keyboard guide share their labels and preconditions.
//! The query is local UI state. It is never passed to a shell or an Agent.
use super::*;
use chrome::{control, key};
use chrono::{NaiveDate, TimeDelta, Utc};
use gpui_kit::prelude::FluentBuilder as _;
use mcbtodo_client::desk::{HistoryEntry, shift_block};

#[derive(Debug, PartialEq, Eq)]
enum HistoryTarget {
    Plan(Id),
    Work(Id),
    Unavailable,
    Confirming,
}

fn history_target(desk: &Desk, entry: &HistoryEntry) -> HistoryTarget {
    if desk.confirm {
        HistoryTarget::Confirming
    } else if let Some(id) = entry.plan
        && desk.plans.iter().any(|p| p.id == id)
    {
        HistoryTarget::Plan(id)
    } else if let Some(id) = entry.item
        && desk.view.rows.iter().any(|r| r.item.id == id)
    {
        HistoryTarget::Work(id)
    } else {
        HistoryTarget::Unavailable
    }
}

fn history_hint(desk: &Desk, selected: Option<&HistoryEntry>) -> &'static str {
    match selected.map(|entry| history_target(desk, entry)) {
        Some(HistoryTarget::Plan(_)) => "Enter 定位计划    Esc 关闭",
        Some(HistoryTarget::Work(_)) => "Enter 定位工作    Esc 关闭",
        Some(HistoryTarget::Unavailable) => "记录仍在，原工作或计划已不可见。",
        Some(HistoryTarget::Confirming) => "请先确认计划或退出预览。",
        None => "Esc 关闭",
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Panel {
    Actions,
    Guide,
    Log,
}
pub(in crate::desk) struct Palette {
    panel: Panel,
    query: String,
    selected: usize,
    scroll: UniformListScrollHandle,
    warning: Option<String>,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Task {
    Add,
    Schedule,
    Rename,
    Done,
    Due,
    Unschedule,
    Details,
    Multi,
    Find,
    Today,
    Date,
    Week,
    Month,
    Items,
    Graph,
    Scopes,
    Chat,
    Agents,
    Models,
    Plans,
    Back,
    Forward,
    Undo,
    Redo,
    NewWindow,
    Theme,
    Preferences,
    Log,
    Help,
}
const TASKS: &[Task] = &[
    Task::Add,
    Task::Schedule,
    Task::Rename,
    Task::Done,
    Task::Due,
    Task::Unschedule,
    Task::Details,
    Task::Multi,
    Task::Find,
    Task::Today,
    Task::Date,
    Task::Week,
    Task::Month,
    Task::Items,
    Task::Graph,
    Task::Scopes,
    Task::Chat,
    Task::Models,
    Task::Agents,
    Task::Plans,
    Task::Back,
    Task::Forward,
    Task::Undo,
    Task::Redo,
    Task::NewWindow,
    Task::Preferences,
    Task::Theme,
    Task::Log,
    Task::Help,
];
impl Task {
    pub(super) fn info(self) -> (&'static str, &'static str, &'static str, Icon) {
        match self {
            Self::Add => ("新建工作", "A", "add new 新建事项", Icon::Plus),
            Self::Schedule => (
                "安排或移动时段",
                "T",
                "plan time move 改期 排期",
                Icon::Clock,
            ),
            Self::Rename => ("修改标题", "E", "rename edit 编辑", Icon::Edit),
            Self::Done => ("标为完成", "X", "done 完成", Icon::Check),
            Self::Due => ("设置截止日期", "D", "due 截止", Icon::Calendar),
            Self::Unschedule => ("取消排期", "N", "unschedule", Icon::Clock),
            Self::Details => ("查看工作详情", "Enter", "why detail 依赖", Icon::Pane),
            Self::Multi => ("切换多选", "V", "select 选区", Icon::Multi),
            Self::Find => ("在当前范围查找", "Ctrl K", "search find 查找", Icon::Find),
            Self::Today => ("回到今天", "G G", "today", Icon::Calendar),
            Self::Date => ("跳到日期", ":date", "date 日期", Icon::Calendar),
            Self::Week => ("日程 · 周", "F6", "week 周视图", Icon::Calendar),
            Self::Month => ("日程 · 月", "F7", "month 月视图", Icon::Calendar),
            Self::Items => (
                "日程 · 工作项",
                "F8",
                "outline items 大纲 列表 收件箱",
                Icon::List,
            ),
            Self::Graph => ("关系图", "F9", "graph canvas 依赖图 集合 边界", Icon::Graph),
            Self::Scopes => (
                "工作环境与资源",
                "Ctrl S",
                "groups scopes scope",
                Icon::Scope,
            ),
            Self::Models => (
                "选择会话模型",
                "Ctrl Shift M",
                "model 模型 切换模型",
                Icon::Model,
            ),
            Self::Agents => (
                "连接 Agent 与本机模型",
                "",
                "agent 登录 模型 设置 接入 终端 tui acp cli codex opencode",
                Icon::Chat,
            ),
            Self::Chat => ("独立会话", "Ctrl L", "chat agent 会话", Icon::Chat),
            Self::Plans => ("审阅共享计划", "Ctrl P", "plans 计划", Icon::Plan),
            Self::Back => ("后退", "Ctrl O", "back 返回", Icon::Left),
            Self::Forward => ("前进", "Ctrl I", "forward", Icon::Right),
            Self::Undo => ("撤销", "Ctrl Z", "undo 撤回", Icon::Undo),
            Self::Redo => ("重做", "Ctrl Shift Z", "redo", Icon::Redo),
            Self::NewWindow => (
                if cfg!(target_os = "android") {
                    "新建独立视图"
                } else {
                    "在新窗口打开当前工作区"
                },
                "Ctrl Shift N",
                "window scope 新窗口",
                Icon::Duplicate,
            ),
            Self::Preferences => (
                "设置",
                "Ctrl ,",
                "preferences settings 设置 外观 模型 快捷键",
                Icon::Settings,
            ),
            Self::Theme => (
                "切换外观",
                "Ctrl Shift T",
                "theme light dark 浅色 深色",
                Icon::Contrast,
            ),
            Self::Log => ("操作历史", "Ctrl H", "history log 记录", Icon::History),
            Self::Help => (
                "操作指南",
                "F1",
                "help shortcuts 帮助 快捷键",
                Icon::Command,
            ),
        }
    }
    pub(super) fn label(self, desk: &Desk) -> String {
        let label = self.info().0;
        let name = match self {
            Self::Undo => desk.undo_label(),
            Self::Redo => desk.redo_label(),
            _ => None,
        };
        name.map_or_else(|| label.to_string(), |s| format!("{label} · {s}"))
    }
    pub(super) fn hint(self, desk: &Desk) -> String {
        format!("{}    {}", self.label(desk), self.info().1)
    }
}
fn parts(query: &str) -> (&str, &str) {
    let q = query.trim_start().trim_start_matches(':').trim_start();
    let (name, arg) = q.split_once(char::is_whitespace).unwrap_or((q, ""));
    (name, arg.trim())
}
pub(super) fn matches(query: &str) -> Vec<Task> {
    let (q, arg) = parts(query);
    let q = q.to_lowercase();
    let mut rows: Vec<_> = TASKS
        .iter()
        .copied()
        .filter(|task| {
            let (label, _, aliases, _) = task.info();
            if arg.is_empty() {
                label.contains(&q) || aliases.contains(&q)
            } else {
                label == q || aliases.split_whitespace().any(|a| a == q)
            }
        })
        .collect();
    rows.sort_by_key(|t| {
        let (label, _, aliases, _) = t.info();
        !aliases.split_whitespace().any(|a| a == q) && label != q
    });
    rows
}
fn resolve_day(input: &str, base: NaiveDate, today: NaiveDate) -> Option<NaiveDate> {
    match input {
        "today" | "今天" => Some(today),
        "tomorrow" | "明天" => today.succ_opt(),
        _ if input.starts_with(['+', '-']) => {
            let days = input.strip_suffix('d')?.parse::<i64>().ok()?;
            base.checked_add_signed(TimeDelta::try_days(days)?)
        }
        _ => input.parse().ok(),
    }
    .filter(|d| (1..=9999).contains(&d.year()))
}
// A direct journal-row button selects its own work before dispatch. A
// command opened from prose must not inherit an old board selection.
fn journal_target_matches(palette_open: bool, inspected: Option<Id>, focused: Option<Id>) -> bool {
    focused.is_some() && (!palette_open || inspected == focused)
}

impl Workbench {
    pub(super) fn enabled(&self, t: Task) -> bool {
        self.enabled_for(t, self.selected())
    }
    // Menus opened on an unselected row must preview its actions without
    // moving the selection. Recheck these same predicates when dispatching.
    pub(super) fn enabled_for(&self, t: Task, target: Option<&Row>) -> bool {
        use Task::*;
        if self.sending || self.form.is_some() || self.nav.shift.is_some() || self.room.editing() {
            return false;
        }
        if self.offline.is_some() {
            return matches!(t, Log | Help | Preferences);
        }
        let board = self.page == Page::Board;
        let write = self.shown.can_write_work();
        let journal = self.page == Page::Scopes
            && self.room.is_journal()
            && journal_target_matches(
                self.palette.is_some(),
                self.panels.journal_work,
                self.shown.focus,
            );
        let single = (board || journal)
            && !self.nav.multi
            && self.nav.calendar_details == navigation::CalendarDetails::Work;
        match t {
            Models => self.page == Page::Chat && self.settings.is_none() && !self.shown.confirm,
            Back | Forward => self.trail.available(t == Back),
            Undo => self.shown.can_undo() && !self.shown.confirm,
            Redo => self.shown.can_redo() && !self.shown.confirm,
            Multi => board && write && self.nav.mode == Mode::Items && !self.nav.in_inbox(),
            Add => write && board && !self.nav.multi,
            Done => {
                single
                    && write
                    && !self.shown.confirm
                    && target.is_some_and(|r| r.ready)
                    && self.can_write()
            }
            Rename | Due => single && write && target.is_some_and(|r| r.item.status.is_active()),
            Schedule if self.nav.multi => board && write && !self.nav.marked.is_empty(),
            Schedule => self.enabled_for(Rename, target),
            Unschedule => {
                self.enabled_for(Rename, target)
                    && target.is_some_and(|r| {
                        r.item.block.is_some()
                            && (r.item.extra_blocks.is_empty()
                                || (board
                                    && matches!(self.nav.mode, Mode::Month | Mode::Week)
                                    && self.panels.segment_focus.is_some_and(|(id, slot)| {
                                        id == r.item.id
                                            && r.item
                                                .blocks_on(self.shown.view.date, self.shown.zone)
                                                .any(|b| b == slot)
                                    })))
                    })
            }
            Details => board && !self.nav.multi,
            Find => true,
            Today | Date => self.page != Page::Review,
            _ => true,
        }
    }
    pub(super) fn open_panel(&mut self, panel: Panel, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() || self.sending || self.nav.shift.is_some() {
            return;
        }
        if !self.begin_shell_navigation(w, cx) {
            return;
        }
        self.completing = None;
        self.palette = Some(Palette {
            panel,
            query: String::new(),
            selected: 0,
            scroll: Default::default(),
            warning: None,
        });
        if panel == Panel::Actions {
            self.command_input.update(cx, |s, cx| {
                s.set_value("", w, cx);
                s.focus(w, cx);
            });
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }
    pub(in crate::desk) fn dismiss_palette(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.palette = None;
        if self.page == Page::Chat {
            self.input.update(cx, |s, cx| s.focus(w, cx));
        } else if self.nav.finding {
            self.search.update(cx, |s, cx| s.focus(w, cx));
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }
    pub(in crate::desk) fn filter_commands(
        &mut self,
        q: String,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .palette
            .as_ref()
            .is_none_or(|p| p.panel != Panel::Actions)
        {
            return;
        }
        if q == "ap" && self.enabled(Task::Schedule) {
            self.dismiss_palette(w, cx);
            self.perform(Task::Schedule, w, cx);
            return;
        }
        let Some(p) = &mut self.palette else { return };
        if q == " " {
            self.dismiss_palette(w, cx);
            self.find(w, cx);
            return;
        }
        p.query = q;
        p.selected = 0;
        p.warning = None;
        p.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }
    pub(super) fn step_command(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(p) = &mut self.palette else { return };
        let n = match p.panel {
            Panel::Actions => matches(&p.query).len(),
            Panel::Log => self.shown.history().len(),
            Panel::Guide => QUICK_GUIDE.len(),
        };
        p.selected = p
            .selected
            .saturating_add_signed(step)
            .min(n.saturating_sub(1));
        p.warning = None;
        p.scroll.scroll_to_item(p.selected, ScrollStrategy::Nearest);
        cx.notify();
    }
    pub(in crate::desk) fn apply_command(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(p) = &self.palette else { return };
        if p.panel == Panel::Log {
            self.locate(p.selected, w, cx);
            return;
        }
        if p.panel == Panel::Guide {
            return;
        }
        if let Some(&task) = matches(&p.query).get(p.selected) {
            self.perform(task, w, cx);
        }
    }
    fn locate(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        let history = self.shown.history();
        let Some(entry) = history.get(index) else {
            return;
        };
        match history_target(&self.shown, entry) {
            HistoryTarget::Plan(id) => {
                self.dismiss_palette(w, cx);
                self.open_plan(id, w, cx);
            }
            HistoryTarget::Work(id) => {
                self.dismiss_palette(w, cx);
                self.inspect_visible_work(id, w, cx);
            }
            _ => self.warn(history_hint(&self.shown, Some(entry)), cx),
        }
    }
    fn warn(&mut self, s: &str, cx: &mut Context<Self>) {
        if let Some(p) = &mut self.palette {
            p.warning = Some(s.into());
        }
        cx.notify();
    }
    pub(super) fn perform(&mut self, t: Task, w: &mut Window, cx: &mut Context<Self>) {
        use Task::*;
        if self.task_center_active() && !self.begin_shell_navigation(w, cx) {
            return;
        }
        if !self.enabled(t) {
            self.warn("此操作当前不可用，请核对选择、范围和权限。", cx);
            return;
        }
        // Recheck at dispatch, including after closing a form or returning
        // from another page while a filtered work list was not rendered.
        if self.page == Page::Board
            && self.nav.mode == Mode::Items
            && !self.nav.multi
            && matches!(t, Done | Unschedule | Schedule | Rename | Due)
            && !self
                .nav
                .item_focus_visible(&self.shown, &self.nav.indices(&self.shown))
        {
            self.warn("原工作已不符合当前筛选，请重新选择。", cx);
            return;
        }
        // A calendar can retain the selection from a different week or
        // a filtered list. Don't mutate that invisible row on a single key.
        if matches!(t, Done | Unschedule)
            && self.page == Page::Board
            && matches!(self.nav.mode, Mode::Week | Mode::Month)
            && !self
                .panes(w.viewport_size().width.to_f64() as f32)
                .inspector
        {
            self.warn("请先点开日程，确认要修改的工作。", cx);
            return;
        }
        let q = self
            .palette
            .as_ref()
            .map(|p| p.query.clone())
            .unwrap_or_default();
        let (verb, arg) = parts(&q);
        if !arg.is_empty() && !matches!(t, Date | Schedule | Rename | Add) {
            self.warn("这条命令不接受参数。", cx);
            return;
        }
        if matches!(t, Done | Unschedule | Undo | Redo)
            && !q.trim().is_empty()
            && !(t
                .info()
                .2
                .split_whitespace()
                .any(|a| a.eq_ignore_ascii_case(verb))
                || t.info().0 == verb)
        {
            self.warn("请完整输入命令，或点击操作。", cx);
            return;
        }
        if t == Date || t == Schedule && !arg.is_empty() {
            let today = Utc::now().with_timezone(&self.shown.zone).date_naive();
            let group = t == Schedule
                && self.nav.multi
                && (self.nav.marked.len() > 1 || self.marked_has_segments());
            let row = if self.nav.multi {
                self.nav
                    .marked
                    .first()
                    .and_then(|&id| self.shown.view.rows.iter().find(|r| r.item.id == id))
            } else {
                self.selected()
            };
            let block = row.and_then(|r| self.selected_segment(r));
            let multi_segment = row.is_some_and(|r| !r.item.extra_blocks.is_empty());
            let from = if t == Date {
                self.shown.view.date
            } else if group {
                let Some(day) = self.marked_start() else {
                    self.warn("整体改期需要每一项都有时段。", cx);
                    return;
                };
                day
            } else if let Some(old) = block {
                old.start.with_timezone(&self.shown.zone).date_naive()
            } else if multi_segment {
                self.warn("这项工作有多个时段，请先选中具体时段。", cx);
                return;
            } else {
                self.shown.view.date
            };
            let Some(to) = resolve_day(arg, from, today) else {
                self.warn("日期请用 tomorrow、+2d 或 YYYY-MM-DD。", cx);
                return;
            };
            if t == Date {
                self.dismiss_palette(w, cx);
                self.go_day(to, w, cx);
            } else if group {
                self.dismiss_palette(w, cx);
                self.nav.shift = Some((from, to));
            } else {
                let value = if let Some(b) = block {
                    let Some(moved) = shift_block(b, (to - from).num_days(), self.shown.zone)
                    else {
                        self.warn("目标日期的本地时间不唯一或不存在。", cx);
                        return;
                    };
                    FormValue::schedule(&self.shown, Some(moved))
                } else {
                    self.default_time(to, 1)
                };
                self.dismiss_palette(w, cx);
                if self.nav.multi
                    && let Some(&id) = self.nav.marked.first()
                {
                    self.select(id, cx);
                    self.nav.clear_marks();
                }
                let kind = if multi_segment {
                    FormKind::Segment(block)
                } else {
                    FormKind::Schedule
                };
                self.edit("安排时段", kind, &value, w, cx);
            }
            return;
        }
        if self.palette.is_some() {
            self.dismiss_palette(w, cx);
        }
        match t {
            NewWindow => self.spawn_view(cx),
            Preferences => self.open_preferences(w, cx),
            Theme => {
                let name = crate::Appearance::cycle(w, cx);
                self.notice = Some(format!("外观 · {name}"));
                cx.notify();
            }
            Add if !arg.is_empty() => {
                self.edit("新工作", FormKind::Add, &FormValue::Text(arg.into()), w, cx)
            }
            Rename if !arg.is_empty() => self.edit(
                "编辑标题",
                FormKind::Rename,
                &FormValue::Text(arg.into()),
                w,
                cx,
            ),
            Add => self.new_work(w, cx),
            Rename => self.rename(w, cx),
            Due => self.deadline(w, cx),
            Schedule if self.nav.multi => self.shift_selection(w, cx),
            Schedule => self.start_schedule(w, cx),
            Multi => self.toggle_selection(cx),
            Details => {
                self.nav.hide_details = false;
                self.nav.compact_details = self.needs_detail_sheet(w);
                cx.notify();
            }
            Find => self.open_lookup(w, cx),
            Back | Forward => self.travel(t == Back, w, cx),
            Week => self.set_mode(Mode::Week, w, cx),
            Month => self.set_mode(Mode::Month, w, cx),
            Items => self.set_mode(Mode::Items, w, cx),
            Graph => self.set_mode(Mode::Graph, w, cx),
            Scopes => self.manage_scopes(w, cx),
            Models => self.open_model_picker(w, cx),
            Agents => self.open_agent_settings(w, cx),
            Chat => self.navigate(Page::Chat, w, cx),
            Plans => self.toggle_review(w, cx),
            Log => self.open_panel(Panel::Log, w, cx),
            Help => self.open_panel(Panel::Guide, w, cx),
            Today => {
                if self.page != Page::Board {
                    self.set_mode(Mode::Week, w, cx);
                }
                if self.nav.mode == Mode::Week {
                    self.reveal_week_time(
                        Utc::now().with_timezone(&self.shown.zone),
                        f32::from(w.viewport_size().height),
                    );
                }
                self.submit(Source::Button(DeskAction::Day(None)), w, cx);
            }
            Done => self.complete_selection(w, cx),
            Unschedule
                if self
                    .selected()
                    .is_some_and(|r| !r.item.extra_blocks.is_empty()) =>
            {
                if let Some((item, from)) = self.panels.segment_focus {
                    self.submit(
                        Source::Segment(segments::Edit {
                            item,
                            context: Box::new(DraftContext::new(&self.shown)),
                            from: Some(from),
                            to: None,
                        }),
                        w,
                        cx,
                    );
                }
            }
            Unschedule => self.submit(Source::Button(DeskAction::Unschedule), w, cx),
            Undo | Redo => self.submit(
                Source::Button(if t == Undo {
                    DeskAction::Undo
                } else {
                    DeskAction::Redo
                }),
                w,
                cx,
            ),
            Date => unreachable!(),
        }
    }
}

// Gestures that don't belong to a single menu entry.
type Shortcuts = &'static [(&'static str, &'static str)];
// Keep the compact F1 reference and the searchable settings list in sync.
const QUICK_GUIDE: Shortcuts = &[
    ("在当前范围查找", "Ctrl K"),
    ("审阅", "Ctrl P"),
    ("会话", "Ctrl L"),
    ("切换范围", "Ctrl Shift S"),
    ("右侧面板", "F4"),
    ("周历", "F6"),
    ("月历", "F7"),
    ("工作项", "F8"),
    ("关系图", "F9"),
];

pub(super) const GUIDE: &[(&str, Shortcuts)] = &[
    ("常用操作", QUICK_GUIDE),
    (
        "窗口与导航",
        &[
            ("命令面板", "Space  /  :  /  Ctrl Shift P"),
            ("新建窗口、关闭当前窗口", "Ctrl Shift N  /  Ctrl W"),
            ("切换浅色和深色", "Ctrl Shift T"),
            ("跳转日期", "date +2d  /  date 2026-12-18"),
            ("返回与前进", "Ctrl O  /  Ctrl I"),
            ("上一项、下一项", "K  /  J"),
            ("关系图列表、沿关系移动", "I  /  ←  /  →"),
            ("关窗时返回编辑、明确放弃", "Esc  /  Ctrl D"),
        ],
    ),
    (
        "工作与排期",
        &[
            ("翻周、翻月，或切换工作项排期参考日", "H  /  L  或  ←  /  →"),
            ("前置、后续、回到今天", "G D  /  G R  /  G G"),
            ("周历、月历查看当日并行", "Shift P"),
            ("查找覆盖与更多结果", "Tab  /  Shift Tab  /  ↵"),
            ("筛选工作列表", "/  或  Space Space"),
            ("新建、改名、完成", "A  /  E  /  X"),
            ("查看详情、收起侧栏", "Enter  /  F4"),
            ("排期、截止、移除所选时段", "T  /  D  /  N"),
            ("为同一工作添加时段", "Shift T"),
            ("选中可见的未完成工作", "%"),
            ("安排或移动时段", "Space A P"),
            ("多选、扩选、单独增减", "V  /  2 J  /  Ctrl 点击"),
            ("连续排期、整体改期", "选中后 Enter  /  M"),
            ("顺延选区", "plan +2d"),
        ],
    ),
    (
        "历史与协作",
        &[
            ("操作历史", "Ctrl H"),
            ("撤销、重做", "U  /  Shift U"),
            ("管理范围、文档和资源", "Ctrl S"),
            ("手账正文 · 保存", "Ctrl S  /  Ctrl Enter"),
            ("全部会话 · 选择并打开", "↑ ↓  /  Enter"),
            ("计划切换、逐行采纳", "[  ]  /  1 – 9"),
            ("复核、确认计划", "Enter  /  Ctrl Enter"),
            ("打开设置", "Ctrl ,"),
            ("选择会话模型", "Ctrl Shift M"),
            ("会话命令补全", "/  然后 Tab"),
            ("取消、退出", "Esc  /  Ctrl Q"),
        ],
    ),
];

pub(super) fn guide_keys() -> impl Iterator<Item = (&'static str, &'static str)> {
    GUIDE
        .iter()
        .flat_map(|(_, shortcuts)| shortcuts.iter().copied())
}

impl Workbench {
    pub(super) fn tool(&self, t: Task, cx: &mut Context<Self>) -> Stateful<Div> {
        let (label, _, _, kind) = t.info();
        let tip = t.hint(&self.shown);
        let enabled = self.enabled(t);
        let mut b = control(label)
            .tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
            })
            .child(icon(
                kind,
                if enabled {
                    colors().text
                } else {
                    colors().disabled
                },
            ));
        if enabled {
            b = b.on_click(cx.listener(move |app, _, w, cx| app.perform(t, w, cx)));
        } else {
            b = b.cursor_default();
        }
        b
    }
    fn guide_dialog(&self, p: &Palette, height: f32, cx: &mut Context<Self>) -> Div {
        let rows = uniform_list(
            "quick-guide",
            QUICK_GUIDE.len(),
            cx.processor(|_, range: std::ops::Range<usize>, _, _| {
                range
                    .map(|index| {
                        let (label, shortcut) = QUICK_GUIDE[index];
                        row()
                            .w_full()
                            .h(px(38.))
                            .px(px(7.))
                            .child(div().flex_1().child(label))
                            .child(key(shortcut))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&p.scroll)
        .h(px(
            (height * 0.85 - 152.).clamp(38., QUICK_GUIDE.len() as f32 * 38.)
        ))
        .w_full();
        let panel = crate::components::dialog_surface("operation-guide")
            .on_mouse_down_out(cx.listener(|app, _, w, cx| app.dismiss_palette(w, cx)))
            .child(
                row()
                    .flex_none()
                    .child(title("操作说明").text_size(px(15.)).flex_1())
                    .child(
                        control("close-guide")
                            .aria_label("关闭操作说明")
                            .child(icon(Icon::Close, colors().muted))
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss_palette(w, cx))),
                    ),
            )
            .child(rows)
            .child(
                column()
                    .flex_none()
                    .gap_1()
                    .rounded(px(6.))
                    .p_2()
                    .bg(rgb(colors().card))
                    .child(caption("输入文字时，工作台的单键命令暂停。"))
                    .child(
                        control("all-shortcuts")
                            .h(px(24.))
                            .px_0()
                            .justify_start()
                            .text_color(rgb(colors().accent))
                            .child("查看全部快捷键")
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.dismiss_palette(w, cx);
                                app.open_shortcuts(w, cx);
                            })),
                    ),
            );
        crate::components::dialog_overlay(panel)
    }

    pub(super) fn command_panel(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let p = self.palette.as_ref().unwrap();
        if p.panel == Panel::Guide {
            return self.guide_dialog(p, height, cx);
        }
        let small = width < 570.;
        let mut sections = row().gap_1().flex_none();
        for (page, label) in [
            (Panel::Actions, "命令"),
            (Panel::Log, "历史"),
            (Panel::Guide, "指南"),
        ] {
            let mut tab = control(label).child(label);
            if page == p.panel {
                tab = tab.bg(rgb(colors().select)).text_color(rgb(colors().info));
            } else {
                tab = tab.on_click(cx.listener(move |app, _, w, cx| app.open_panel(page, w, cx)));
            }
            sections = sections.child(tab);
        }
        let context = if p.panel == Panel::Log {
            format!("{} · 本窗口", self.shown.scope_label())
        } else if self.nav.multi {
            format!("已选 {} 项", self.nav.marked.len())
        } else if self.page == Page::Board {
            self.shown.focus_title().unwrap_or_default().to_owned()
        } else if self.page == Page::Scopes && self.room.is_journal() {
            self.selected()
                .filter(|row| self.panels.journal_work == Some(row.item.id))
                .map(|row| format!("#{:.8}  ·  {}", row.item.id.to_string(), row.item.title))
                .unwrap_or_else(|| "请先在手账中选择工作".into())
        } else {
            self.shown.scope_label().to_string()
        };
        let header = row()
            .flex_none()
            .h(px(40.))
            .child(sections)
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(colors().muted))
                    .child(context),
            )
            .child(
                control("close-panel")
                    .child(icon(Icon::Close, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| app.dismiss_palette(w, cx))),
            );
        let mut card = dialog(width)
            .p(px(if small { 10. } else { 16. }))
            .gap_2()
            .child(header);
        let mut rows: Vec<(Icon, String, String, String, bool)> = Vec::new();
        let commands = if p.panel == Panel::Actions {
            matches(&p.query)
        } else {
            Vec::new()
        };
        let mut hint = "↑ ↓  选择        Enter  执行        Esc  关闭";
        match p.panel {
            Panel::Actions => {
                card = card.child(
                    Input::new(&self.command_input)
                        .aria_label("搜索命令")
                        .bg(rgb(colors().field))
                        .w_full(),
                );
                for t in &commands {
                    let (_, shortcut, aliases, kind) = t.info();
                    let on = self.enabled(*t);
                    rows.push((
                        kind,
                        t.label(&self.shown),
                        if on { shortcut } else { "不可用" }.to_string(),
                        aliases
                            .split_whitespace()
                            .next()
                            .unwrap_or_default()
                            .to_string(),
                        on,
                    ));
                }
                if !p.query.is_empty()
                    && let Some(t) = commands.get(p.selected)
                {
                    hint = match t {
                        Task::Date => "date +2d    /    date 2026-12-18",
                        Task::Schedule => "plan tomorrow    /    plan +2d",
                        Task::Add => "add 工作标题     ·     回车进入编辑",
                        Task::Rename => "rename 新标题     ·     回车进入编辑",
                        _ => hint,
                    }
                }
            }
            Panel::Log => {
                let history = self.shown.history();
                hint = history_hint(&self.shown, history.get(p.selected));
                if !history.is_empty() {
                    let mut actions = row().flex_none().gap_2();
                    for t in [Task::Undo, Task::Redo] {
                        let mut b = self
                            .tool(t, cx)
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .bg(rgb(colors().card))
                            .child(div().truncate().child(t.label(&self.shown)));
                        if !self.enabled(t) {
                            b = b.text_color(rgb(colors().muted));
                        }
                        actions = actions.child(b);
                    }
                    card = card.child(actions);
                }
                for e in history {
                    rows.push((
                        if e.plan.is_some() {
                            Icon::Plan
                        } else {
                            Icon::Edit
                        },
                        e.label,
                        if e.undone { "已撤销" } else { "已提交" }.into(),
                        format!("#{}", e.seq),
                        true,
                    ));
                }
            }
            Panel::Guide => unreachable!("the read-only guide has its own dialog"),
        }
        let panel = p.panel;
        let empty = rows.is_empty();
        let selected = p.selected;
        let row_h = 44.;
        let list_height = (height - 215.)
            .max(row_h)
            .min(440.)
            .min(row_h * rows.len() as f32);
        if empty {
            card = card.child(
                column()
                    .h(px(120.))
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(if panel == Panel::Log {
                        "这里还没有已提交的操作"
                    } else {
                        "没有找到这条命令"
                    })
                    .child(caption(if panel == Panel::Log {
                        "只记录本窗口、当前范围的可撤销操作。"
                    } else {
                        "试试 week、date +2d 或 add 工作标题"
                    })),
            );
        } else {
            let list = uniform_list(
                "command-results",
                rows.len(),
                cx.processor(move |_, range: std::ops::Range<usize>, _, cx| {
                    range
                        .map(|i| {
                            let (kind, label, shortcut, alias, on) = &rows[i];
                            let active = i == selected;
                            let mut line = row()
                                .id(ElementId::named_usize("choice", i))
                                .h(px(row_h))
                                .w_full()
                                .px_3()
                                .rounded_md()
                                .when(active, |b| b.bg(rgb(colors().select)))
                                .text_color(rgb(if *on { colors().text } else { colors().muted }));
                            let t = commands.get(i).copied();
                            line = line
                                .child(icon(
                                    *kind,
                                    if active {
                                        colors().accent
                                    } else {
                                        colors().muted
                                    },
                                ))
                                .cursor_pointer()
                                .hover(|s| s.bg(rgb(colors().hover)))
                                .on_click(cx.listener(move |app, _, w, cx| {
                                    if panel == Panel::Log {
                                        app.locate(i, w, cx);
                                    } else if let Some(t) = t {
                                        if let Some(p) = &mut app.palette
                                            && matches!(
                                                t,
                                                Task::Done
                                                    | Task::Unschedule
                                                    | Task::Undo
                                                    | Task::Redo
                                            )
                                            && parts(&p.query).1.is_empty()
                                        {
                                            p.query.clear();
                                        }
                                        app.perform(t, w, cx);
                                    }
                                }));
                            line = line.child(div().flex_1().truncate().child(label.clone()));
                            if !small {
                                line = line.child(
                                    mono(alias.clone())
                                        .text_color(rgb(colors().muted))
                                        .w(px(100.))
                                        .truncate(),
                                );
                            }
                            let binding = if panel == Panel::Log {
                                caption(shortcut.clone()).text_color(rgb(
                                    if shortcut == "已撤销" {
                                        colors().amber
                                    } else {
                                        colors().positive
                                    },
                                ))
                            } else {
                                key(shortcut)
                            };
                            line.child(
                                row()
                                    .flex_none()
                                    .justify_end()
                                    .w(px(if small { 112. } else { 132. }))
                                    .child(binding),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&p.scroll)
            .h(px(list_height))
            .w_full();
            card = card.child(list);
        }
        card = card.child(
            row()
                .flex_none()
                .border_t_1()
                .border_color(rgb(colors().rule))
                .pt_2()
                .child(
                    caption(if empty {
                        "Esc 关闭"
                    } else {
                        p.warning.as_deref().unwrap_or(hint)
                    })
                    .text_color(rgb(if !empty && p.warning.is_some() {
                        colors().amber
                    } else {
                        colors().muted
                    }))
                    .truncate(),
                ),
        );
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .justify_center()
            .pt(px(((height - 530.) * 0.32).max(10.)))
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-modal")
                    .bg(gpui_kit::rgba(colors().scrim))
                    .on_click(cx.listener(|app, _, w, cx| app.dismiss_palette(w, cx))),
            )
            .child(div().flex().flex_col().child(card.occlude()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_never_advertises_navigation_without_a_visible_destination() {
        let mut desk = crate::desk::tests::desk();
        let entry = HistoryEntry {
            label: "已改名".into(),
            seq: 1,
            undone: false,
            item: Some(Id::from_u128(1)),
            plan: None,
        };
        assert_eq!(history_hint(&desk, None), "Esc 关闭");
        assert!(!history_hint(&desk, Some(&entry)).contains("Enter"));
        Arc::make_mut(&mut desk.view).rows = graph::tests::fixture(1, &[]);
        assert!(history_hint(&desk, Some(&entry)).contains("Enter 定位工作"));
        desk.confirm = true;
        assert!(!history_hint(&desk, Some(&entry)).contains("Enter"));
    }

    #[test]
    fn exact_aliases_win_and_unknown_text_never_runs_a_shell() {
        assert_eq!(matches("plan tomorrow"), vec![Task::Schedule]);
        assert!(matches("workflow").is_empty());
        assert!(matches("a not-a-command").is_empty());
        assert_eq!(matches(":plan +2d")[0], Task::Schedule);
        assert_eq!(matches("plans")[0], Task::Plans);
        assert_eq!(matches("week")[0], Task::Week);
        assert_eq!(parts(":add 下一项 Work"), ("add", "下一项 Work"));
        assert!(matches("/ask").is_empty());
    }
    #[test]
    fn journal_commands_need_the_inspected_work_and_direct_row_buttons_keep_their_target() {
        let board = Some(Id::from_u128(10));
        let journal = Some(Id::from_u128(11));
        assert!(!journal_target_matches(true, None, board));
        assert!(!journal_target_matches(true, journal, board));
        assert!(!journal_target_matches(true, None, None));
        assert!(journal_target_matches(true, journal, journal));
        // A checkmark or date button explicitly selects a work without
        // requiring the inspector to be open on that row.
        assert!(journal_target_matches(false, None, journal));
        assert!(journal_target_matches(false, board, journal));
    }

    #[test]
    fn distinguish_today_from_the_selection_anchor() {
        let base = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let today = base.pred_opt().unwrap();
        assert_eq!(resolve_day("+1d", base, today), base.succ_opt());
        assert_eq!(resolve_day("tomorrow", base, today), Some(base));
        assert!(resolve_day("2027-02-29", base, today).is_none());
        assert!(resolve_day("+9223372036854775807d", base, today).is_none());
    }
}
