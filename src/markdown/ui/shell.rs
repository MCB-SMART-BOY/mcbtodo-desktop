//! One rail for Markdown navigation. Only the page's own commands live in the paper.
use super::*;
use gpui_kit::Stateful;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;

pub(super) const REVIEW_TIMER: &str = "专注计时待复核，请先运行 mcb timer status 核对记录。";

use pane::Role;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum List {
    Pending,
    Inbox,
}

// One allocation for the actual page, including hit tests and drag targets.
// Overlays never consume space in the underlying page.
pub(super) struct Layout {
    pub rail: f32,
    pub list: Option<List>,
    pub list_width: f32,
    pub dock: bool,
    pub details: bool,
    pub right: f32,
    pub body: f32,
}

impl Layout {
    fn fit(width: f32, folded: bool, visit: Visit, panes: &Inspectors) -> Self {
        let rail = if folded || width <= 620. {
            0.
        } else {
            rail_width(width, false)
        };
        let paper = (width - rail - trailing_gutter(width) - 2.).max(0.);
        let list = match visit.location {
            Location::Day(_) if visit.view != calendar::View::Day => Some(List::Pending),
            Location::Inbox(_) => Some(List::Inbox),
            _ => None,
        }
        .filter(|_| paper >= 650.);
        let list_width = if list.is_some() && panes.list_visible(visit) {
            pane::list_width(width)
        } else {
            0.
        };
        let dock = paper - list_width >= detail_width(width) + time_grid::WEEK_MIN;
        let details = panes.visible(visit, dock);
        let right = if dock {
            detail_width(width)
        } else if width <= 620. {
            paper
        } else {
            paper.min(330.)
        };
        let body = paper - list_width - if details && dock { right } else { 0. };
        Self {
            rail,
            list,
            list_width,
            dock,
            details,
            right,
            body,
        }
    }
}

struct Destination {
    key: &'static str,
    icon: Icon,
    label: &'static str,
    shortcut: &'static str,
    active: bool,
    enabled: bool,
    action: Box<dyn Action>,
}

impl WorkspaceApp {
    pub(super) fn layout(&self) -> Layout {
        Layout::fit(
            self.viewport.width.into(),
            self.rail_folded,
            self.visit(),
            &self.inspectors,
        )
    }

    pub(super) fn toggle_rail(&mut self, cx: &mut Context<Self>) {
        if self.viewport.width <= px(620.) {
            self.rail_open = !self.rail_open;
            if self.rail_open {
                let entries = self.destinations();
                self.rail_cursor = entries.iter().position(|d| d.active).unwrap_or_default();
                self.reveal_rail(&entries);
            }
        } else {
            self.rail_folded = !self.rail_folded;
        }
        self.reveal();
        cx.notify();
    }

    pub(super) fn app_toggle(&self, role: Role, open: bool) -> Stateful<Div> {
        let (id, show, hide, action): (_, _, _, Box<dyn Action>) = match role {
            Role::Global => (
                "fold-markdown-rail",
                "打开导航   Ctrl Alt B",
                "收起导航   Ctrl Alt B",
                Box::new(ToggleRail),
            ),
            Role::List => (
                "toggle-list",
                "打开列表   Ctrl Shift B",
                "收起列表   Ctrl Shift B",
                Box::new(ToggleList),
            ),
            Role::Inspect => (
                "toggle-markdown-inspector",
                "打开详情   F4",
                "收起详情   F4",
                Box::new(ToggleDetails),
            ),
        };
        pane::toggle(id, role, open, if open { hide } else { show }).on_click(move |_, w, cx| {
            cx.stop_propagation();
            w.dispatch_action(action.boxed_clone(), cx);
        })
    }

    /// The outer toggle belongs at the leading edge, even when only the
    /// second column is showing. Do not add a second strip below page actions.
    pub(super) fn leading_toggle(&self, footer: Div) -> Div {
        footer.when(self.layout().rail == 0. && !self.rail_open, |f| {
            f.child(self.app_toggle(Role::Global, false))
        })
    }

