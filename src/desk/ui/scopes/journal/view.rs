//! Render the period as a single piece of paper. Sheet identity is for saving
//! and linking the original Markdown, never a second row of navigation.
mod entries;
use super::*;
use chrono::DateTime;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};

fn heading(label: impl Into<String>) -> Div {
    row()
        .flex_none()
        .flex_wrap()
        .min_h(px(32.))
        .mb(px(10.))
        .child(title(label).text_size(px(18.)))
}

fn section() -> Div {
    column().flex_none().mt(px(27.))
}

fn period_heading(scale: Scale, current: bool) -> &'static str {
    match (scale, current) {
        (Scale::Day, true) => "今日手账",
        (Scale::Week, true) => "本周手账",
        (Scale::Month, true) => "本月手账",
        (Scale::Year, true) => "今年的手账",
        (Scale::Day, false) => "日手账",
        (Scale::Week, false) => "周手账",
        (Scale::Month, false) => "月手账",
        (Scale::Year, false) => "年度手账",
    }
}

fn date_label(period: Period, today: NaiveDate) -> String {
    let start = period.start;
    let end = period.through;
    if start.year() != today.year() || end.year() != today.year() {
        return period.title();
    }
    match period.scale {
        Scale::Day => format!(
            "{} · 周{}",
            start.format("%-m 月 %-d 日"),
            WEEK[start.weekday().num_days_from_monday() as usize]
        ),
        Scale::Week if start.month() == end.month() => {
            format!("{} – {} 日", start.format("%-m 月 %-d"), end.day())
        }
        Scale::Week => format!(
            "{} – {}",
            start.format("%-m 月 %-d 日"),
            end.format("%-m 月 %-d 日")
        ),
        _ => period.title(),
    }
}

// When several pages describe one interval, keep the review as its headline.
// Opening it shows all three sheets, including any original handwritten plan.
pub(super) fn rollup(related: &[(Period, Sheet, Id)]) -> Vec<(Period, Sheet, Id)> {
    let mut result = Vec::new();
    for chunk in related.chunk_by(|l, r| l.0 == r.0) {
        let best = chunk.iter().max_by_key(|(_, sheet, _)| match sheet {
            Sheet::Review => 2,
            Sheet::Note => 1,
            Sheet::Plan => 0,
        });
        if let Some(page) = best {
            result.push(*page)
        }
    }
    result
}

