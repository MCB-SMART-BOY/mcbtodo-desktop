//! The buttons dispatch the same workbench actions as their key bindings.
mod agenda;
mod board;
pub(super) mod calendar;
mod editor;
mod graph;
mod plans;
mod reminders;
pub(super) mod search;
mod shell;
use gpui_kit::prelude::FluentBuilder as _;

use super::edit::Form;
use super::*;
use crate::components::*;
use crate::icons::{Icon, icon};
use gpui_kit::base::{Scrollbar, ScrollbarMode};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::{
    Action, AnyElement, Div, ElementId, FontWeight, InteractiveElement, IntoElement,
    ParentElement as _, Render, Rgba, StatefulInteractiveElement, Styled as _, div, px, rgb,
    uniform_list,
};
use mcbtodo_client::model::{CalendarKind, Occurrence, WorkSummary, WorkUnitStatus, time::Span};

fn button(key: &'static str, label: &'static str, action: impl Action) -> gpui_kit::Stateful<Div> {
    control(key)
        .px_3()
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        .child(label)
}
fn primary_action(
    key: &'static str,
    label: &'static str,
    action: impl Action,
) -> gpui_kit::Stateful<Div> {
    primary(clickable(key))
        .on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
        .child(label)
}

fn abbreviated(id: Id) -> String {
    format!("…{}", &id.simple().to_string()[24..])
}
fn time_text(row: &CalendarItem, zone: Tz) -> String {
    match row.occurrence {
        Occurrence::Span(Span::DateTimeSpan(span)) => {
            let start = span.start().with_timezone(&zone);
            let end = span.end().with_timezone(&zone);
            let date = if start.date_naive() == end.date_naive() {
                "%H:%M"
            } else {
                "%m-%d %H:%M"
            };
            format!("{}–{}", start.format(date), end.format(date))
        }
        Occurrence::Span(Span::DateSpan(span)) if span.start() == span.through() => "全天".into(),
        Occurrence::Span(Span::DateSpan(span)) => format!(
            "{}–{}",
            span.start().format("%m-%d"),
            span.through().format("%m-%d")
        ),
        Occurrence::Deadline(d) => d
            .datetime(zone)
            .map_or("当日".into(), |t| t.format("%H:%M").to_string()),
    }
}

