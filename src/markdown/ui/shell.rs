//! One rail for Markdown navigation. Only the page's own commands live in the paper.
use super::*;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Pixels, Stateful};

pub(super) use crate::components::{DETAIL_WIDTH as INSPECTOR, GUTTER};
pub(super) fn paper_bar() -> Div {
    row()
        .flex_none()
        .h(px(PAGE_BAR))
        .px(px(16.))
        .border_b_1()
        .border_color(rgb(colors().border))
}

impl WorkspaceApp {
    fn rail_width(&self) -> Pixels {
        px(rail_width(f32::from(self.viewport.width), self.rail_folded))
    }

    pub(super) fn content_width(&self) -> Pixels {
        self.viewport.width - self.rail_width() - px(GUTTER + 2.)
    }

    pub(super) fn app_bar(&self, cx: &mut Context<Self>) -> Div {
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
        let home_width = (x - px(95.)).clamp(px(34.), px(204.));
        let home = control("home")
            .px(px(5.))
            .justify_start()
            .child(brand(home_width >= px(113.)))
            .aria_label("返回 Markdown 日程")
            .on_click(|_, w, cx| w.dispatch_action(Agenda.boxed_clone(), cx));
        let mut left = row().gap_1().min_w_0().flex_1().child(home.w(home_width));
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
                .px_1p5()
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
            .px(px(13.))
            .gap_1()
            .child(
                left.when(x > home_width + px(144.), |b| {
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
                .max_w(x - px(22.)),
            )
            .child(div().flex_1())
            .child(
                control("reload")
                    .px_2()
                    .aria_label(tip.clone())
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(div().size(px(6.)).rounded_full().bg(tint.gpui()))
                    .child(status)
                    .child(icon(Icon::Refresh, c.muted))
                    .on_click(|_, w, cx| w.dispatch_action(Reload.boxed_clone(), cx)),
            )
            .child(
                search_button("find-markdown", "搜索工作项或编号", f32::from(size))
                    .absolute()
                    .top(px(7.))
                    .left(x)
                    .on_click(cx.listener(|app, _, w, cx| app.start_search(w, cx))),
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
        let tip = format!("本机专注  {time}    {op}   Ctrl T");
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
            .when(!matches!(status.state, TimerState::NeedsReview), |t| {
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
                    .tooltip(|w, cx| Tooltip::new("停止专注    Ctrl Shift T").build(w, cx))
                    .child(div().size(px(9.)).rounded(px(2.)).bg(rgb(c.subtle)))
                    .on_click(|_, w, cx| w.dispatch_action(TimerStop.boxed_clone(), cx)),
            );
        }
        timer
    }

    pub(super) fn sidebar(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let c = colors();
        let width = if self.rail_open {
            px(RAIL_WIDTH)
        } else {
            self.rail_width()
        };
        let folded = width == px(ICON_RAIL_WIDTH);
        #[cfg(feature = "inbox")]
        let inbox = Icon::Inbox;
        #[cfg(not(feature = "inbox"))]
        let inbox = Icon::Folder;
        let entry = |id,
                     glyph,
                     label: &'static str,
                     key: &'static str,
                     active,
                     enabled,
                     action: Box<dyn Action>| {
            let ink = if active { c.text } else { c.subtle };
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
            let b = control(id)
                .w_full()
                .h(px(if folded { 28. } else { 33. }))
                .px(px(10.))
                .gap(px(10.))
                .text_size(px(13.))
                .text_color(rgb(ink))
                .when(active, |t| {
                    t.bg(rgb(c.select)).font_weight(FontWeight::MEDIUM)
                })
                .child(icon(glyph, if issue { c.red } else { ink }))
                .when(!folded, |b| {
                    b.justify_start()
                        .child(label)
                        .when(drafts > 0, |b| {
                            b.child(caption(drafts.to_string()).text_size(px(11.)))
                        })
                        .child(div().flex_1())
                        .child(caption(key).text_size(px(11.)))
                })
                .aria_label(hint.clone())
                .tooltip(move |w, cx| Tooltip::new(hint.clone()).build(w, cx));
            if enabled {
                b.on_click(move |_, w, cx| w.dispatch_action(action.boxed_clone(), cx))
            } else {
                b.opacity(0.4).cursor_default()
            }
        };
        let loc = self.location;
        let nav = column()
            .flex_none()
            .gap(px(1.))
            .child(entry(
                "board",
                Icon::Scope,
                "工作台",
                "W",
                matches!(loc, Location::Board(..)),
                true,
                Box::new(Board),
            ))
            .child(entry(
                "inbox",
                inbox,
                "收件箱",
                "I",
                matches!(loc, Location::Inbox(_)),
                true,
                Box::new(Inbox),
            ))
            .child(entry(
                "agenda",
                Icon::Calendar,
                "日程",
                "F7",
                matches!(loc, Location::Day(_)),
                true,
                Box::new(Agenda),
            ))
            .child(entry(
                "work",
                Icon::List,
                "工作项",
                "F8",
                matches!(loc, Location::Work(_)),
                true,
                Box::new(Work),
            ))
            .child(entry(
                "graph",
                Icon::Graph,
                "关系图",
                "F9",
                matches!(loc, Location::Graph { .. }),
                self.selected_work().is_some(),
                Box::new(Graph),
            ));
        let bottom = column()
            .flex_none()
            .gap(px(1.))
            .border_t_1()
            .border_color(rgb(c.border))
            .pt(px(if folded { 4. } else { 9. }))
            .child(entry(
                "review",
                Icon::History,
                "继续工作",
                "V",
                matches!(loc, Location::Review(_)),
                true,
                Box::new(Review),
            ))
            .child(entry(
                "plans",
                Icon::Plan,
                "计划",
                "P",
                false,
                true,
                Box::new(PlanOpen),
            ))
            .child(entry(
                "markdown-reminders",
                Icon::Bell,
                "提醒收件",
                "Ctrl R",
                false,
                true,
                Box::new(Reminders),
            ));
        let bottom = bottom.child(self.focus_timer(folded));
        let profile = row()
            .flex_none()
            .mt(px(if folded { 2. } else { 7. }))
            .h(px(if folded { 46. } else { 54. }))
            .gap_1()
            .border_t_1()
            .border_color(rgb(c.border))
            .when(!folded, |r| {
                r.px(px(7.))
                    .gap_2()
                    .child(
                        row()
                            .justify_center()
                            .flex_none()
                            .size(px(28.))
                            .rounded_full()
                            .bg(rgb(c.select))
                            .child(icon(Icon::Book, c.subtle)),
                    )
                    .child(
                        column()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("Markdown"),
                            )
                            .child(
                                caption(format!("本机 · {}", self.workspace_zone))
                                    .truncate()
                                    .text_size(px(11.)),
                            ),
                    )
            })
            .when(folded, |r| r.justify_center())
            .child(
                control("fold-markdown-rail")
                    .px_1p5()
                    .size(px(28.))
                    .child(icon(Icon::Sidebar, c.muted))
                    .tooltip(move |w, cx| {
                        Tooltip::new(if folded {
                            "展开侧栏"
                        } else {
                            "收起侧栏"
                        })
                        .build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        cx.stop_propagation();
                        if app.viewport.width < px(RAIL_DOCK) {
                            app.rail_open = !app.rail_open;
                        } else {
                            app.rail_folded = !app.rail_folded;
                        }
                        app.reveal();
                        cx.notify();
                    })),
            );
        column()
            .id("markdown-rail")
            .w(width)
            .flex_none()
            .h_full()
            .px(px(if folded { 5. } else { 10. }))
            .pt(px(8.))
            .child(
                column()
                    .id("markdown-nav")
                    .overflow_y_scroll()
                    .min_h_0()
                    .flex_1()
                    .child(nav)
                    .child(div().flex_1())
                    .child(bottom),
            )
            .child(profile)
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
            .child(
                self.sidebar(cx)
                    .bg(frosted_surface())
                    .shadow(flyout_shadow()),
            )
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
        let mut bar = paper_bar()
            .gap_1()
            .child(title(text).text_size(px(15.)).min_w_0());
        if matches!(
            self.location,
            Location::Work(_) | Location::Inbox(_) | Location::Review(_)
        ) {
            bar = bar.child(caption(self.len().to_string()).ml_1());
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
        let width = self.content_width()
            - if self.inspector_visible() && self.can_dock() {
                px(INSPECTOR)
            } else {
                px(0.)
            };
        let room = width > px(550.);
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
                    .h(px(34.))
                    .child(icon(Icon::Plus, colors().inverse))
                    .when(room, |b| b.child("新建工作"))
                    .tooltip(|w, cx| Tooltip::new("新建工作    A").build(w, cx))
                    .on_click(|_, w, cx| w.dispatch_action(Add.boxed_clone(), cx)),
            )
    }
}