impl Workbench {
    fn journal_heading(
        &self,
        period: Period,
        today: NaiveDate,
        width: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let current = period.contains(today);
        let compact = width < 620.;
        let mut head = row()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .child(note_title(width).child(period_heading(period.scale, current)));
        if self.room.editing() || self.form.is_some() {
            return head.child(caption(date_label(period, today)));
        }
        let owner = cx.weak_entity();
        let anchor = self.room.journal.anchor.unwrap_or(self.shown.view.date);
        let date = Button::new("journal-interval")
            .ghost()
            .tab_stop(false)
            .child(caption(date_label(period, today)))
            .child(icon(Icon::Down, colors().muted))
            .tooltip("按日、周、月或年查看")
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(196.));
                for (scale, key) in SCALES.into_iter().zip(["4", "5", "6", "7"]) {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!(
                            "{}    {}",
                            scale.label(),
                            Period::new(scale, anchor)
                                .map(|p| date_label(p, today))
                                .unwrap_or_default()
                        ))
                        .checked(scale == period.scale)
                        .on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |a, cx| a.scope_key(key, w, cx));
                        }),
                    );
                }
                if compact && !current {
                    let owner = owner.clone();
                    menu = menu
                        .separator()
                        .item(PopupMenuItem::new("回到今天").on_click(move |_, w, cx| {
                            let _ = owner.update(cx, |a, cx| a.scope_key("t", w, cx));
                        }));
                }
                menu
            });
        head = head.child(date);
        for (key, direction, hint) in [
            ("[", Icon::Left, "上一期    ["),
            ("]", Icon::Right, "下一期    ]"),
        ] {
            head = head.child(
                control(("move-period", usize::from(key == "]")))
                    .px_1()
                    .child(icon(direction, colors().muted))
                    .aria_label(hint)
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx)
                    })
                    .on_click(cx.listener(move |a, _, w, cx| a.scope_key(key, w, cx))),
            );
        }
        if !current && !compact {
            head = head.child(
                control("current-period")
                    .child("回到今天")
                    .on_click(cx.listener(|a, _, w, cx| a.scope_key("t", w, cx))),
            );
        }
        head
    }

    fn open_sheet_source(&self, id: Id, revision: Id, cx: &mut Context<Self>) -> Stateful<Div> {
        control(format!("sheet-original-{id}"))
            .text_size(px(12.))
            .h(px(27.))
            .child("打开原文")
            .child(icon(Icon::Right, colors().muted))
            .on_click(cx.listener(move |a, _, w, cx| {
                if a.room.is_journal() && a.source_text(id, revision).is_some() {
                    a.open_resource(id, w, cx);
                }
            }))
    }
    fn sheet_section(
        &self,
        page: Sheet,
        period: Period,
        editable: bool,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let note = page == Sheet::Note;
        let mut block = section();
        let book = &self.room.journal;
        let Some(leaf) = book.leaf(page) else {
            return block;
        };
        let bar = match page {
            Sheet::Plan => heading(match period.scale {
                Scale::Day => "计划",
                Scale::Week => "本周计划",
                Scale::Month => "本月计划",
                Scale::Year => "这一年的计划",
            }),
            Sheet::Review => heading(match period.scale {
                Scale::Day => "一日回顾",
                Scale::Week => "一周回顾",
                Scale::Month => "月末复盘",
                Scale::Year => "年度总结",
            }),
            Sheet::Note => heading("记录"),
        };
        let edit = self
            .room
            .editor
            .as_ref()
            .filter(|e| matches!(e.op,Operation::Write(p,s) if p==period&&s==page));
        if let Some(edit) = edit {
            let h = (height * 0.34).clamp(96., 286.);
            return block
                .child(bar.child(div().flex_1()).child(self.edit_actions(edit, cx)))
                .child(
                    column()
                        .mt_2()
                        .h(px(h.max(198.)))
                        .child(self.markdown_editor(edit, width, page.label(), cx)),
                );
        }
        if !note && leaf.text.as_ref().is_ok_and(|text| text.trim().is_empty()) {
            return column().flex_none();
        }
        let can_write = editable && !self.room.editing() && leaf.text.is_ok();
        let text = leaf.text.as_deref();
        if let Some(revision) = leaf.revision
            && !self.room.editing()
            && text.is_ok_and(|s| !s.trim().is_empty())
        {
            block = block.child(bar.child(div().flex_1()).child(self.open_sheet_source(
                period.id(self.shown.scope, page),
                revision,
                cx,
            )));
        } else if !note {
            block = block.child(bar);
        }
        let body = match text {
            Err(e) => caption(e).text_color(rgb(colors().amber)),
            Ok(s) if !s.trim().is_empty() => self.journal_markdown(
                s,
                prose::Origin {
                    id: period.id(self.shown.scope, page),
                    revision: leaf.revision.unwrap_or_default(),
                    edit: can_write.then_some(Operation::Write(period, page)),
                },
                cx,
            ),
            Ok(_) if can_write => caption(match page {
                Sheet::Note => "写下刚刚想到的事…",
                Sheet::Plan => "写下打算，或从下面添加工作…",
                Sheet::Review => "有什么值得保留？下一次想换什么做法？",
            })
            .text_size(px(14.))
            .py_2(),
            Ok(_) => caption("暂无记录。").py_2(),
        };
        if !can_write {
            return block.child(body);
        }
        let edit_area = column()
            .id(format!("sheet-{}", page.label()))
            .flex_none()
            .rounded_md()
            .cursor_pointer()
            .aria_label(format!("编辑{}", page.label()))
            .hover(|s| s.bg(rgb(colors().soft)))
            .on_click(cx.listener(move |a, _, w, cx| a.edit_sheet(page, w, cx)))
            .child(body);
        block.child(edit_area)
    }

    fn extract_menu(
        &self,
        reading: &Reading,
        period: Period,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let sheets = reading
            .pages
            .iter()
            .filter(|l| l.text.as_ref().is_ok_and(|s| !s.trim().is_empty()))
            .filter_map(|l| l.revision.map(|r| (l.page, r)))
            .collect::<Vec<_>>();
        if sheets.is_empty() {
            return None;
        }
        let scope = self.shown.scope;
        let owner = cx.weak_entity();
        let menu = Button::new("extract-work")
            .ghost()
            .tab_stop(false)
            .child(caption("从手账提取"))
            .child(icon(Icon::Down, colors().muted))
            .tooltip("从已写下的文字创建工作并保留原文")
            .dropdown_menu(move |mut menu, _, _| {
                for &(page, revision) in &sheets {
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(format!("从{}创建工作…", page.label())).on_click(
                            move |_, w, cx| {
                                let _ = owner.update(cx, |a, cx| {
                                    if a.room.editing()
                                        || a.form.is_some()
                                        || a.shown.scope != scope
                                        || a.room.journal.period(a.shown.view.date) != Some(period)
                                        || a.room.journal.leaf(page).and_then(|l| l.revision)
                                            != Some(revision)
                                    {
                                        return;
                                    }
                                    a.room.journal.page = page;
                                    a.edit_object(
                                        Operation::Extract(period.id(scope, page), revision),
                                        w,
                                        cx,
                                    );
                                });
                            },
                        ),
                    );
                }
                menu
            });
        Some(menu.into_any_element())
    }

    fn journal_work_line(
        &self,
        item: &WorkItem,
        period: Option<Period>,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = item.id;
        let done = item.status == WorkItemStatus::Completed;
        let active = item.status.is_active();
        let row_data = self.shown.view.rows.iter().find(|r| r.item.id == id);
        let interactive = !self.room.editing() && !self.sending && self.form.is_none();
        let writable = interactive
            && self.room.is_journal()
            && self.shown.can_write_work()
            && !self.shown.confirm
            && self.offline.is_none();
        let mut line = row()
            .min_h(px(34.))
            .flex_none()
            .gap(px(10.))
            .text_size(px(12.));
        let available = writable && row_data.is_some_and(|r| r.ready) && self.can_write();
        let mut name = div()
            .truncate()
            .text_size(px(14.))
            .child(crate::reading::inline(&item.title));
        if done {
            name = name.line_through().text_color(rgb(colors().muted))
        }
        if let Some(data) = row_data {
            let state = agenda::state(data);
            if available {
                let help = "标为完成";
                let seen = Observation::capture(&self.shown);
                line = line.child(
                    control(format!("state-{id}"))
                        .px_1()
                        .w(px(30.))
                        .child(state)
                        .aria_label(format!("{help} · {}", item.title))
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(help).build(w, cx)
                        })
                        .on_click(cx.listener(move |a, event: &gpui_kit::ClickEvent, w, cx| {
                            if event.click_count() > 1 {
                                return;
                            }
                            if Observation::capture(&a.shown) == seen {
                                a.toggle_journal_work(id, w, cx)
                            } else {
                                a.notice = Some("工作已变化，请核对当前状态。".into());
                                cx.notify();
                            }
                        })),
                );
            } else {
                line = line.child(row().justify_center().w(px(30.)).child(state));
            }
        } else {
            line = line.child(
                row()
                    .w(px(30.))
                    .justify_center()
                    .child(icon(Icon::List, colors().muted)),
            );
        }
        if interactive {
            line = line.child(
                row()
                    .id(format!("work-title-{id}"))
                    .flex_1()
                    .min_w_0()
                    .h(px(34.))
                    .cursor_pointer()
                    .hover(|s| s.text_color(rgb(colors().accent)))
                    .child(name)
                    .on_click(cx.listener(move |a, _, w, cx| {
                        if a.room.is_journal() && a.shown.view.rows.iter().any(|r| r.item.id == id)
                        {
                            a.inspect_journal_work(id, w, cx)
                        } else {
                            a.open_item(id, false, w, cx)
                        }
                    })),
            );
        } else {
            line = line.child(name.flex_1())
        }
        let date = item
            .blocks()
            .filter(|b| {
                period.is_none_or(|p| {
                    b.start.with_timezone(&self.shown.zone).date_naive() <= p.through
                        && (b.end - chrono::Duration::nanoseconds(1))
                            .with_timezone(&self.shown.zone)
                            .date_naive()
                            >= p.start
                })
            })
            .min_by_key(|b| b.start)
            .map(|b| {
                let start = b.start.with_timezone(&self.shown.zone);
                if period.is_some_and(|p| p.scale == Scale::Day && p.contains(start.date_naive())) {
                    agenda::time_label(&self.shown, b)
                } else {
                    start.format("%-m 月 %-d 日  %R").to_string()
                }
            })
            .or_else(|| item.due.map(|d| d.format("%-m 月 %-d 日截止").to_string()));
        if writable && active && row_data.is_some() {
            let color = if date.is_some() {
                colors().muted
            } else {
                colors().accent
            };
            line = line.child(
                control(format!("timing-{id}"))
                    .text_color(rgb(color))
                    .child(date.unwrap_or_else(|| "安排时间".to_owned()))
                    .on_click(cx.listener(move |a, _, w, cx| a.schedule_journal_work(id, w, cx))),
            );
        } else if let Some(date) = date {
            line = line.child(caption(date))
        }
        line
    }

    fn journal_entry(
        &self,
        target: Id,
        name: String,
        tag: impl Into<String>,
        kind: Icon,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        control(format!("entry-{target}"))
            .px_1()
            .w_full()
            .h(px(34.))
            .text_size(px(12.))
            .justify_start()
            .child(icon(kind, colors().muted))
            .child(div().flex_1().truncate().child(name))
            .child(caption(tag))
            .on_click(cx.listener(move |a, _, w, cx| a.read_object(target, w, cx)))
    }

    fn journal_schedule(
        &self,
        env: &Environment,
        reading: &Reading,
        period: Period,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut bar = heading(match period.scale {
            Scale::Day => "工作",
            Scale::Week => "这周的工作",
            Scale::Month => "本月的工作",
            Scale::Year => "年度工作",
        })
        .child(div().flex_1());
        if !self.room.editing() && self.form.is_none() {
            if env.editable
                && self.offline.is_none()
                && let Some(menu) = self.extract_menu(reading, period, cx)
            {
                bar = bar.child(menu);
            }
            if self.shown.can_write_work() && self.offline.is_none() {
                bar = bar.child(
                    control("journal-add-work")
                        .child(icon(Icon::Plus, colors().accent))
                        .child("添加工作")
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(|a, _, w, cx| a.new_work(w, cx))),
                );
            }
            if period.scale == Scale::Day {
                bar = bar.child(
                    control("journal-board")
                        .child("查看周历")
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |a, _, w, cx| a.journal_board(period, w, cx))),
                );
            }
        }
        let mut group = section().child(bar);
        for id in reading.scheduled.iter().take(limit) {
            if let Some(item) = env.items.iter().find(|i| i.id == *id) {
                group = group.child(self.journal_work_line(item, Some(period), cx))
            }
        }
        group
    }

    fn journal_activity(
        &self,
        env: &Environment,
        reading: &Reading,
        current: bool,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut group = column().flex_none();
        let activity = match &reading.activity {
            Ok(a) => a,
            Err(e) => return group.child(caption(e).text_color(rgb(colors().amber))),
        };
        if !activity.events.is_empty() || activity.omitted > 0 {
            group = group.child(row().flex_none().flex_wrap().mt_3().mb_1().child(caption(
                format!(
                    "这个范围完成 {} 次，重新打开 {} 次",
                    activity.completed, activity.reopened
                ),
            )));
        }
        for (index, event) in activity.events.iter().take(limit).enumerate() {
            let Some(when) = DateTime::from_timestamp_micros(event.at_micros) else {
                continue;
            };
            let time = when
                .with_timezone(&self.shown.zone)
                .format("%-m/%-d %H:%M")
                .to_string();
            let verb = if event.status == WorkItemStatus::Completed {
                "完成"
            } else {
                "重开"
            };
            let id = event.item;
            if let Some(item) = env.items.iter().find(|i| i.id == id) {
                group = group.child(
                    control(("journal-activity", index))
                        .h(px(36.))
                        .justify_start()
                        .px_1()
                        .child(icon(Icon::History, colors().muted))
                        .child(
                            div()
                                .truncate()
                                .flex_1()
                                .child(crate::reading::inline(&item.title)),
                        )
                        .child(caption(format!("{time} {verb}")))
                        .on_click(cx.listener(move |a, _, w, cx| {
                            if !a.room.editing() && a.form.is_none() {
                                a.inspect_journal_work(id, w, cx)
                            }
                        })),
                );
            } else {
                group = group.child(caption(format!("{time} {verb} · 当前不可见的工作")));
            }
        }
        if activity.omitted > 0 && self.room.journal.expanded {
            group = group.child(caption(format!(
                "显示最近 {} 次，另有 {} 次计入总数。",
                activity.events.len(),
                activity.omitted
            )));
        }
        if !current {
            return group;
        }
        let mut recent = activity
            .recent
            .iter()
            .filter(|e| matches!(e.kind, RecentKind::WorkCreated | RecentKind::WorkUpdated))
            .filter(|e| {
                !reading.scheduled.contains(&e.id)
                    && !activity.events.iter().any(|event| event.item == e.id)
            })
            .filter_map(|e| env.items.iter().find(|i| i.id == e.id && !i.inbox))
            .peekable();
        if recent.peek().is_some() {
            group = group.child(heading("最近修改的工作").mt_4());
            for item in recent {
                group = group.child(self.journal_work_line(item, None, cx));
            }
        }
        group
    }

    fn journal_resources(
        &self,
        env: &Environment,
        reading: &Reading,
        limit: usize,
        current: bool,
        cx: &mut Context<Self>,
    ) -> (Div, bool) {
        let mut bar = heading("资料").child(div().flex_1());
        if !self.room.editing() && self.form.is_none() {
            bar = bar.child(
                control("all-docs")
                    .child("全部文档与资源")
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(|a, _, w, cx| a.open_room_tab(Tab::Directory, w, cx))),
            );
        }
        let mut group = section().child(bar);
        let mut more = false;
        let recent = |id| {
            current
                && reading
                    .activity
                    .as_ref()
                    .is_ok_and(|a| a.recent.iter().any(|e| e.id == id))
        };
        for (index, &id) in reading.resources.iter().enumerate() {
            if index == limit {
                more = true;
                break;
            }
            let tag = if recent(id) { "最近修改" } else { "" };
            group = group.child(self.journal_entry(id, label(env, id), tag, Icon::Book, cx));
        }
        let children = env
            .scopes
            .iter()
            .filter(|s| s.home == Some(self.shown.scope));
        let count = children.clone().count();
        if count > 0 {
            let expanded = self.room.journal.children.unwrap_or(count <= 3);
            group = group.child(
                control("toggle-journal-children")
                    .mt_1()
                    .px_0()
                    .justify_start()
                    .aria_label(if expanded {
                        "收起子范围"
                    } else {
                        "展开子范围"
                    })
                    .child(icon(
                        if expanded { Icon::Down } else { Icon::Right },
                        colors().muted,
                    ))
                    .child(caption(format!("子范围  {count}")))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        a.room.journal.children = Some(!expanded);
                        cx.notify();
                    })),
            );
            if expanded {
                for child in children {
                    group = group.child(self.journal_entry(
                        child.id,
                        child.name.clone(),
                        if recent(child.id) { "最近修改" } else { "" },
                        Icon::Folder,
                        cx,
                    ));
                }
            }
        }
        (group, more)
    }

    fn journal_history(
        &self,
        env: &Environment,
        reading: &Reading,
        today: NaiveDate,
        limit: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut group = column().flex_none();
        if reading.related.is_empty() {
            return group;
        }
        group = group.child(heading("回看手账").mt_5());
        for &(when, sheet, id) in reading.related.iter().take(limit) {
            group = group.child(
                control(format!("period-{id}"))
                    .h(px(40.))
                    .px_1()
                    .justify_start()
                    .child(icon(Icon::Book, colors().muted))
                    .child(
                        div().truncate().flex_1().child(
                            env.labels
                                .get(&id)
                                .cloned()
                                .unwrap_or_else(|| sheet.label().to_owned()),
                        ),
                    )
                    .child(caption(date_label(when, today)))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        if !a.sending && !a.room.editing() && a.form.is_none() {
                            a.remember();
                            a.room.journal.turn(when, sheet);
                            cx.notify();
                        }
                    })),
            );
        }
        group
    }

    pub(in crate::desk::ui::scopes) fn journal_view(
        &self,
        env: &Environment,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let book = &self.room.journal;
        let Some(period) = book.period(env.date) else {
            return caption("日期超出范围。");
        };
        let Some(reading) = &book.reading else {
            return caption("正在读取手账…").p_5();
        };
        let today = Utc::now().with_timezone(&self.shown.zone).date_naive();
        let current = period.contains(today);
        let editable = env.editable && self.offline.is_none() && self.form.is_none();
        let expanded = book.expanded;
        let compact = width < 620.;
        let mut header = self.journal_heading(period, today, width, cx);
        if editable
            && !self.room.editing()
            && !self.sending
            && let Some(note) = book.leaf(Sheet::Note)
            && (period.scale == Scale::Day || note.text.is_ok())
        {
            let label = if period.scale == Scale::Day {
                "新建记录"
            } else if note.revision.is_some() {
                "编辑记录"
            } else {
                "写记录"
            };
            header = header.child(div().flex_1()).child(
                primary_button("new-entry", label)
                    .text_size(px(12.))
                    .child(icon(
                        if period.scale == Scale::Day {
                            Icon::Plus
                        } else {
                            Icon::Edit
                        },
                        colors().inverse,
                    ))
                    .on_click(cx.listener(|a, event: &gpui_kit::ClickEvent, w, cx| {
                        if event.click_count() == 1 {
                            a.edit_journal_page(Sheet::Note, w, cx);
                        }
                    })),
            );
        }
        let mut mast = column().flex_none().gap(px(18.)).child(header);
        if !self.room.editing() && self.form.is_none() {
            let mut switch = chrome::segments();
            for ((scale, key), name) in SCALES
                .into_iter()
                .zip(["4", "5", "6", "7"])
                .zip(["日", "周", "月", "年"])
            {
                switch = switch.child(
                    chrome::segment(name, scale == period.scale, if compact { 30. } else { 39. })
                        .on_click(cx.listener(move |a, _, w, cx| a.scope_key(key, w, cx))),
                );
            }
            let mut tabs = row().flex_none().flex_wrap().child(switch);
            for (page, glyph) in [(Sheet::Plan, Icon::Plan), (Sheet::Review, Icon::History)] {
                if let Some(leaf) = book.leaf(page)
                    && leaf.text.is_ok()
                {
                    let empty = leaf.text.as_ref().is_ok_and(|s| s.trim().is_empty());
                    if empty && !editable {
                        continue;
                    }
                    let label = format!("{}{}", if empty { "写" } else { "查看" }, page.label());
                    tabs = tabs.child(
                        control(format!("journal-{}", page.label()))
                            .text_size(px(12.))
                            .child(icon(glyph, colors().muted))
                            .child(label)
                            .on_click(cx.listener(move |a, _, w, cx| {
                                if a.room.editing()
                                    || a.room.journal.period(a.shown.view.date) != Some(period)
                                {
                                    return;
                                }
                                if empty {
                                    a.edit_sheet(page, w, cx);
                                } else {
                                    a.room.journal.page = page;
                                    a.room.journal.reveal = Some(page);
                                    cx.notify();
                                }
                            })),
                    );
                }
            }
            mast = mast.child(tabs);
        }
        let inner = width - 2. * reading_inset(width);
        let notes = if period.scale == Scale::Day {
            self.daily_entries(period, editable, inner, height, cx)
        } else {
            self.sheet_section(Sheet::Note, period, editable, inner, height, cx)
        };
        let mut paper = note_sheet(width)
            .id("journal-paper")
            .overflow_y_scroll()
            .track_scroll(&book.scroll)
            .child(mast)
            .child(notes)
            .child(self.sheet_section(Sheet::Plan, period, editable, inner, height, cx))
            .child(self.sheet_section(Sheet::Review, period, editable, inner, height, cx));
        if !self.room.editing() && self.form.is_none() {
            let work = reading.scheduled.len();
            let children = env.scopes.iter().any(|s| s.home == Some(self.shown.scope));
            let related = !reading.resources.is_empty() || children;
            let activity = reading.activity.as_ref().ok().is_none_or(|a| {
                !a.events.is_empty()
                    || a.omitted > 0
                    || current
                        && a.recent.iter().any(|e| {
                            matches!(e.kind, RecentKind::WorkCreated | RecentKind::WorkUpdated)
                                && env.items.iter().any(|i| i.id == e.id && !i.inbox)
                        })
            });
            let mut group = row()
                .flex_none()
                .flex_wrap()
                .mt(px(18.))
                .pt(px(18.))
                .border_t_1()
                .border_color(rgb(colors().rule))
                .text_size(px(12.));
            if work > 0
                || related
                || activity
                || reading.related.len() > 5
                || self.shown.can_write_work()
                || env.editable
            {
                let label = if expanded {
                    "收起工作与资料".to_owned()
                } else if work > 0 {
                    format!("展开工作与资料 · {work} 项工作")
                } else {
                    "展开工作与资料".to_owned()
                };
                group = group.child(
                    control("more-journal")
                        .justify_start()
                        .px_1()
                        .child(icon(
                            if expanded { Icon::Down } else { Icon::Right },
                            colors().muted,
                        ))
                        .child(caption(label))
                        .on_click(cx.listener(|a, _, _, cx| {
                            a.room.journal.expanded = !a.room.journal.expanded;
                            cx.notify();
                        })),
                );
            }
            if !expanded && period.scale == Scale::Day {
                group = group.child(div().flex_1()).child(
                    control("journal-board")
                        .child("查看周历")
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |a, _, w, cx| a.journal_board(period, w, cx))),
                );
            }
            paper = paper.child(group);
            if expanded {
                paper = paper.child(self.journal_schedule(env, reading, period, usize::MAX, cx));
                if related {
                    paper = paper.child(
                        self.journal_resources(env, reading, usize::MAX, current, cx)
                            .0,
                    );
                }
                paper = paper.child(self.journal_activity(env, reading, current, usize::MAX, cx));
            }
            paper = paper.child(self.journal_history(
                env,
                reading,
                today,
                if expanded { usize::MAX } else { 5 },
                cx,
            ));
        }
        column().flex_1().child(paper)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn week_labels_do_not_hide_month_or_year_changes() {
        let today = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let on = |date| date_label(Period::new(Scale::Week, date).unwrap(), today);
        assert_eq!(on(today), "12 月 14 – 20 日");
        assert_eq!(
            on(NaiveDate::from_ymd_opt(2026, 6, 30).unwrap()),
            "6 月 29 日 – 7 月 5 日"
        );
        let cross = on(NaiveDate::from_ymd_opt(2026, 12, 31).unwrap());
        assert!(cross.contains("2026 年") && cross.contains("2027 年"))
    }
    #[test]
    fn related_period_is_shown_once_and_prefers_reflection() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 19).unwrap();
        let week = Period::new(Scale::Week, date).unwrap();
        let day = Period::new(Scale::Day, date).unwrap();
        let id = Id::from_u128(1);
        let related = [
            (day, Sheet::Note, id),
            (day, Sheet::Plan, id),
            (day, Sheet::Review, id),
            (week, Sheet::Plan, id),
        ];
        assert_eq!(
            rollup(&related),
            vec![(day, Sheet::Review, id), (week, Sheet::Plan, id)]
        );
    }
}
