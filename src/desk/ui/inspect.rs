//! The inspector follows selection, including navigation through dependencies.
use super::*;
use agenda::{scope_name, time_label, waiting};
use chrome::control;

#[cfg(feature = "team")]
mod execution;
#[cfg(feature = "team")]
pub(in crate::desk) use execution::TeamPanel;

fn property(name: &'static str, value: impl Into<String>, color: u32) -> Div {
    // Keep time, status and linked-work values on the same baseline.
    row()
        .min_h(px(32.))
        .w_full()
        .flex_none()
        .child(
            caption(name)
                .w(px(65.))
                .text_size(px(12.))
                .text_color(rgb(colors().muted)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .line_height(px(19.))
                .text_size(px(12.))
                .text_color(rgb(color))
                .child(value.into()),
        )
}
pub(super) fn status(r: &Row) -> (&'static str, u32) {
    if !r.item.status.is_active() {
        ("已完成", colors().muted)
    } else if r.ready {
        ("可开始", colors().accent)
    } else {
        ("等待前置", colors().amber)
    }
}
pub(super) fn inspector_panel(label: &'static str, width: f32, cx: &mut Context<Workbench>) -> Div {
    column()
        .flex_none()
        .w(px(width))
        .bg(rgb(colors().panel))
        .child(
            row()
                .flex_none()
                .px(px(15.))
                .h(px(45.))
                .border_b_1()
                .border_color(rgb(colors().border))
                .child(
                    caption(label)
                        .text_size(px(12.))
                        .text_color(rgb(colors().text))
                        .font_weight(FontWeight::SEMIBOLD)
                        .flex_1(),
                )
                .child(
                    control("hide")
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("收起详情").build(w, cx)
                        })
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| app.details(w, cx))),
                ),
        )
}
impl Workbench {
    pub(super) fn edit_segment(
        &mut self,
        previous: Option<TimeBlock>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.enabled(Task::Schedule)
            || !self.shown.can_write_work()
            || self.shown.confirm
            || self.nav.multi
            || self.selected().is_none_or(|r| r.item.inbox)
        {
            return;
        }
        if self.shown.drafting()
            && previous.is_none()
            && self.selected().is_some_and(|r| r.item.block.is_some())
        {
            self.error = Some("草拟时请点选要移动的原时段。若要添加时段，请先退出草拟。".into());
            cx.notify();
            return;
        }
        self.nav.hide_details = false;
        self.nav.compact_details = self.needs_detail_sheet(w);
        let value = if let Some(old) = previous {
            FormValue::schedule(&self.shown, Some(old))
        } else {
            self.default_time(self.shown.view.date, 1)
        };
        self.edit(
            if previous.is_some() {
                "调整此时段"
            } else {
                "添加时段"
            },
            FormKind::Segment(previous),
            &value,
            w,
            cx,
        );
    }

    fn status_field(&self, r: &Row, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let field = row()
            .min_h(px(32.))
            .flex_none()
            .child(caption("状态").w(px(65.)))
            .child(agenda::state(r));
        if !self.enabled(Task::Done) || self.shown.confirm {
            return field.child(div().text_size(px(12.)).child(status(r).0));
        }
        let id = r.item.id;
        let view = cx.weak_entity();
        let seen = Observation::capture(&self.shown);
        #[cfg(feature = "team")]
        let has_runs = !r.item.execution.runs.is_empty();
        field.child(
            Button::new(format!("work-status-{id}"))
                .label(status(r).0)
                .dropdown_caret(true)
                .small()
                .ghost()
                .tab_stop(false)
                .tooltip("工作状态")
                .dropdown_menu(move |menu, _, _| {
                    #[cfg(feature = "team")]
                    let menu = if has_runs {
                        menu.item(PopupMenuItem::new("完成工作不会自动通过复核").disabled(true))
                    } else {
                        menu
                    };
                    let view = view.clone();
                    let seen = seen.clone();
                    menu.item(
                        PopupMenuItem::new("标记工作完成").on_click(move |_, w, cx| {
                            let _ = view.update(cx, |app, cx| {
                                if app.shown.focus == Some(id)
                                    && seen == Observation::capture(&app.shown)
                                    && app.enabled(Task::Done)
                                    && !app.shown.confirm
                                {
                                    app.perform(Task::Done, w, cx);
                                } else {
                                    app.notice = Some("工作已变化，请重新选择。".into());
                                    cx.notify();
                                }
                            });
                        }),
                    )
                }),
        )
    }