impl WorkspaceApp {
    fn muted(&self, label: impl Into<String>) -> Div {
        div()
            .text_color(self.palette.muted.gpui())
            .text_size(px(13.))
            .truncate()
            .child(label.into())
    }
    fn kind(&self, kind: CalendarKind) -> (&'static str, Rgba) {
        let p = self.palette;
        match kind {
            CalendarKind::Event => ("日历事件", p.event.gpui()),
            CalendarKind::TaskOccurrence => ("周期任务", p.task.gpui()),
            CalendarKind::TimeBlock => ("时间块", p.block.gpui()),
            CalendarKind::Deadline => ("截止", p.warning.gpui()),
            CalendarKind::ActivePeriod => ("活动周期", p.accent.gpui()),
        }
    }
    fn status(&self, item: &WorkSummary) -> (&'static str, Rgba) {
        self.state_label(item.status, item.blocked)
    }
    fn state_label(&self, status: WorkUnitStatus, blocked: bool) -> (&'static str, Rgba) {
        let p = self.palette;
        match status {
            WorkUnitStatus::Completed => ("已完成", p.success.gpui()),
            WorkUnitStatus::Cancelled => ("已取消", p.muted.gpui()),
            WorkUnitStatus::WaitingReview => ("待评审", p.task.gpui()),
            WorkUnitStatus::InProgress => ("进行中", p.accent.gpui()),
            WorkUnitStatus::Todo if blocked => ("待办", p.muted.gpui()),
            WorkUnitStatus::Todo => ("可开始", p.success.gpui()),
        }
    }
    fn summary(&self, d: &DependencyDetails) -> Div {
        let (status, color) = self.status(&d.item);
        let status = if d.item.status == WorkUnitStatus::Todo {
            "待处理"
        } else {
            status
        };
        let (hint, label, action) = if matches!(
            d.item.status,
            WorkUnitStatus::Completed | WorkUnitStatus::Cancelled
        ) {
            ("重新打开工作项   O", "重开", Reopen.boxed_clone())
        } else if d.item.blocked {
            (
                "查看未完成的前置工作   gd",
                "看前置",
                Prerequisite.boxed_clone(),
            )
        } else {
            ("核对并标记完成   X", "标为完成", Done.boxed_clone())
        };
        let field = |name: &'static str| {
            row()
                .min_h(px(32.))
                .flex_none()
                .text_size(px(12.))
                .child(caption(name).w(px(65.)).flex_none())
        };
        let uuid = d.item.id.to_string();
        let mut col = column()
            .flex_none()
            .child(
                mono(abbreviated(d.item.id))
                    .id("work-number")
                    .text_size(px(11.))
                    .text_color(rgb(colors().muted))
                    .mb_2()
                    .tooltip(move |w, cx| Tooltip::new(uuid.clone()).build(w, cx)),
            )
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(18.))
                    .line_height(px(26.))
                    .mb_3()
                    .child(d.item.title.clone()),
            )
            .child(
                field("工作状态")
                    .child(agenda::progress_mark(Some(d.item.status), d.item.blocked))
                    .child(div().flex_1().text_color(color).child(status))
                    .child(
                        control("work-status")
                            .px_1()
                            .text_size(px(12.))
                            .aria_label(hint)
                            .tooltip(move |w, cx| Tooltip::new(hint).build(w, cx))
                            .child(caption(label).text_color(rgb(colors().accent)))
                            .on_click(move |_, w, cx| w.dispatch_action(action.boxed_clone(), cx)),
                    ),
            );
        if d.item.blocked {
            col = col.child(
                field("受阻").child(
                    div()
                        .text_color(self.palette.warning.gpui())
                        .child(format!("等待 {} 项前置", d.blockers())),
                ),
            );
        }
        let deadline = d
            .item
            .deadline
            .and_then(|deadline| {
                let day = deadline.local_date(self.timezone)?;
                Some(format!(
                    "{} {}",
                    day,
                    deadline
                        .datetime(self.timezone)
                        .map_or(String::new(), |t| t.format("%H:%M").to_string())
                ))
            })
            .unwrap_or_else(|| "未设置".into());
        col.child(
            field("截止").child(
                control("work-due")
                    .px_0()
                    .text_size(px(12.))
                    .aria_label("修改截止日期 D")
                    .child(deadline)
                    .child(icon(Icon::Edit, colors().muted))
                    .on_click(|_, w, cx| w.dispatch_action(Due.boxed_clone(), cx)),
            ),
        )
    }

    // Only the free space changes on resize. The same inspector and commands
    // are used when docked or opened over a narrow list.
    fn inspector_width(&self) -> f32 {
        detail_width(f32::from(self.viewport.width))
    }

    fn can_dock(&self) -> bool {
        match self.location {
            Location::Board(..) => false,
            Location::Graph { .. } => {
                self.content_width() >= px(graph_paper::RING_MIN_W + self.inspector_width())
            }
            Location::Day(_) if self.calendar.view != calendar::View::Day => {
                self.content_width() >= px(time_grid::WEEK_MIN + self.inspector_width())
            }
            _ => self.content_width() >= px(660.),
        }
    }

    fn inspector_visible(&self) -> bool {
        self.inspectors.visible(self.visit(), self.can_dock())
    }

    fn set_inspector(&mut self, open: bool) {
        self.inspectors.set(self.visit(), self.can_dock(), open);
    }

    fn pane_button(&self) -> gpui_kit::Stateful<Div> {
        let tip = if self.inspector_visible() {
            "收起详情栏    F4"
        } else {
            "展开详情栏    F4"
        };
        control("toggle-markdown-inspector")
            .px_1p5()
            .aria_label(tip)
            .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
            .child(icon(Icon::Pane, colors().muted))
            .on_click(|_, w, cx| w.dispatch_action(ToggleDetails.boxed_clone(), cx))
    }

    fn inspector(&self, cx: &mut Context<Self>) -> Div {
        let p = self.palette;
        let label = if matches!(self.location, Location::Inbox(_)) {
            "收件箱详情"
        } else if matches!(self.location, Location::Day(_)) && self.selected_work().is_none() {
            "日程详情"
        } else {
            "工作详情"
        };
        let mut pane = column()
            .id("inspector")
            .overflow_y_scroll()
            .flex_1()
            .p(px(17.))
            .gap_3();
        if matches!(self.location, Location::Inbox(_)) {
            if let Some(i) = self.index() {
                let row = &self.inbox[i];
                pane = pane
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .line_height(px(26.))
                            .child(row.title.clone()),
                    )
                    .child(self.muted(format!(
                            "收集于 {}",
                            row.captured_at
                                .with_timezone(&self.timezone)
                                .format("%Y-%m-%d %H:%M")
                        )))
                    .child(primary_action("file-item", "转为工作项    Enter", FileItem));
            } else {
                pane = pane.child(self.muted("先收集，想清楚再转为工作项。"));
            }
        } else if let Some(d) = &self.details {
            pane = pane.child(self.summary(d)).child(self.edit_actions(d, cx));
            if !matches!(self.location, Location::Day(_)) && !d.blocks.is_empty() {
                let id = d.item.id;
                pane = pane.child(
                    control("locate-block")
                        .justify_start()
                        .px_0()
                        .text_size(px(12.))
                        .child(icon(Icon::Calendar, colors().muted))
                        .child("在日程中定位")
                        .on_click(cx.listener(move |app, _, _, cx| app.locate_work(id, cx))),
                );
            }
            pane = pane.when(!matches!(self.location, Location::Graph { .. }), |b| {
                b.child(
                    control("show-deps")
                        .justify_start()
                        .px_0()
                        .text_size(px(12.))
                        .child(icon(Icon::Graph, colors().muted))
                        .child("查看关系图")
                        .on_click(|_, w, cx| w.dispatch_action(Graph.boxed_clone(), cx)),
                )
            });
            for (side, (name, edges)) in
                [("直接前置", &d.prerequisites), ("直接后续", &d.dependents)]
                    .into_iter()
                    .enumerate()
            {
                if edges.is_empty() {
                    continue;
                }
                pane = pane.child(
                    title(format!("{name}工作   {}", edges.len()))
                        .text_size(px(12.))
                        .flex_none()
                        .pt_3()
                        .border_t_1()
                        .border_color(rgb(colors().rule)),
                );
                let expanded = self.inspectors.expanded[side];
                for item in edges.iter().take(if expanded { edges.len() } else { 4 }) {
                    let id = item.id;
                    pane = pane.child(
                        row()
                            .id(id.to_string())
                            .flex_none()
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .text_size(px(12.))
                            .px_1()
                            .min_h(px(30.))
                            .child(agenda::progress_mark(Some(item.status), item.blocked))
                            .child(div().truncate().flex_1().child(item.title.clone()))
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.open_unlocked(id, cx);
                                app.set_inspector(true);
                                cx.notify();
                            })),
                    );
                }
                if edges.len() > 4 {
                    pane = pane.child(
                        control(name)
                            .justify_start()
                            .text_color(p.accent.gpui())
                            .child(if expanded {
                                "收起".to_owned()
                            } else {
                                format!("展开其余 {} 项", edges.len() - 4)
                            })
                            .on_click(cx.listener(move |app, _, _, cx| {
                                app.inspectors.expanded[side] = !expanded;
                                cx.notify();
                            })),
                    );
                }
            }
            pane = pane.child(
                column()
                    .flex_none()
                    .pt_3()
                    .border_t_1()
                    .border_color(rgb(colors().rule))
                    .child(self.muted(format!("项目    {}", d.item.project)))
                    .child(self.muted(format!("任务    {}", d.item.task))),
            );
        } else if self.selected_work().is_some() {
            pane = pane.child(
                div().child(
                    self.detail_error
                        .clone()
                        .unwrap_or_else(|| "正在读取依赖…".into()),
                ),
            );
        } else if let Some(index) = self.index() {
            let item = self.agenda_row(index);
            let (kind, color) = self.kind(item.kind);
            pane = pane
                .child(title(item.title.clone()))
                .child(
                    row()
                        .child(chip(kind, color))
                        .child(mono(time_text(item, self.timezone))),
                )
                .child(self.muted("可在工作项中浏览依赖关系。"))
                .child(button("go-work", "查看工作项   F8", Work).bg(rgb(colors().card)));
        } else {
            pane = pane
                .child(title(self.day.format("%Y 年 %-m 月 %-d 日").to_string()).text_size(px(15.)))
                .child(self.muted(format!("{} 项待安排", self.schedule.pending.len())))
                .child(button("add-on-day", "新建工作", Add));
            for &i in self.schedule.pending.iter().take(4) {
                let work = &self.cache.graph()[i];
                let id = work.id;
                pane = pane.child(
                    control(format!("pick-work-{id}"))
                        .px_0()
                        .justify_start()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(work.title.clone()),
                        )
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            app.open_unlocked(id, cx);
                            app.set_inspector(true);
                            cx.notify();
                        })),
                );
            }
        }
        column()
            .w(px(self.inspector_width()))
            .flex_none()
            .h_full()
            .border_l_1()
            .border_color(rgb(colors().border))
            .child(crate::components::inspector_header(label).child(self.pane_button()))
            .child(pane)
    }
}

