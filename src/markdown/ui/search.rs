//! Read the Markdown daemon only. Never use another workspace for AI or content.
use super::*;
use crate::{components::pane, search::Query as Match};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::{Entity, Pixels, ScrollHandle};

pub(in crate::markdown) struct Query {
    input: Entity<InputState>,
    rows: Vec<Row>,
    limit: usize,
    focus: Option<gpui_kit::FocusHandle>,
    coverage: String,
    hits: Vec<usize>,
    selected: usize,
    occurrences: Vec<Slot>,
    parent: Option<(usize, gpui_kit::Point<Pixels>)>,
    scroll: ScrollHandle,
    message: Option<String>,
    _read: gpui_kit::Task<()>,
    verify: Option<gpui_kit::Task<()>>,
}

const PAGE: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::markdown) enum Target {
    Work(Slot),
    Inbox(Id),
    Plan(Id),
}
impl Target {
    fn id(self) -> Id {
        match self {
            Self::Work(slot) => slot.work_id(),
            Self::Inbox(id) | Self::Plan(id) => id,
        }
    }
    fn kind(self) -> (&'static str, Icon) {
        match self {
            Self::Work(_) => ("工作", Icon::List),
            Self::Inbox(_) => ("收件", Icon::File),
            Self::Plan(_) => ("计划", Icon::Plan),
        }
    }
}

struct Row {
    target: Target,
    // A plan without a selected work shows its literal source instead.
    title: Option<String>,
    detail: String,
}

impl Row {
    fn name(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.detail)
    }
}

fn ranked(rows: &[Row], text: &str) -> Vec<usize> {
    let q = Match::new(text);
    let mut hits = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            let score = q
                .markdown(row.target.id(), row.name())
                .or_else(|| q.excerpt(&row.detail).map(|_| 6))?;
            Some((score, index))
        })
        .collect::<Vec<_>>();
    hits.sort_unstable();
    hits.into_iter().map(|(_, index)| index).collect()
}

fn inventory(paths: &WorkspacePaths, day: NaiveDate, zone: Tz) -> (Vec<Row>, String) {
    let mut rows = Vec::new();
    let mut missing = Vec::new();
    let mut cache = ViewCache::default();
    let work = DateSpan::new(day, day)
        .map_err(anyhow::Error::from)
        .and_then(|span| daemon_client::views(paths, span, zone, &mut cache));
    if work.is_ok() {
        let notes = cache
            .outline()
            .iter()
            .filter_map(|o| Some((o.id, o.work_item.as_ref()?)))
            .collect::<std::collections::HashMap<_, _>>();
        rows.extend(cache.graph().iter().map(|r| {
            let mut dates = Vec::new();
            if let Some(work) = notes.get(&r.id) {
                if let Some(due) = work.deadline.and_then(|d| d.local_date(zone)) {
                    dates.push(format!("{due} 截止"));
                }
                for when in work
                    .planned_time
                    .into_iter()
                    .chain(work.time_blocks.iter().map(|b| b.when))
                {
                    dates.push(
                        when.start()
                            .with_timezone(&zone)
                            .format("%Y-%m-%d %H:%M")
                            .to_string(),
                    );
                }
            }
            Row {
                target: Target::Work(Slot::Work(r.id)),
                title: Some(r.title.clone()),
                detail: dates.join(" · "),
            }
        }));
    } else {
        missing.push("工作");
    }
    match daemon_client::inbox(paths) {
        Ok(entries) => rows.extend(entries.into_iter().filter(|i| i.project_id.is_none()).map(
            |i| Row {
                target: Target::Inbox(i.id),
                title: Some(i.title),
                detail: i.tags.join(" "),
            },
        )),
        Err(_) => missing.push("收件"),
    }
    match daemon_client::plans(paths) {
        Ok(plans) => rows.extend(plans.into_iter().map(|p| {
            Row {
                target: Target::Plan(p.id),
                title: p
                    .first_selected
                    .as_ref()
                    .map(|h| h.title.clone())
                    .filter(|s| !s.is_empty()),
                detail: p.source,
            }
        })),
        Err(_) => missing.push("计划"),
    }
    let coverage = if missing.is_empty() {
        "本库工作、收件与计划摘要".into()
    } else {
        format!("未能读取{}，请检查服务后重试", missing.join("、"))
    };
    (rows, coverage)
}