    pub(super) fn inspect_visible_work(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || self.offline.is_some()
            || self.shown.confirm
            || !self.shown.view.rows.iter().any(|r| r.item.id == id)
        {
            return;
        }
        self.remember();
        self.nav.clear_marks();
        if self.page == Page::Review {
            self.activate(Page::Board, w, cx);
        }
        self.nav.query.clear();
        self.nav.filter = Filter::All;
        self.nav.hide_details = false;
        self.select(id, cx);
        self.set_mode(Mode::Items, w, cx);
        self.nav.compact_details = self.needs_detail_sheet(w);
    }

    pub(super) fn jump_related(&mut self, up: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.multi || self.nav.calendar_details != navigation::CalendarDetails::Work {
            return;
        }
        let Some(r) = self.selected() else { return };
        let id = if up {
            r.blocked_by.first().or_else(|| r.requires.first())
        } else {
            r.dependents.first()
        };
        if let Some(&id) = id
            && self.shown.view.rows.iter().any(|r| r.item.id == id)
        {
            self.follow(id, w, cx);
        } else {
            self.notice = Some(
                if up {
                    "没有可见的前置工作"
                } else {
                    "没有可见的后续工作"
                }
                .into(),
            );
            cx.notify();
        }
    }
    pub(super) fn follow(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || !self.shown.view.rows.iter().any(|r| r.item.id == id)
        {
            return;
        }
        self.remember();
        self.select(id, cx);
        if self.page == Page::Scopes && self.room.is_journal() {
            self.panels.journal_work = Some(id);
            return;
        }
        if self.nav.mode != Mode::Graph {
            let indices = self.nav.indices(&self.shown);
            if let Some(n) = indices
                .iter()
                .position(|&i| self.shown.view.rows[i].item.id == id)
            {
                self.nav.scroll_to(n);
            } else {
                self.nav.filter = Filter::All;
                self.nav.query.clear();
                self.set_mode(Mode::Items, w, cx);
            }
        }
    }
    fn related(&self, id: Id, kind: &'static str, cx: &mut Context<Self>) -> Div {
        let Some(r) = self.shown.view.rows.iter().find(|r| r.item.id == id) else {
            return caption("当前列表之外").my_1();
        };
        let hint = format!("{} · {}\n#{id}", r.item.title, status(r).0);
        row().flex_none().child(
            row()
                .id(format!("{kind}{id}"))
                .aria_label(hint.clone())
                .w_full()
                .min_w_0()
                .min_h(px(32.))
                .gap(px(7.))
                .px(px(3.))
                .rounded(px(6.))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(colors().hover)))
                .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
                .child(agenda::state(r))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(colors().subtle))
                        .text_size(px(12.))
                        .child(r.item.title.clone()),
                )
                .on_click(cx.listener(move |app, _, w, cx| app.follow(id, w, cx))),
        )
    }
    pub(super) fn inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
        #[cfg(feature = "inbox")]
        if self.page == Page::Board && self.form.is_none() && self.nav.in_inbox() {
            return self.inbox_inspector(width, cx);
        }
        if self.page == Page::Board
            && self.form.is_none()
            && let Some(panel) = self.calendar_inspector(width, cx)
        {
            return panel;
        }
        let panel = inspector_panel("工作详情", width, cx);
        if let Some(form) = self.form.as_ref().filter(|f| !f.kind.adding()) {
            let mut editor = column()
                .id("editor")
                .overflow_y_scroll()
                .flex_1()
                .px_5()
                .pb_5()
                .gap_3();
            #[cfg(feature = "inbox")]
            if let Some(id) = form.kind.inbox_target() {
                editor = editor.child(self.inbox_editor_heading(form, id, cx));
            }
            if form.kind.inbox_target().is_none()
                && form.kind != FormKind::Slots
                && form.kind != FormKind::Rename
                && let Some(r) = self
                    .shown
                    .view
                    .rows
                    .iter()
                    .find(|r| Some(r.item.id) == form.context.focus)
            {
                editor = editor
                    .child(caption(scope_name(&self.shown, r.item.home)).truncate())
                    .child(
                        div()
                            .text_size(px(18.))
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(r.item.title.clone()),
                    );
            }
            if form.kind == FormKind::Slots {
                for (n, id) in form.slots.iter().enumerate() {
                    if let Some(r) = self.shown.view.rows.iter().find(|r| r.item.id == *id) {
                        editor = editor.child(
                            row()
                                .flex_none()
                                .child(mono((n + 1).to_string()).text_color(rgb(colors().accent)))
                                .child(div().flex_1().truncate().child(r.item.title.clone())),
                        );
                    }
                }
            }
            editor = editor.child(self.edit_form(form, width, cx));
            if let FormKind::Segment(Some(previous)) = form.kind
                && let Some(id) = form.context.focus
            {
                let context = form.context.clone();
                editor = editor.child(
                    control("remove-segment")
                        .text_color(rgb(colors().red))
                        .child(if form.context.drafting {
                            "拟移除此时段"
                        } else {
                            "移除此时段"
                        })
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.sending {
                                return;
                            }
                            app.submit(
                                Source::Segment(segments::Edit {
                                    context: Box::new(context.clone()),
                                    item: id,
                                    from: Some(previous),
                                    to: None,
                                }),
                                w,
                                cx,
                            );
                        })),
                );
            }
            let remove = self.selected().and_then(|r| match form.kind {
                FormKind::Schedule if r.item.block.is_some() && r.item.extra_blocks.is_empty() => {
                    Some((
                        if form.context.drafting {
                            "拟取消排期"
                        } else {
                            "取消排期"
                        },
                        DeskAction::Unschedule,
                    ))
                }
                FormKind::Due if r.item.due.is_some() => Some((
                    if form.context.drafting {
                        "拟清除截止日期"
                    } else {
                        "清除截止日期"
                    },
                    DeskAction::Due(None),
                )),
                _ => None,
            });
            if let Some((label, cmd)) = remove {
                editor = editor.child(
                    control("clear-value")
                        .text_color(rgb(colors().red))
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.sending {
                                return;
                            }
                            if app
                                .form
                                .as_ref()
                                .is_none_or(|f| f.context != DraftContext::new(&app.shown))
                            {
                                app.error = Some("工作已变化，请重新选择。".into());
                                cx.notify();
                                return;
                            }
                            app.cancel_form(w, cx);
                            app.submit(Source::Button(cmd.clone()), w, cx);
                        })),
                );
            }
            return panel.child(editor);
        }
        let Some(r) = self.selected() else {
            return panel.child(
                column()
                    .p_5()
                    .gap_3()
                    .child(title("未选择工作项").text_size(px(17.)))
                    .child(caption("在日程中选择工作，查看时间和前后依赖。")),
            );
        };
        let item = &r.item;
        let writable = self.enabled(Task::Rename);
        let home = item.home;
        let followed = item.id;
        let mut name = row().flex_none().items_start().pt_1().child(
            div()
                .min_w_0()
                .flex_1()
                .text_size(px(18.))
                .line_height(px(26.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(item.title.clone()),
        );
        if writable {
            name = name.child(
                control("rename")
                    .child(icon(Icon::Edit, colors().muted))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("编辑标题").build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Rename, w, cx))),
            );
        }
        let mut content = column()
            .id(format!("inspector-{}", item.id))
            .overflow_y_scroll()
            .flex_1()
            .px(px(17.))
            .pt(px(13.))
            .pb(px(17.))
            .child(
                caption(format!("#{:.8}", followed.to_string()))
                    .id("inspect-id")
                    .text_size(px(11.))
                    .min_h(px(21.))
                    .tooltip(move |w, cx| calendar::hover_note(&followed.to_string()).build(w, cx)),
            )
            .child(name);
        if r.yesterday || r.overdue || waiting(r) > 0 {
            let explanation = if waiting(r) > 0 {
                format!("还需完成 {} 项前置工作。", waiting(r))
            } else if r.yesterday {
                "原计划在参考日之前，可点计划调整。".into()
            } else {
                format!(
                    "已超过截止日期 {} 天。",
                    (self.shown.view.date - item.due.unwrap()).num_days()
                )
            };
            content = content.child(caption(explanation).mt_2().text_color(rgb(colors().amber)));
        }
        let mut properties = column()
            .flex_none()
            .mt(px(15.))
            .child(self.status_field(r, cx))
            .child(
                row()
                    .id("inspect-scope")
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .tooltip({
                        let path = self.shown.scope_path(home);
                        move |w, cx| calendar::hover_note(&path).build(w, cx)
                    })
                    .child(property("归属", scope_name(&self.shown, home), colors().text).flex_1())
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.page == Page::Board && app.shown.scope != home {
                            app.follow_work(home, followed, w, cx);
                        } else {
                            app.room.home();
                            app.choose_scope(home, Page::Scopes, w, cx);
                        }
                    })),
            );
        if let Some(info) = self.root_link(item.id, home, cx) {
            properties = properties.child(info);
        }
        #[cfg(feature = "team")]
        if !item.inbox {
            let execution = &item.execution;
            let name = execution.assignment.executor.as_ref().map(|person| {
                let actor = team::actor(person, execution.assigned_by, self.shown.user_id());
                self.members.label(&self.shown, &actor)
            });
            let color = if name.is_some() {
                colors().text
            } else {
                colors().muted
            };
            let expanded = self.nav.detail_expanded
                || self.team_panel.selected_run(&self.shown).is_some()
                || self.team_panel.editing();
            let mut executor = row()
                .id("expand-work-actions")
                .rounded_md()
                .child(property("执行者", name.unwrap_or_else(|| "未分配".into()), color).flex_1());
            if !self.team_panel.editing() && self.team_panel.selected_run(&self.shown).is_none() {
                executor = executor
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("分配与执行 · 查看复核记录")
                            .build(w, cx)
                    })
                    .child(icon(
                        if expanded { Icon::Down } else { Icon::Right },
                        colors().muted,
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.shown.focus == Some(followed) {
                            app.nav.detail_expanded = !expanded;
                            cx.notify();
                        }
                    }));
            }
            properties = properties.child(executor);
            if expanded {
                properties = properties.child(self.execution_panel(r, cx));
            } else if let Some(last) = execution.runs.last() {
                properties = properties.child(property(
                    "最近执行",
                    format!(
                        "第 {} 次 · {}",
                        execution.runs.len(),
                        team::status(last.status)
                    ),
                    run_ink(last.status),
                ));
            }
        }
        let slot = item.block.map(|b| {
            let start = b.start.with_timezone(&self.shown.zone);
            format!(
                "{}\n{}",
                start.format(if start.year() == self.shown.view.date.year() {
                    "%-m 月 %-d 日"
                } else {
                    "%F"
                }),
                time_label(&self.shown, b)
            )
        });
        let first = item.block;
        let seen = Observation::capture(&self.shown);
        let due = item.due.map(|date| date.to_string());
        for (task, name, value, empty) in [
            (Task::Schedule, "排期", slot, "未排期"),
            (Task::Due, "截止", due, "未设置"),
        ] {
            if writable {
                let color = if task == Task::Due && r.overdue {
                    colors().red
                } else if value.is_some() {
                    colors().text
                } else {
                    colors().muted
                };
                let seen = seen.clone();
                properties = properties.child(
                    row()
                        .id(name)
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|s| s.bg(rgb(colors().hover)))
                        .child(
                            property(name, value.unwrap_or_else(|| empty.into()), color).flex_1(),
                        )
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.shown.focus == Some(followed)
                                && Observation::capture(&app.shown) == seen
                            {
                                if task == Task::Schedule {
                                    app.panels.segment_focus = first.map(|block| (followed, block));
                                }
                                app.perform(task, w, cx)
                            }
                        })),
                );
            } else {
                properties = properties.child(property(
                    name,
                    value.unwrap_or_else(|| "—".into()),
                    colors().muted,
                ));
            }
        }
        if !item.extra_blocks.is_empty() {
            for (i, block) in item.extra_blocks.iter().copied().enumerate() {
                let date = block.start.with_timezone(&self.shown.zone);
                let label = format!("{}   {}", date.format("%F"), time_label(&self.shown, block));
                let field = property("时段", label, colors().text);
                if writable && self.shown.can_write_work() {
                    let seen = Observation::capture(&self.shown);
                    properties = properties.child(
                        row()
                            .id(("edit-segment", i))
                            .rounded_md()
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .child(field.flex_1())
                            .child(icon(Icon::Right, colors().muted))
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if app.shown.focus == Some(followed)
                                    && Observation::capture(&app.shown) == seen
                                {
                                    app.edit_segment(Some(block), w, cx);
                                }
                            })),
                    );
                } else {
                    properties = properties.child(field);
                }
            }
        }
        if writable
            && !item.inbox
            && item.block.is_some()
            && self.shown.can_write_work()
            && !self.shown.drafting()
        {
            properties = properties.child(
                control("add-segment")
                    .text_color(rgb(colors().accent))
                    .child("＋ 添加时段   Shift T")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.shown.focus == Some(followed) {
                            app.edit_segment(None, w, cx);
                        }
                    })),
            );
        }
        content = content
            .child(properties)
            .child(self.work_resource_links(item.id, cx));
        if let Some(project) = self
            .shown
            .scopes
            .iter()
            .find(|s| s.id == home)
            .and_then(|s| s.project)
        {
            let mut dates = column().flex_none().gap_1().mb_3();
            let year = self.shown.view.date.year();
            let brief = |date: chrono::NaiveDate| {
                date.format(if date.year() == year {
                    "%-m 月 %-d 日"
                } else {
                    "%F"
                })
                .to_string()
            };
            if let Some(span) = project.active {
                dates = dates.child(caption(format!(
                    "项目周期    {} 至 {}",
                    brief(span.start()),
                    brief(span.through())
                )));
            }
            if let Some(due) = project.due {
                dates = dates.child(caption(format!("项目截止    {}", brief(due))));
            }
            content = content.child(dates);
        }
        let has_edges = !r.requires.is_empty() || !r.dependents.is_empty() || waiting(r) > 0;
        for (heading, edges, outside) in [
            ("前置工作", &r.requires, r.outside_blockers.unwrap_or(0)),
            ("后续工作", &r.dependents, 0),
        ] {
            if edges.is_empty() && outside == 0 {
                continue;
            }
            let mut group = column()
                .flex_none()
                .mt_3()
                .pt_4()
                .border_t_1()
                .border_color(rgb(colors().border))
                .child(
                    caption(heading)
                        .text_color(rgb(colors().text))
                        .font_weight(FontWeight::SEMIBOLD)
                        .mb_2(),
                );
            for &dep in edges {
                group = group.child(self.related(dep, heading, cx));
            }
            if outside > 0 {
                group = group.child(caption(format!("另有 {outside} 项范围外前置未完成")));
            }
            content = content.child(group);
        }
        let mut links = row().flex_none().justify_between();
        let mut show_links = has_edges && self.nav.mode != Mode::Graph;
        if let Some(b) = item.block {
            let start = b.start.with_timezone(&self.shown.zone);
            let date = start.date_naive();
            let id = item.id;
            show_links = true;
            links = links.child(
                outline("locate")
                    .justify_start()
                    .text_size(px(12.))
                    .child(icon(Icon::Calendar, colors().subtle))
                    .child("在日程中定位")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.sending
                            || app.form.is_some()
                            || app.shown.focus != Some(id)
                            || !app.selected().is_some_and(|r| r.item.block == Some(b))
                        {
                            return;
                        }
                        app.remember();
                        app.set_mode(Mode::Week, w, cx);
                        if app.page != Page::Board {
                            return;
                        }
                        app.nav.retain_selection = true;
                        app.select(id, cx);
                        let size = w.viewport_size();
                        app.nav.compact_details = false;
                        app.reveal_week_time(start, size.height.to_f64() as f32);
                        app.set_date(date, w, cx);
                    })),
            );
        }
        if has_edges && self.nav.mode != Mode::Graph {
            links = links.child(
                control("show-graph")
                    .px_0()
                    .child(icon(Icon::Graph, colors().accent))
                    .child(caption("关系图").text_color(rgb(colors().accent)))
                    .on_click(cx.listener(|app, _, w, cx| app.set_mode(Mode::Graph, w, cx))),
            );
        }
        if show_links {
            content = content.child(
                links
                    .mt_4()
                    .pt_4()
                    .border_t_1()
                    .border_color(rgb(colors().border)),
            );
        }
        panel.child(content)
    }
}