impl WorkspaceApp {
    fn write_pending(&self) -> bool {
        self.pending
            || self.editor.as_ref().is_some_and(|e| e.busy)
            || self.timer_writing
            || self.board.panel.as_ref().is_some_and(|p| p.busy)
            || self
                .reminders
                .as_ref()
                .is_some_and(|r| matches!(r.state, super::reminders::State::Sending(..)))
    }

    pub(super) fn can_close(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.write_pending() || self.close_focus.is_some() {
            return false;
        }
        if self.editor.is_none()
            && self.drafts.is_empty()
            && !self.board.panel.as_ref().is_some_and(|p| p.form.is_some())
            && !self.reminders.as_ref().is_some_and(|r| r.needs_review())
        {
            return true;
        }
        self.ask_discard(CloseAction::Window, w, cx);
        false
    }

    pub(super) fn ask_discard(
        &mut self,
        action: CloseAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_focus = Some((
            action,
            w.focused(cx).unwrap_or_else(|| self.focus_handle.clone()),
        ));
        w.focus(&self.focus_handle, cx);
        cx.notify();
    }

    fn check_window(&self, cx: &mut Context<Self>) -> Div {
        let receipt = self.reminders.as_ref().is_some_and(|r| r.uncertain());
        let closing = matches!(self.close_focus, Some((CloseAction::Window, _)));
        window_content()
            .key_context(CHECK_WINDOW)
            .track_focus(&self.focus_handle)
            .capture_action(cx.listener(|app, _: &ResumeWindow, w, cx| {
                cx.stop_propagation();
                if let Some((_, focus)) = app.close_focus.take() {
                    w.focus(&focus, cx);
                }
                cx.notify()
            }))
            .capture_action(cx.listener(|app, _: &DiscardWindow, w, cx| {
                cx.stop_propagation();
                if app.write_pending() {
                    return;
                }
                if let Some((action, _)) = app.close_focus.take() {
                    match action {
                        CloseAction::Window => w.remove_window(),
                        CloseAction::Reminder => app.dismiss_reminders(w, cx),
                        CloseAction::Plan => app.dismiss_plan(w, cx),
                        CloseAction::Editor => app.dismiss_editor(w, cx),
                    }
                }
            }))
            .items_center()
            .justify_center()
            .child(
                dialog(f32::from(self.viewport.width).min(496.))
                    .p_4()
                    .gap_3()
                    .child(title(if receipt {
                        "请先核对提醒回执"
                    } else if !closing {
                        "放弃本次修改？"
                    } else {
                        "关闭窗口并放弃草稿？"
                    }))
                    .child(
                        caption(if receipt {
                            "关闭后无法在此查看请求编号。建议先返回复制详情，核对后再决定是否重试。"
                        } else if !closing {
                            "本次输入尚未保存。放弃后将无法恢复，也不会提交。"
                        } else {
                            "本次输入仅保留在窗口中。关闭会丢失草稿，不会提交。"
                        })
                        .whitespace_normal(),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .justify_end()
                            .gap_2()
                            .child(
                                button(
                                    "discard-window",
                                    if receipt {
                                        "仍然关闭  Ctrl D"
                                    } else if !closing {
                                        "放弃修改  Ctrl D"
                                    } else {
                                        "放弃并关闭  Ctrl D"
                                    },
                                    DiscardWindow,
                                )
                                .text_color(rgb(colors().red)),
                            )
                            .child(primary_action(
                                "resume-window",
                                if receipt || closing {
                                    "返回核对  Esc"
                                } else {
                                    "继续编辑  Esc"
                                },
                                ResumeWindow,
                            )),
                    ),
            )
    }
}