    pub(super) fn has_pending_tray(&self) -> bool {
        matches!(self.location, Location::Day(_))
            && self.calendar.view != calendar::View::Day
            && self.layout().list.is_none()
            && !self.schedule.pending.is_empty()
    }

    pub(super) fn page_footer(&self, content: Div) -> Div {
        let l = self.layout();
        pane::footer()
            .when(l.list_width == 0., |f| {
                self.leading_toggle(f)
                    .when(l.list.is_some() || self.has_pending_tray(), |f| {
                        f.child(
                            self.app_toggle(Role::List, self.inspectors.list_visible(self.visit())),
                        )
                    })
            })
            .child(content.flex_1().min_w_0())
            .when(
                !l.details && !matches!(self.location, Location::Board(..)),
                |f| f.child(self.app_toggle(Role::Inspect, false)),
            )
    }

    pub(super) fn app_bar(&self) -> Div {
        let c = colors();
        let p = self.palette;
        let (status, tint) = if self.load_error.is_some()
            || self.timer_error.is_some()
            || (matches!(self.location, Location::Board(..)) && self.board.error.is_some())
        {
            ("连接异常", p.error)
        } else if self.pending {
            ("刷新中", p.warning)
        } else if self.watch.is_none_or(|s| !s.watching) {
            ("手动刷新", p.warning)
        } else {
            ("已连接", p.success)
        };
        let (x, size) = self.search_geometry();
        // Keep both history controls operable even beside the 64% search field.
        let compact = x < px(118.);
        // Reserve the whole mode name before giving extra space to the
        // brand. An ellipsis after “Markdow” hides the important distinction.
        let show_mode = x >= px(339.);
        let home_width = if compact {
            px(26.)
        } else if show_mode {
            (x - px(226.)).min(px(204.))
        } else {
            (x - px(95.)).clamp(px(34.), px(204.))
        };
        let home = control("home")
            .px(px(if compact { 0. } else { 5. }))
            .justify_start()
            .child(brand(home_width >= px(113.)))
            .aria_label("返回 Markdown 日程")
            .on_click(|_, w, cx| w.dispatch_action(Agenda.boxed_clone(), cx));
        let mut left = row()
            .gap(px(if compact { 1. } else { 4. }))
            .min_w_0()
            .flex_1()
            .when(x >= px(85.), |l| l.child(home.w(home_width)));
        for (id, glyph, label, action, enabled) in [
            (
                "back",
                Icon::Left,
                "后退",
                Back.boxed_clone(),
                !self.history.is_empty(),
            ),
            (
                "forward",
                Icon::Right,
                "前进",
                Forward.boxed_clone(),
                !self.forward.is_empty(),
            ),
        ] {
            let nav = control(id)
                .w(px(if compact { 22. } else { 28. }))
                .px_0()
                .child(icon(glyph, c.subtle))
                .aria_label(label)
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx));
            left = left.child(if enabled {
                nav.on_click(move |_, w, cx| w.dispatch_action(action.boxed_clone(), cx))
            } else {
                nav.opacity(0.35).cursor_default()
            });
        }
        let tip = format!("{status} · 刷新    R");
        row()
            .flex_none()
            .relative()
            .h(px(HEADER_HEIGHT))
            .px(px(if compact { 6. } else { 13. }))
            .gap_1()
            .child(
                left.when(show_mode, |b| {
                    b.child(
                        row()
                            .min_w_0()
                            .gap_1p5()
                            .overflow_hidden()
                            .child(icon(Icon::Scope, c.muted))
                            .child(
                                div()
                                    .min_w_0()
                                    .text_size(px(12.))
                                    .truncate()
                                    .text_color(rgb(c.subtle))
                                    .child("Markdown 独立模式"),
                            ),
                    )
                })
                .max_w(x - px(if compact { 10. } else { 17. })),
            )
            .child(div().flex_1())
            .child(
                control("reload")
                    .px_2()
                    .aria_label(tip.clone())
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(div().size(px(6.)).rounded_full().bg(tint.gpui()))
                    .when(self.viewport.width - x - size >= px(126.), |r| {
                        r.child(status)
                    })
                    .child(icon(Icon::Refresh, c.muted))
                    .on_click(|_, w, cx| w.dispatch_action(Reload.boxed_clone(), cx)),
            )
            .child(
                search_button(
                    "find-markdown",
                    "全局搜索",
                    f32::from(size),
                    f32::from(self.viewport.width),
                )
                .absolute()
                .top(px(7.))
                .left(x)
                .on_click(|_, w, cx| w.dispatch_action(FindMarkdown.boxed_clone(), cx)),
            )
    }

    fn focus_timer(&self, folded: bool) -> Div {
        let Some(status) = &self.timer else {
            return div();
        };
        let elapsed = status.session.as_ref().map_or(0, |s| s.elapsed_seconds);
        let time = format!(
            "{:02}:{:02}:{:02}",
            elapsed / 3600,
            elapsed / 60 % 60,
            elapsed % 60
        );
        let c = colors();
        let (op, color) = match status.state {
            TimerState::Idle => ("开始专注", c.subtle),
            TimerState::Running => ("暂停", c.accent),
            TimerState::Paused => ("继续", c.amber),
            TimerState::NeedsReview => ("待复核", c.amber),
        };
        let needs_review = matches!(status.state, TimerState::NeedsReview);
        let tip = if needs_review {
            format!("本机专注  {time} · {REVIEW_TIMER}")
        } else {
            format!("本机专注  {time}    {op}   Ctrl T")
        };
        let toggle = control("toggle")
            .flex_1()
            .min_w_0()
            .px(px(10.))
            .h(px(if folded { 28. } else { 34. }))
            .child(icon(Icon::Clock, color))
            .aria_label(tip.clone())
            .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
            .when(!folded, |t| {
                t.justify_start()
                    .text_size(px(12.))
                    .child(op)
                    .child(div().flex_1())
                    .child(mono(time).text_size(px(11.)).text_color(rgb(color)))
            })
            .when(needs_review, |t| t.cursor_default())
            .when(!needs_review, |t| {
                t.on_click(|_, w, cx| w.dispatch_action(TimerToggle.boxed_clone(), cx))
            });
        let mut timer = row()
            .gap_0()
            .flex_none()
            .when(folded, |r| r.flex_col().items_stretch())
            .child(toggle.when(folded, |t| t.flex_none()));
        if matches!(status.state, TimerState::Running | TimerState::Paused) {
            timer = timer.child(
                control("stop")
                    .px_2()
                    .aria_label("停止专注")
                    .tooltip(|w, cx| Tooltip::new("停止专注    Ctrl Alt T").build(w, cx))
                    .child(div().size(px(9.)).rounded(px(2.)).bg(rgb(c.subtle)))
                    .on_click(|_, w, cx| w.dispatch_action(TimerStop.boxed_clone(), cx)),
            );
        }
        timer
    }

    fn destinations(&self) -> [Destination; 8] {
        #[cfg(feature = "inbox")]
        let inbox = Icon::Inbox;
        #[cfg(not(feature = "inbox"))]
        let inbox = Icon::Folder;
        let site = |key, icon, label, shortcut, active, action: Box<dyn Action>| Destination {
            key,
            icon,
            label,
            shortcut,
            active,
            action,
            enabled: key != "graph" || self.selected_work().is_some(),
        };
        let loc = self.location;
        [
            site(
                "board",
                Icon::Scope,
                "工作台",
                "W",
                matches!(loc, Location::Board(..)),
                Box::new(Board),
            ),
            site(
                "inbox",
                inbox,
                "收件箱",
                "I",
                matches!(loc, Location::Inbox(_)),
                Box::new(Inbox),
            ),
            site(
                "agenda",
                Icon::Calendar,
                "日程",
                "F7",
                matches!(loc, Location::Day(_)),
                Box::new(Agenda),
            ),
            site(
                "work",
                Icon::List,
                "工作项",
                "F8",
                matches!(loc, Location::Work(_)),
                Box::new(Work),
            ),
            site(
                "graph",
                Icon::Graph,
                "关系图",
                "F9",
                matches!(loc, Location::Graph { .. }),
                Box::new(Graph),
            ),
            site(
                "review",
                Icon::History,
                "继续工作",
                "V",
                matches!(loc, Location::Review(_)),
                Box::new(Review),
            ),
            site("plans", Icon::Plan, "计划", "P", false, Box::new(PlanOpen)),
            site(
                "markdown-reminders",
                Icon::Bell,
                "提醒收件",
                "Ctrl R",
                false,
                Box::new(Reminders),
            ),
        ]
    }

    fn reveal_rail(&self, entries: &[Destination]) {
        // The separator is a scroll child, never a selectable destination.
        let gap = entries[..=self.rail_cursor]
            .iter()
            .any(|d| d.key == "review");
        self.rail_scroll
            .scroll_to_item(self.rail_cursor + usize::from(gap));
    }

    pub(super) fn move_rail(&mut self, forward: bool, boundary: bool, cx: &mut Context<Self>) {
        if !self.rail_open {
            return;
        }
        let entries = self.destinations();
        self.rail_cursor = step_rail(
            entries.each_ref().map(|e| e.enabled),
            self.rail_cursor,
            forward,
            boundary,
        );
        self.reveal_rail(&entries);
        cx.notify();
    }

    pub(super) fn activate_rail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.rail_open {
            return;
        }
        if let Some(item) = self
            .destinations()
            .into_iter()
            .nth(self.rail_cursor)
            .filter(|d| d.enabled)
        {
            self.rail_open = false;
            w.dispatch_action(item.action, cx);
            cx.notify();
        }
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = colors();
        let width = if self.rail_open {
            RAIL_WIDTH
        } else {
            self.layout().rail
        };
        let folded = width < RAIL_LABELS;
        let mut nav = column()
            .px(px(if folded { 5. } else { 10. }))
            .id("markdown-nav")
            .track_scroll(&self.rail_scroll)
            .overflow_y_scroll()
            .gap(px(1.))
            .min_h_0()
            .flex_1();
        for (i, item) in self.destinations().into_iter().enumerate() {
            let Destination {
                key: id,
                icon: glyph,
                label,
                shortcut: key,
                active,
                enabled,
                action,
            } = item;
            if id == "review" {
                nav = nav.child(pane::rule());
            }
            let hint = if enabled {
                format!("{label}    {key}")
            } else {
                "选择工作后可查看关系图".into()
            };
            let plan = id == "plans";
            let drafts = if plan {
                self.board
                    .plans
                    .iter()
                    .filter(|s| s.status == mcbtodo_client::model::planning::PlanStatus::Draft)
                    .count()
            } else {
                0
            };
            let issue = plan && self.board.plans_error.is_some();
            let hint = if plan && let Some(e) = &self.board.plans_error {
                format!("计划读取失败 · {e}    P")
            } else if drafts > 0 {
                format!("计划 · {drafts} 份待审阅    P")
            } else {
                hint
            };
            let b = if folded {
                control(id)
                    .px_0()
                    .w_full()
                    .when(active, |r| r.bg(rgb(c.select)))
                    .child(icon(glyph, if active { c.accent } else { c.muted }))
            } else {
                pane::entry(id, glyph, label, None, active)
                    .when(drafts > 0, |r| r.child(caption(drafts.to_string())))
            };
            let b = b
                .when(issue, |r| {
                    r.child(div().size_2().rounded_full().bg(rgb(c.red)))
                })
                .when(self.rail_open && self.rail_cursor == i, |s| {
                    s.border_1().border_color(rgb(c.focus))
                })
                .aria_label(hint.clone())
                .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx));
            nav = nav.child(if enabled {
                b.on_click(cx.listener(move |app, _, w, cx| {
                    app.rail_open = false;
                    w.dispatch_action(action.boxed_clone(), cx);
                    cx.stop_propagation();
                    cx.notify();
                }))
            } else {
                b.opacity(0.4).cursor_default()
            });
        }
        pane::frame(Role::Global, width)
            .id("markdown-rail")
            .h_full()
            .when(!folded, |r| r.child(pane::header("Markdown")))
            .when(folded, |r| r.pt_2())
            .child(nav.child(div().flex_1()).child(self.focus_timer(folded)))
            .child(
                pane::footer()
                    .when(folded, |f| f.px_0().justify_center())
                    .child(self.app_toggle(Role::Global, true))
                    .when(!folded, |f| {
                        f.child(caption(format!("本机 · {}", self.workspace_zone)).truncate())
                    }),
            )
    }

    pub(super) fn rail_overlay(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .id("rail-overlay")
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .pt(px(HEADER_HEIGHT))
            .pb(px(GUTTER))
            .child(self.sidebar(cx).bg(popup_surface()).shadow(flyout_shadow()))
            .on_click(cx.listener(|app, _, _, cx| {
                app.rail_open = false;
                cx.notify();
            }))
    }

    pub(super) fn page_title(&self, cx: &mut Context<Self>) -> Div {
        let date = || {
            format!(
                "{}  周{}",
                self.day.format("%-m 月 %-d 日"),
                WEEK[self.day.weekday().num_days_from_monday() as usize]
            )
        };
        let text = match self.location {
            Location::Board(..) => date(),
            Location::Day(_) => return self.calendar_bar(cx),
            Location::Review(_) => "继续工作".into(),
            Location::Work(_) => "工作项".into(),
            Location::Inbox(_) => "收件箱".into(),
            Location::Graph { .. } => "关系图".into(),
        };
        let mut bar = pane::bar()
            .gap_1()
            .child(title(text).text_size(px(15.)).min_w_0());
        if matches!(
            self.location,
            Location::Work(_) | Location::Inbox(_) | Location::Review(_)
        ) {
            bar = bar.child(caption(self.len().to_string()).ml_1());
        }
        if matches!(self.location, Location::Work(_)) {
            bar = bar.child(
                caption("包含未排期工作项")
                    .text_size(px(11.))
                    .min_w_0()
                    .truncate()
                    .ml_2(),
            );
        }
        if matches!(self.location, Location::Board(..) | Location::Review(_)) {
            for (id, glyph, tip, action) in [
                ("prev-day", Icon::Left, "前一天", PrevDay.boxed_clone()),
                ("next-day", Icon::Right, "后一天", NextDay.boxed_clone()),
            ] {
                bar = bar.child(
                    control(id)
                        .px_1()
                        .child(icon(glyph, colors().subtle))
                        .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                        .on_click(move |_, w, cx| w.dispatch_action(action.boxed_clone(), cx)),
                );
            }
            bar = bar.child(button("go-today", "今天", Today).px_1p5());
            if matches!(self.location, Location::Review(_)) {
                bar = bar.child(caption(self.day.to_string()).min_w_0().truncate());
            }
        }
        bar.child(div().flex_1()).child(self.page_actions())
    }

    pub(super) fn page_actions(&self) -> Div {
        let room = self.layout().body > 550.;
        row()
            .flex_none()
            .gap_1()
            .child(
                control("capture")
                    .px_2()
                    .child(icon(Icon::Edit, colors().subtle))
                    .when(room, |b| b.child("收集"))
                    .tooltip(|w, cx| Tooltip::new("收集    C").build(w, cx))
                    .on_click(|_, w, cx| w.dispatch_action(Capture.boxed_clone(), cx)),
            )
            .child(
                primary(clickable("add"))
                    .child(icon(Icon::Plus, colors().inverse))
                    .when(room, |b| b.w(px(99.)).child("新建工作"))
                    .tooltip(|w, cx| Tooltip::new("新建工作    A").build(w, cx))
                    .on_click(|_, w, cx| w.dispatch_action(Add.boxed_clone(), cx)),
            )
    }
}