impl Query {
    fn return_to_hits(&mut self) {
        if let Some((position, offset)) = self.parent.take() {
            self.selected = position;
            self.scroll.set_offset(offset);
            self.occurrences.clear();
            self.message = None;
        }
    }
    fn filter(&mut self, cx: &App) {
        self.parent = None;
        self.occurrences.clear();
        self.limit = PAGE;
        self.hits = ranked(&self.rows, &self.input.read(cx).value());
        self.selected = 0;
        self.scroll.set_offset(Default::default());
    }

    fn current(&self) -> Option<Target> {
        if !self.occurrences.is_empty() {
            return self
                .occurrences
                .get(self.selected)
                .copied()
                .map(Target::Work);
        }
        self.hits.get(self.selected).map(|&i| self.rows[i].target)
    }

    fn result_count(&self) -> usize {
        if !self.occurrences.is_empty() {
            self.occurrences.len()
        } else {
            self.hits.len().min(self.limit)
        }
    }
}

impl WorkspaceApp {
    pub(super) fn search_geometry(&self) -> (Pixels, Pixels) {
        let (x, size) = search_bounds(f32::from(self.viewport.width));
        (px(x), px(size))
    }

    pub(super) fn start_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some()
            || self.reminders.is_some()
            || self.board.panel.is_some()
            || self.search.is_some()
        {
            return;
        }
        self.rail_open = false;
        self.open_after_read = false;
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索工作、收件或计划"));
        cx.subscribe_in(&input, w, |app, field, event: &InputEvent, w, cx| {
            let Some(q) = app.search.as_mut().filter(|q| q.input == *field) else {
                return;
            };
            match event {
                InputEvent::Change if !field.read(cx).is_composing() => {
                    q.verify = None;
                    if !q.rows.is_empty() {
                        q.message = None;
                    }
                    q.filter(cx);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } if !field.read(cx).is_composing() => {
                    if let Some(id) = q.current() {
                        app.finish_search(Some(id), w, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        let paths = self.paths.clone();
        let (day, zone) = (self.day, self.workspace_zone);
        let target = input.clone();
        let read = cx.spawn(async move |this, cx| {
            let (rows, coverage) = cx
                .background_spawn(async move { inventory(&paths, day, zone) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(q) = app.search.as_mut().filter(|q| q.input == target) else {
                    return;
                };
                q.rows = rows;
                q.coverage = coverage;
                q.message = None;
                q.filter(cx);
                cx.notify();
            });
        });
        let focus = w.focused(cx);
        input.update(cx, |s, cx| s.focus(w, cx));
        self.search = Some(Query {
            input,
            rows: vec![],
            limit: PAGE,
            focus,
            coverage: String::new(),
            hits: vec![],
            selected: 0,
            occurrences: vec![],
            parent: None,
            scroll: Default::default(),
            message: Some("正在查找…".into()),
            _read: read,
            verify: None,
        });
        cx.notify();
    }

    pub(super) fn search_composing(&self, cx: &App) -> bool {
        self.search
            .as_ref()
            .is_some_and(|q| q.input.read(cx).is_composing())
    }
    pub(super) fn search_step(&mut self, delta: isize, cx: &mut Context<Self>) {
        if let Some(q) = &mut self.search
            && q.result_count() > 0
        {
            q.verify = None;
            if delta > 0 && q.occurrences.is_empty() && q.selected + 1 == q.limit {
                q.limit += PAGE;
            }
            q.selected = q
                .selected
                .saturating_add_signed(delta)
                .min(q.result_count() - 1);
            q.scroll
                .scroll_to_item(q.selected + usize::from(q.message.is_some()));
            cx.notify();
        }
    }

    // A graph can point to the same work several times in a week. Prefer
    // the exact last visited block, then the first block in the projection.
    pub(super) fn scheduled_slot(&self, id: Id) -> Option<(NaiveDate, Slot)> {
        let previous = self.history.iter().rev().find_map(|v| {
            let (Location::Day(Some(slot)) | Location::Board(2, Some(slot))) = v.location else {
                return None;
            };
            (slot.work_id() == id
                && slot.when().is_some()
                && self
                    .schedule
                    .day(v.day)
                    .iter()
                    .any(|&i| Slot::from(&self.cache.calendar()[i]) == slot))
            .then_some((v.day, slot))
        });
        previous.or_else(|| {
            let &(day, index) = self.schedule.blocks.get(&id)?;
            Some((day, Slot::from(&self.cache.calendar()[index])))
        })
    }

    pub(in crate::markdown) fn locate_work(&mut self, id: Id, cx: &mut Context<Self>) {
        if !self.schedule.work.contains_key(&id) {
            self.note("工作项已变更或移出，请刷新后重试。", cx);
            return;
        }
        let block = self.scheduled_slot(id).or_else(|| {
            let d = self.details.as_ref().filter(|d| d.item.id == id)?;
            let when = d.blocks.first()?.when;
            Some((
                when.start().with_timezone(&self.timezone).date_naive(),
                Slot::block(id, when),
            ))
        });
        if let Some((day, slot)) = block {
            self.navigate(
                Visit {
                    day,
                    location: Location::Day(Some(slot)),
                    view: calendar::View::Week,
                },
                cx,
            );
        } else if self.details.as_ref().is_none_or(|d| d.item.id != id) {
            // First click starts the read. A fast second click must not take
            // a different route just because an off-grid block is still loading.
            if self.selected_work() == Some(id)
                && self.detail_task.is_some()
                && self.detail_error.is_none()
            {
                self.open_after_read = true;
            } else {
                self.note("无法定位排期，请按 R 刷新后重试。", cx);
            }
            return;
        } else {
            self.jump(self.day, Location::Work(Some(id)), cx);
        }
        self.set_inspector(true);
        cx.notify();
    }

    pub(super) fn finish_search(
        &mut self,
        selection: Option<Target>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(query) = &mut self.search else {
            return;
        };
        if query.input.read(cx).is_composing() {
            return;
        }
        let Some(selection) = selection else {
            if !query.occurrences.is_empty() {
                query.verify = None;
                query.return_to_hits();
            } else {
                w.focus(query.focus.as_ref().unwrap_or(&self.focus_handle), cx);
                self.search = None;
            }
            cx.notify();
            return;
        };
        let Target::Work(selection) = selection else {
            if !query
                .hits
                .iter()
                .any(|&i| query.rows[i].target == selection)
            {
                return;
            }
            self.search = None;
            w.focus(&self.focus_handle, cx);
            match selection {
                Target::Plan(id) => self.open_plan_by_id(id, cx),
                Target::Inbox(id) => self.jump(self.day, Location::Inbox(Some(id)), cx),
                _ => unreachable!(),
            }
            return;
        };
        if !query.occurrences.contains(&selection)
            && !query
                .hits
                .iter()
                .any(|&i| query.rows[i].target == Target::Work(selection))
        {
            return;
        }
        let target = query.input.clone();
        let paths = self.paths.clone();
        let (day, zone) = (self.day, self.timezone);
        // A search can stay open across a change in another client. Use a fresh
        // UUID-based detail read, including blocks outside this month's cache.
        // Only transition after the destination projection contains that UUID.
        query.verify = Some(cx.spawn_in(w, async move |this, cx| {
            let checked = cx
                .background_spawn(async move { check_result(&paths, selection, day, zone) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                let Some(query) = app.search.as_mut().filter(|q| q.input == target) else {
                    return;
                };
                let result = match checked {
                    Ok(Verified::Choices(slots)) => {
                        // Mouse activation may differ from the keyboard cursor.
                        let index = query
                            .hits
                            .iter()
                            .position(|&i| query.rows[i].target == Target::Work(selection))
                            .unwrap_or(query.selected);
                        query.parent = Some((index, query.scroll.offset()));
                        query.occurrences = slots;
                        query.message = Some("选择要打开的时间块".to_owned());
                        query.selected = 0;
                        query.scroll.set_offset(Default::default());
                        cx.notify();
                        return;
                    }
                    Err(_) => {
                        query.return_to_hits();
                        query.message = Some("无法核对工作或排期，请刷新后重试。".into());
                        cx.notify();
                        return;
                    }
                    Ok(Verified::Found(found)) => found,
                };
                app.search = None;
                w.focus(&app.focus_handle, cx);
                app.views_task = None;
                app.pending = false;
                let slot = result.slot;
                let view = if slot.when().is_some() {
                    calendar::View::Week
                } else {
                    app.calendar.view
                };
                let next = Visit {
                    day: result.day,
                    view,
                    location: if slot.when().is_some() {
                        Location::Day(Some(slot))
                    } else {
                        Location::Work(Some(slot.work_id()))
                    },
                };
                if next != app.visit() {
                    app.history.push(app.visit());
                    app.forward.clear();
                    app.inspectors.navigate();
                }
                app.schedule =
                    Schedule::build(&result.cache, Self::month_start(result.day), app.timezone);
                app.cache = result.cache;
                if app.day != result.day {
                    app.live_day = None;
                }
                app.day = result.day;
                app.calendar.view = view;
                // This exact cache also supplies the first frame after leaving
                // the board. Re-fetching here could change the selected row.
                app.location = next.location;
                app.locate(next.location, cx);
                app.set_inspector(true);
                cx.notify();
            });
        }));
    }

    pub(super) fn search_overlay(&self, q: &Query, cx: &mut Context<Self>) -> Div {
        let width = f32::from(self.viewport.width);
        let height = f32::from(self.viewport.height);
        let mut list = column()
            .id("markdown-results")
            .track_scroll(&q.scroll)
            .overflow_y_scroll()
            .max_h(px((height - 174.).clamp(56., 470.)))
            .p(px(7.));
        if q.hits.is_empty() || q.message.is_some() {
            list = list.child(
                caption(
                    q.message
                        .clone()
                        .unwrap_or_else(|| "已查内容没有匹配".into()),
                )
                .p_3(),
            );
        }
        for i in 0..q.result_count() {
            let (target, name, note, rich) = if let Some(&slot) = q.occurrences.get(i) {
                let when = slot.when().expect("only confirmed blocks are offered");
                let start = when.start().with_timezone(&self.timezone);
                let end = when.end().with_timezone(&self.timezone);
                (
                    Target::Work(slot),
                    format!(
                        "{} — {}",
                        start.format("%Y-%m-%d %H:%M %:z"),
                        end.format("%Y-%m-%d %H:%M")
                    ),
                    "时间块",
                    false,
                )
            } else {
                let row = &q.rows[q.hits[i]];
                (
                    row.target,
                    row.name().to_owned(),
                    row.detail.as_str(),
                    row.title.is_some(),
                )
            };
            let (label, glyph) = target.kind();
            let subtitle = format!("{label} · {}  {note}", abbreviated(target.id()));
            let field = q.input.clone();
            let entry = if rich {
                pane::entry_inline(("match", i), glyph, name, Some(subtitle), q.selected == i)
            } else {
                pane::entry(("match", i), glyph, name, Some(subtitle), q.selected == i)
            };
            list = list.child(entry.flex_none().on_click(cx.listener(move |a, _, w, cx| {
                if a.search.as_ref().is_some_and(|q| q.input == field) {
                    a.finish_search(Some(target), w, cx)
                }
            })));
        }
        if q.occurrences.is_empty() && q.hits.len() > q.limit {
            list = list.child(
                control("markdown-more")
                    .w_full()
                    .child(format!("更多结果 · 已显示 {}/{}", q.limit, q.hits.len()))
                    .on_click(cx.listener(|app, _, _, cx| {
                        if let Some(q) = &mut app.search {
                            q.limit += PAGE;
                            cx.notify();
                        }
                    })),
            );
        }
        column()
            .absolute()
            .inset_0()
            .occlude()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .id("dismiss-markdown-lookup")
                    .on_click(cx.listener(|a, _, w, cx| a.finish_search(None, w, cx))),
            )
            .child(
                search_field(width, true)
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&q.input)
                                .appearance(false)
                                .aria_label("搜索工作、收件或计划")
                                .w_full(),
                        ),
                    )
                    .child(
                        control("close-markdown-lookup")
                            .h(px(24.))
                            .text_size(px(11.))
                            .child("Esc")
                            .on_click(cx.listener(|a, _, w, cx| a.finish_search(None, w, cx))),
                    ),
            )
            .child(
                search_panel(width)
                    .child(list)
                    .child(
                        caption(q.coverage.clone())
                            .text_size(px(11.))
                            .px_3()
                            .truncate(),
                    )
                    .child(
                        caption("AI 搜索 · Markdown 库仅支持本地查找")
                            .text_size(px(11.))
                            .px_3()
                            .truncate(),
                    )
                    .child(
                        row()
                            .flex_none()
                            .border_t_1()
                            .border_color(rgb(colors().rule))
                            .px_3()
                            .h(px(31.))
                            .child(caption("↑ ↓  选择     ↵  打开").text_size(px(11.)))
                            .child(div().flex_1())
                            .child(
                                caption(if q.occurrences.is_empty() {
                                    "Esc  关闭"
                                } else {
                                    "Esc  返回"
                                })
                                .text_size(px(11.)),
                            ),
                    ),
            )
    }
}

struct Destination {
    day: NaiveDate,
    slot: Slot,
    cache: ViewCache,
}

enum Verified {
    Choices(Vec<Slot>),
    Found(Box<Destination>),
}

fn check_result(
    paths: &WorkspacePaths,
    selection: Slot,
    day: NaiveDate,
    zone: Tz,
) -> anyhow::Result<Verified> {
    let id = selection.work_id();
    let details = daemon_client::dependency_details(paths, id)?;
    anyhow::ensure!(details.item.id == id, "工作项已变更，请重新选择");
    let mut slots: Vec<_> = details
        .blocks
        .iter()
        .map(|b| Slot::block(id, b.when))
        .collect();
    if selection.when().is_none() && slots.len() > 1 {
        slots.sort_by_key(|slot| slot.when().map(|when| when.start()));
        return Ok(Verified::Choices(slots));
    }
    let slot = slots
        .first()
        .copied()
        .filter(|_| selection.when().is_none())
        .unwrap_or(selection);
    let day = slot
        .when()
        .map_or(day, |when| when.start().with_timezone(&zone).date_naive());
    let start = WorkspaceApp::month_start(day);
    let window = DateSpan::new(start, start + chrono::Duration::days(41))?;
    let mut cache = ViewCache::default();
    let request = daemon_client::view_request(&cache, zone.name(), window);
    daemon_client::fetch_view_update(paths, request)?.apply(&mut cache)?;
    anyhow::ensure!(
        cache.graph().iter().any(|node| node.id == id),
        "工作项已移出，请重新选择"
    );
    if slot.when().is_some() {
        anyhow::ensure!(
            cache.calendar().iter().any(|row| Slot::from(row) == slot),
            "排期已变化，请重新选择"
        );
    }
    Ok(Verified::Found(Box::new(Destination { day, slot, cache })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_sources_are_literal_and_still_searchable_without_a_selected_title() {
        let rows = [
            Row {
                target: Target::Plan(Id::from_u128(1)),
                title: None,
                detail: "check__draft__plan.md".into(),
            },
            Row {
                target: Target::Plan(Id::from_u128(2)),
                title: Some("**核对字幕**".into()),
                detail: "other.md".into(),
            },
        ];
        assert_eq!(rows[0].name(), "check__draft__plan.md");
        assert_eq!(rows[1].name(), "**核对字幕**");
        assert_eq!(ranked(&rows, "check__draft__plan.md"), [0]);
        assert_eq!(ranked(&rows, "核对字幕"), [1]);
    }

    #[test]
    fn a_late_exact_match_wins_and_a_long_list_has_no_invisible_tail() {
        let mut rows = (1..=86)
            .map(|i| Row {
                target: Target::Work(Slot::Work(Id::from_u128(i))),
                title: Some("片尾字幕校对".into()),
                detail: String::new(),
            })
            .collect::<Vec<_>>();
        rows.push(Row {
            target: Target::Plan(Id::from_u128(87)),
            title: Some("片尾字幕".into()),
            detail: String::new(),
        });
        let hits = ranked(&rows, "片尾字幕");
        assert_eq!(hits.len(), 87);
        assert_eq!(hits[0], 86);
        assert!(hits.contains(&85));
    }
}