impl Render for WorkspaceApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Do not expose item names in the window manager. A write finishing
        // and its new editable revision arriving are separate events.
        let title = match &self.editor {
            _ if self.close_focus.is_some() => "mcbtodo · 关闭确认",
            _ if self.search.is_some() => "mcbtodo · 搜索工作项",
            _ if self
                .reminders
                .as_ref()
                .is_some_and(|r| matches!(r.state, super::reminders::State::Review(..))) =>
            {
                "mcbtodo · 核对提醒"
            }
            _ if self.reminders.is_some() => "mcbtodo · 提醒",
            Some(e) if e.busy => "mcbtodo · 处理中",
            Some(e) if e.error.is_some() || e.locked => "mcbtodo · 请检查",
            Some(e) if e.undo.is_some() => "mcbtodo · 确认撤回",
            Some(e) if e.preview.is_some() || e.prerequisite.is_some() => "mcbtodo · 确认修改",
            Some(_) => "mcbtodo · 编辑",
            None if self.pending => "mcbtodo · 正在刷新",
            None if self.details.is_some() => "mcbtodo · 工作详情",
            None => "mcbtodo · 工作区",
        };
        if self.window_title != title {
            window.set_window_title(&format!("{title} — Markdown 独立模式"));
            self.window_title = title;
        }
        self.palette = Palette::for_choice(self.theme);
        if self.viewport != window.viewport_size() {
            self.viewport = window.viewport_size();
            if self.can_dock() {
                self.inspectors.overlay = false;
            }
            if self.viewport.width >= px(RAIL_DOCK) {
                self.rail_open = false;
            }
            if matches!(self.location, Location::Board(..)) {
                self.reveal();
            }
        }
        if self.close_focus.is_some() {
            return self.check_window(cx);
        }
        let mut root = window_content()
            .key_context(if self.rail_open {
                RAIL_CONTEXT
            } else if self.search.is_some() {
                SEARCHING
            } else if let Some(inbox) = &self.reminders {
                inbox.context()
            } else if let Some(panel) = &self.board.panel {
                if panel.form.is_some() {
                    PLAN_INPUT
                } else if panel.confirming {
                    PLAN_CONFIRM
                } else {
                    PLANNING
                }
            } else if self
                .editor
                .as_ref()
                .is_some_and(|e| matches!(e.form, Form::Pick { .. }))
            {
                CHOOSING
            } else if self.editor.is_some() {
                EDITING
            } else {
                CONTEXT
            })
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|app, _: &Quit, w, cx| {
                if app.can_close(w, cx) {
                    w.remove_window()
                }
            }))
            .on_action(cx.listener(|app, _: &RailPrevious, _, cx| app.move_rail(false, false, cx)))
            .on_action(cx.listener(|app, _: &RailNext, _, cx| app.move_rail(true, false, cx)))
            .on_action(cx.listener(|app, _: &RailFirst, _, cx| app.move_rail(true, true, cx)))
            .on_action(cx.listener(|app, _: &RailLast, _, cx| app.move_rail(false, true, cx)))
            .on_action(cx.listener(|app, _: &RailActivate, w, cx| app.activate_rail(w, cx)))
            .on_action(cx.listener(|app, _: &FindMarkdown, w, cx| app.start_search(w, cx)))
            .capture_action(cx.listener(|app, _: &SearchUp, _, cx| {
                if app.search_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.search_step(-1, cx)
            }))
            .capture_action(cx.listener(|app, _: &SearchDown, _, cx| {
                if app.search_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.search_step(1, cx)
            }))
            .capture_action(cx.listener(|app, _: &CloseSearch, w, cx| {
                if app.search_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.finish_search(None, w, cx)
            }))
            .on_action(cx.listener(|app, _: &Reload, _, cx| app.reload(cx)))
            .on_action(cx.listener(|app, _: &Today, _, cx| app.go_to_today(app.today(), cx)))
            .on_action(cx.listener(|app, _: &PrevDay, _, cx| app.horizontal(false, cx)))
            .on_action(cx.listener(|app, _: &NextDay, _, cx| app.horizontal(true, cx)))
            .on_action(
                cx.listener(|app, _: &CalendarDay, _, cx| {
                    app.calendar_view(calendar::View::Day, cx)
                }),
            )
            .on_action(cx.listener(|app, _: &CalendarWeek, _, cx| {
                app.calendar_view(calendar::View::Week, cx)
            }))
            .on_action(cx.listener(|app, _: &CalendarMonth, _, cx| {
                app.calendar_view(calendar::View::Month, cx)
            }))
            .on_action(cx.listener(|app, _: &PrevMonth, _, cx| {
                app.select_day(app.day - chrono::Months::new(1), cx)
            }))
            .on_action(cx.listener(|app, _: &NextMonth, _, cx| {
                app.select_day(app.day + chrono::Months::new(1), cx)
            }))
            .on_action(cx.listener(|app, _: &Board, _, cx| {
                if !matches!(app.location, Location::Board(..)) {
                    app.jump(
                        app.day,
                        Location::Board(0, app.selected_work().map(Slot::Work)),
                        cx,
                    )
                }
            }))
            .on_action(cx.listener(|app, _: &NextLane, _, cx| {
                if let Location::Board(lane, _) = app.location {
                    for n in 1..=3 {
                        let next = (lane + n) % 3;
                        if app.board.len(next) > 0 {
                            app.select_board(next, 0, cx);
                            break;
                        }
                    }
                }
            }))
            .on_action(cx.listener(|app, _: &Reminders, w, cx| app.open_reminders(w, cx)))
            .on_action(cx.listener(|app, _: &ReminderNew, w, cx| app.new_reminder(w, cx)))
            .on_action(cx.listener(|app, _: &ReminderReview, w, cx| app.review_reminder(w, cx)))
            .on_action(cx.listener(|app, _: &ReminderSave, _, cx| app.save_reminder(cx)))
            .on_action(cx.listener(|app, _: &ReminderClose, w, cx| app.leave_reminders(w, cx)))
            .on_action(cx.listener(|app, _: &ReminderRefresh, _, cx| app.read_reminders(0, cx)))
            .on_action(cx.listener(|app, _: &ReminderNext, _, cx| app.read_reminders(1, cx)))
            .on_action(cx.listener(|app, _: &ReminderPrev, _, cx| app.read_reminders(-1, cx)))
            .on_action(cx.listener(|app, _: &PlanOpen, _, cx| app.open_plan(cx)))
            .on_action(cx.listener(|app, _: &PlanNew, w, cx| app.new_plan(w, cx)))
            .on_action(cx.listener(|app, _: &PlanAppend, w, cx| app.edit_change(false, w, cx)))
            .on_action(cx.listener(|app, _: &PlanAdjust, w, cx| app.edit_change(true, w, cx)))
            .on_action(cx.listener(|app, _: &PlanUp, _, cx| app.move_selection(-1, cx)))
            .on_action(cx.listener(|app, _: &PlanDown, _, cx| app.move_selection(1, cx)))
            .on_action(cx.listener(|app, _: &PlanConfirm, w, cx| app.confirm_plan(false, w, cx)))
            .on_action(cx.listener(|app, _: &PlanUndo, w, cx| app.confirm_plan(true, w, cx)))
            .on_action(cx.listener(|app, _: &PlanCommit, _, cx| app.commit_plan(cx)))
            .on_action(cx.listener(|app, _: &PlanPageUp, _, cx| app.page_plan(false, cx)))
            .on_action(cx.listener(|app, _: &PlanPageDown, _, cx| app.page_plan(true, cx)))
            .on_action(cx.listener(|app, _: &PlanToggle, _, cx| app.toggle_change(cx)))
            .on_action(cx.listener(|app, _: &PlanPrev, _, cx| app.browse_plan(-1, cx)))
            .on_action(cx.listener(|app, _: &PlanNext, _, cx| app.browse_plan(1, cx)))
            .on_action(cx.listener(|app, _: &PlanClose, w, cx| app.close_plan(w, cx)))
            .on_action(cx.listener(|app, _: &PlanReload, _, cx| {
                let id = app
                    .board
                    .panel
                    .as_ref()
                    .and_then(|p| p.plan.as_ref().map(|p| p.id));
                app.load_plan(id, cx)
            }))
            .on_action(cx.listener(|app, _: &Agenda, _, cx| {
                if !matches!(app.location, Location::Day(_)) {
                    app.calendar_view(app.calendar.view, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Review, _, cx| {
                if !matches!(app.location, Location::Review(_)) {
                    app.jump(app.day, Location::Review(app.selected_work()), cx);
                } else {
                    app.read_review(cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Work, _, cx| {
                if !matches!(app.location, Location::Work(_)) {
                    app.jump(app.day, Location::Work(app.selected_work()), cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Graph, _, cx| {
                if !matches!(app.location, Location::Graph { .. })
                    && let Some(id) = app.selected_work()
                {
                    app.show_graph(id, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Open, window, cx| {
                if matches!(app.location, Location::Inbox(_)) {
                    return app.file_item(window, cx);
                }
                let target = app.selected_work();
                if let Some(id) = target {
                    app.show_graph(id, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Prerequisite, _, cx| {
                if let Some(item) = app.details.as_ref().and_then(|d| d.prerequisites.first()) {
                    app.show_graph(item.id, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Dependent, _, cx| {
                if let Some(item) = app.details.as_ref().and_then(|d| d.dependents.first()) {
                    app.show_graph(item.id, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Up, _, cx| {
                if let Some(i) = app
                    .index()
                    .or_else(|| matches!(app.location, Location::Graph { .. }).then(|| app.len()))
                    && i > 0
                {
                    app.select_index(i - 1, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &First, _, cx| app.select_index(0, cx)))
            .on_action(
                cx.listener(|app, _: &Last, _, cx| {
                    app.select_index(app.len().saturating_sub(1), cx)
                }),
            )
            .on_action(cx.listener(|app, _: &Down, _, cx| {
                app.select_index(app.index().map_or(0, |i| i + 1), cx);
            }))
            .on_action(cx.listener(|app, _: &ToggleDetails, _, cx| {
                if !matches!(app.location, Location::Board(..)) {
                    let open = !app.inspector_visible();
                    app.set_inspector(open);
                    app.reveal();
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|app, _: &Back, _, cx| {
                if std::mem::take(&mut app.open_after_read) {
                    cx.notify();
                    return;
                }
                if app.rail_open {
                    app.rail_open = false;
                    cx.notify();
                    return;
                }
                if app.inspector_visible() && !app.can_dock() {
                    app.set_inspector(false);
                    cx.notify();
                    return;
                }
                if let Some(prev) = app.history.pop() {
                    app.forward.push(app.visit());
                    app.restore(prev, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Forward, _, cx| {
                if let Some(next) = app.forward.pop() {
                    app.history.push(app.visit());
                    app.restore(next, cx);
                }
            }))
            .on_action(cx.listener(|_, _: &SwitchAppearance, w, cx| {
                crate::Appearance::cycle(w, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|app, _: &TimerToggle, _, cx| {
                let op = match app.timer.as_ref().map(|t| t.state) {
                    Some(TimerState::Running) => TimerOperation::Pause,
                    Some(TimerState::Idle | TimerState::Paused) => {
                        TimerOperation::Start { work_unit_id: None }
                    }
                    Some(TimerState::NeedsReview) => {
                        app.note(shell::REVIEW_TIMER, cx);
                        return;
                    }
                    None => return,
                };
                app.run_timer(op, cx);
            }))
            .on_action(cx.listener(|app, _: &TimerStop, _, cx| {
                if app
                    .timer
                    .as_ref()
                    .is_some_and(|t| matches!(t.state, TimerState::Running | TimerState::Paused))
                {
                    app.run_timer(TimerOperation::Stop, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Add, w, cx| app.open_form(Form::Add(None), w, cx)))
            .on_action(cx.listener(|app, _: &FollowUp, w, cx| {
                if let Some(t) = app.target() {
                    app.open_form(Form::Add(Some((t.id, t.title))), w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &Capture, w, cx| app.open_form(Form::Capture, w, cx)))
            .on_action(cx.listener(|app, _: &Inbox, _, cx| {
                if !matches!(app.location, Location::Inbox(_)) {
                    app.jump(app.day, Location::Inbox(None), cx);
                }
            }))
            .on_action(cx.listener(|app, _: &FileItem, w, cx| app.file_item(w, cx)))
            .on_action(cx.listener(|app, _: &Due, w, cx| {
                if let Some(t) = app.target() {
                    app.open_form(Form::Due(t), w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &ScheduleBlock, w, cx| {
                if let Some(t) = app.target() {
                    app.open_form(Form::Schedule(t, None), w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &MoveBlock, w, cx| {
                app.edit_span(
                    app.review_row()
                        .and_then(|row| row.previous)
                        .or_else(|| app.selected_span()),
                    false,
                    w,
                    cx,
                )
            }))
            .on_action(cx.listener(|app, _: &PrevBlock, _, cx| app.navigate_blocks(-1, cx)))
            .on_action(cx.listener(|app, _: &NextBlock, _, cx| app.navigate_blocks(1, cx)))
            .on_action(cx.listener(|app, _: &Rename, w, cx| {
                if let Some(t) = app.target() {
                    app.open_form(Form::Rename(t), w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &Unschedule, w, cx| {
                app.edit_span(app.selected_span(), true, w, cx)
            }))
            .on_action(cx.listener(|app, _: &Reopen, w, cx| {
                if app.details.as_ref().is_some_and(|d| {
                    matches!(
                        d.item.status,
                        WorkUnitStatus::Completed | WorkUnitStatus::Cancelled
                    )
                }) && let Some(t) = app.target()
                {
                    app.open_form(Form::Reopen(t), w, cx)
                } else {
                    app.note("请选择已完成或取消的工作项", cx);
                }
            }))
            .on_action(cx.listener(|app, _: &Undo, w, cx| {
                if let Some(t) = app.target() {
                    app.open_form(Form::Undo(t), w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &Link, w, cx| {
                if let Some(t) = app.target() {
                    app.open_form(Form::Dependency(t, true), w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &Unlink, w, cx| {
                if let Some(t) = app.target() {
                    if app
                        .details
                        .as_ref()
                        .is_some_and(|d| d.prerequisites.is_empty())
                    {
                        app.note("当前工作项没有前置", cx);
                    } else {
                        app.open_form(Form::Dependency(t, false), w, cx)
                    }
                }
            }))
            .on_action(cx.listener(|app, _: &Done, w, cx| app.done(w, cx)))
            .on_action(cx.listener(|app, _: &Confirm, w, cx| app.confirm(w, cx)))
            .on_action(cx.listener(|app, _: &Cancel, w, cx| app.cancel(w, cx)))
            .on_action(cx.listener(|app, _: &MoreFields, w, cx| app.more_fields(w, cx)))
            .on_action(cx.listener(|app, _: &Revise, w, cx| app.revise(w, cx)))
            .on_action(cx.listener(|app, _: &ClearDate, w, cx| app.clear_date(w, cx)))
            .on_action(cx.listener(|app, _: &Dismiss, _, cx| {
                app.notice = None;
                cx.notify();
            }))
            .on_action(cx.listener(|app, _: &Unlock, _, cx| {
                if let Some(row) = app.notice.as_ref().and_then(|n| n.unlocked.first()) {
                    app.open_unlocked(row.id, cx);
                }
            }))
            .child(self.app_bar(cx));
        let mut sheet = column()
            .flex_1()
            .h_full()
            .overflow_hidden()
            .child(self.page_title(cx));
        let graph = matches!(self.location, Location::Graph { .. });
        let show_details = self.inspector_visible();
        if let Some(notice) = &self.notice {
            sheet = sheet.child(self.feedback(notice, cx));
        }
        if let Some(err) = self.load_error.as_ref().or(self.timer_error.as_ref()) {
            sheet = sheet.child(
                div()
                    .flex_none()
                    .px_5()
                    .py_2()
                    .text_color(self.palette.error.gpui())
                    .child(format!("刷新失败 · {err}    R 重试")),
            );
        }
        if graph {
            sheet = sheet.child(self.graph(show_details && self.can_dock(), cx));
        } else if let Location::Board(lane, _) = self.location {
            sheet = sheet.child(self.render_board(lane, cx));
        } else {
            let body = if matches!(self.location, Location::Day(_))
                && self.calendar.view != calendar::View::Day
            {
                self.calendar_grid(cx)
            } else {
                self.agenda(cx)
            };
            sheet = sheet.child(body);
        }
        let mut paper = row()
            .relative()
            .gap_0()
            .items_stretch()
            .flex_1()
            .min_w_0()
            .rounded(px(10.))
            .overflow_hidden()
            .border_1()
            .border_color(rgb(colors().border))
            .bg(rgb(colors().panel))
            .child(sheet);
        if show_details {
            let details = self.inspector(cx);
            paper = if self.can_dock() {
                paper.child(details)
            } else {
                paper
                    .child(
                        div()
                            .id("dismiss-inspector")
                            .bg(gpui_kit::rgba(colors().scrim))
                            .absolute()
                            .inset_0()
                            .occlude()
                            .on_click(|_, w, cx| {
                                w.dispatch_action(ToggleDetails.boxed_clone(), cx)
                            }),
                    )
                    .child(
                        details
                            .w(if f32::from(self.viewport.width) <= 620. {
                                self.content_width()
                            } else {
                                px(330.).min(self.content_width())
                            })
                            .absolute()
                            .right_0()
                            .top_0()
                            .occlude()
                            .bg(rgb(colors().panel))
                            .shadow(flyout_shadow()),
                    )
            };
        }
        root = root.child(
            row()
                .items_stretch()
                .gap_0()
                .flex_1()
                .min_h_0()
                .pr(px(trailing_gutter(f32::from(self.viewport.width))))
                .pb(px(GUTTER))
                .map(|r| {
                    if self.rail_open {
                        r.child(div().w(self.rail_width()).flex_none())
                    } else {
                        r.child(self.sidebar(cx))
                    }
                })
                .child(paper.child(crate::components::paper_corners())),
        );
        if self.rail_open {
            root = root.child(self.rail_overlay(cx));
        }
        root = root.children(crate::components::backdrop::layer(
            !self.rail_open
                && self.search.is_none()
                && (self.editor.is_some()
                    || self.reminders.is_some()
                    || self.board.panel.is_some()),
        ));
        if let Some(q) = &self.search {
            root = root.child(self.search_overlay(q, cx));
        } else if let Some(inbox) = &self.reminders {
            root = root.child(self.reminder_panel(inbox, cx));
        } else if let Some(panel) = &self.board.panel {
            root = root.child(self.render_plan(panel, cx));
        } else if let Some(editor) = &self.editor {
            root = root.child(self.dialog(editor, cx));
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::time::DateTimeSpan;
    #[test]
    fn renders_display_timezone_including_midnight_crossing() {
        let tokyo = chrono_tz::Asia::Tokyo;
        let span = DateTimeSpan::new(
            "2026-12-19T00:30:00+09:00".parse().unwrap(),
            "2026-12-19T01:30:00+09:00".parse().unwrap(),
            tokyo,
        )
        .unwrap();
        let event = CalendarItem {
            occurrence_key: None,
            id: Id::from_u128(1),
            title: "讨论".into(),
            kind: CalendarKind::Event,
            occurrence: Occurrence::Span(Span::DateTimeSpan(span)),
            busy: false,
        };
        assert_eq!(time_text(&event, tokyo), "00:30–01:30");
        assert_eq!(
            time_text(&event, chrono_tz::Asia::Shanghai),
            "12-18 23:30–12-19 00:30"
        );
    }
}