fn step_rail<const N: usize>(
    enabled: [bool; N],
    current: usize,
    forward: bool,
    boundary: bool,
) -> usize {
    let start = if boundary {
        if forward { N - 1 } else { 0 }
    } else {
        current
    };
    (1..=N)
        .map(|offset| {
            if forward {
                (start + offset) % N
            } else {
                (start + N - offset) % N
            }
        })
        .find(|&i| enabled[i])
        .unwrap_or(current)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn week() -> Visit {
        Visit {
            day: NaiveDate::from_ymd_opt(2026, 12, 28).unwrap(),
            location: Location::Day(None),
            view: calendar::View::Week,
        }
    }

    #[test]
    fn folding_frees_the_actual_width_and_preserves_other_views() {
        let mut panes = Inspectors::default();
        for width in [1360., 1440.] {
            let wide = Layout::fit(width, false, week(), &panes);
            assert!(wide.details && wide.dock && wide.body >= time_grid::WEEK_MIN);
            assert_eq!(
                wide.rail + wide.list_width + wide.body + wide.right,
                width - 9.
            );
        }
        let month = Visit {
            view: calendar::View::Month,
            ..week()
        };
        let inbox = Visit {
            location: Location::Inbox(None),
            ..week()
        };
        panes.toggle_list(week());
        panes.set(week(), true, false);
        let closed = Layout::fit(1440., true, week(), &panes);
        assert_eq!(
            (closed.rail, closed.list_width, closed.body),
            (0., 0., 1431.)
        );
        for other in [month, inbox] {
            let l = Layout::fit(1440., false, other, &panes);
            assert!(l.details);
            assert_eq!(
                (l.rail, l.list_width, l.body, l.right),
                (224., 254., 675., 278.)
            );
        }
        panes.toggle_list(week());
        assert!(!Layout::fit(1440., false, week(), &panes).details);
    }

    #[test]
    fn narrow_inspector_overlays_the_grid_instead_of_moving_drag_targets() {
        let mut panes = Inspectors::default();
        let small = Layout::fit(780., false, week(), &panes);
        assert!(small.rail > 0. && small.rail < RAIL_LABELS);
        assert!(small.body < time_grid::WEEK_MIN && !small.details);
        assert_eq!(Layout::fit(780., true, week(), &panes).rail, 0.);
        panes.set(week(), false, true);
        let over = Layout::fit(780., false, week(), &panes);
        assert!(over.details && !over.dock);
        assert_eq!(over.body, small.body);
        panes.toggle_list(week());
        assert!(Layout::fit(780., false, week(), &panes).body >= time_grid::WEEK_MIN);
        let phone = Layout::fit(390., false, week(), &panes);
        assert_eq!((phone.rail, phone.list, phone.body), (0., None, 384.));
        assert_eq!(phone.right, phone.body);
    }

    #[test]
    fn keyboard_skips_disabled_graph_and_wraps() {
        let entries = [true, true, true, true, false, true, true, true];
        assert_eq!(step_rail(entries, 3, true, false), 5);
        assert_eq!(step_rail(entries, 5, false, false), 3);
        assert_eq!(step_rail(entries, 7, true, false), 0);
        assert_eq!(step_rail(entries, 3, false, true), 7);
        assert_eq!(step_rail(entries, 3, true, true), 0);
    }
}
