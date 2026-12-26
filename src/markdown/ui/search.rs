//! A read-only work lookup. Results keep their ID even when titles repeat.
use super::*;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Entity, Pixels, ScrollHandle};

pub(in crate::markdown) struct Query {
    input: Entity<InputState>,
    rows: Vec<(Id, String)>,
    hits: Vec<usize>,
    selected: usize,
    occurrences: Vec<Slot>,
    parent: Option<(usize, gpui_kit::Point<Pixels>)>,
    scroll: ScrollHandle,
    message: Option<String>,
    _read: gpui_kit::Task<()>,
    verify: Option<gpui_kit::Task<()>>,
}

const RESULT_LIMIT: usize = 40;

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
        let text = self.input.read(cx).value().trim().to_lowercase();
        let number = text.trim_start_matches(['#', '…']);
        let number_only = text.starts_with(['#', '…']);
        let id_chars = number.chars().all(|ch| ch.is_ascii_hexdigit() || ch == '-');
        self.hits = self
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, (id, title))| {
                (number.is_empty()
                    || (!number_only && title.to_lowercase().contains(&text))
                    || (id_chars
                        && (id.to_string().contains(number)
                            || id.simple().to_string().contains(number))))
                .then_some(i)
            })
            .take(RESULT_LIMIT + 1)
            .collect();
        self.selected = 0;
        self.scroll.set_offset(Default::default());
    }

    fn current(&self) -> Option<Slot> {
        if !self.occurrences.is_empty() {
            return self.occurrences.get(self.selected).copied();
        }
        self.hits
            .get(self.selected)
            .map(|&i| Slot::Work(self.rows[i].0))
    }

    fn result_count(&self) -> usize {
        if !self.occurrences.is_empty() {
            self.occurrences.len()
        } else {
            self.hits.len().min(RESULT_LIMIT)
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
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索工作项或编号"));
        cx.subscribe_in(&input, w, |app, field, event: &InputEvent, w, cx| {
            let Some(q) = app.search.as_mut().filter(|q| q.input == *field) else {
                return;
            };
            match event {
                InputEvent::Change => {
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
        let zone = self.workspace_zone;
        let target = input.clone();
        let read = cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    daemon_client::work_unit_graph(&paths, zone)
                        .map(|rows| rows.into_iter().map(|r| (r.id, r.title)).collect())
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(q) = app.search.as_mut().filter(|q| q.input == target) else {
                    return;
                };
                match result {
                    Ok(rows) => {
                        q.rows = rows;
                        q.message = None;
                        q.filter(cx);
                    }
                    Err(error) => q.message = Some(format!("无法读取工作项 · {error}")),
                }
                cx.notify();
            });
        });
        input.update(cx, |s, cx| s.focus(w, cx));
        self.search = Some(Query {
            input,
            rows: vec![],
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
        selection: Option<Slot>,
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
                self.search = None;
                w.focus(&self.focus_handle, cx);
            }
            cx.notify();
            return;
        };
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
                            .position(|&i| query.rows[i].0 == selection.work_id())
                            .unwrap_or(query.selected);
                        query.parent = Some((index, query.scroll.offset()));
                        query.occurrences = slots;
                        query.message = Some("选择要打开的时间块".to_owned());
                        query.selected = 0;
                        query.scroll.set_offset(Default::default());
                        cx.notify();
                        return;
                    }
                    Err(error) => {
                        query.return_to_hits();
                        query.message = Some(format!("无法定位工作项 · {error}"));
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
        let mut list = column()
            .id("markdown-results")
            .track_scroll(&q.scroll)
            .overflow_y_scroll()
            .max_h(self.viewport.height * 0.7)
            .p(px(7.))
            .gap_0p5();
        if q.hits.is_empty() || q.message.is_some() {
            list = list
                .child(caption(q.message.clone().unwrap_or_else(|| "没有匹配的工作".into())).p_3());
        }
        for i in 0..q.result_count() {
            let (slot, name, glyph) = if let Some(&slot) = q.occurrences.get(i) {
                let when = slot.when().expect("only confirmed blocks are offered");
                let start = when.start().with_timezone(&self.timezone);
                let end = when.end().with_timezone(&self.timezone);
                let fmt = if start.date_naive() == end.date_naive() {
                    "%H:%M"
                } else {
                    "%Y-%m-%d %H:%M"
                };
                (
                    slot,
                    format!(
                        "{} — {}",
                        start.format("%Y-%m-%d %H:%M %:z"),
                        end.format(fmt)
                    ),
                    Icon::Calendar,
                )
            } else {
                let (id, name) = &q.rows[q.hits[i]];
                (Slot::Work(*id), name.clone(), Icon::List)
            };
            list = list.child(
                control(("match", i))
                    .h(px(29.))
                    .w_full()
                    .when(q.selected == i, |r| r.bg(rgb(colors().selected_tint)))
                    .child(icon(glyph, colors().muted))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .child(name)
                            .text_size(px(12.))
                            .text_color(rgb(colors().text)),
                    )
                    .child(caption(abbreviated(slot.work_id())))
                    .on_click(cx.listener(move |a, _, w, cx| a.finish_search(Some(slot), w, cx))),
            );
        }
        if q.occurrences.is_empty() && q.hits.len() > RESULT_LIMIT {
            list = list.child(
                caption("仅显示前 40 项，继续输入可缩小范围")
                    .p_2()
                    .text_size(px(11.)),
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
                                .aria_label("搜索工作项或编号")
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
                search_panel(width).child(list).child(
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
