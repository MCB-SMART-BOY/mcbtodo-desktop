//! The week uses one time scale for hit testing and previews. Month drops
//! preserve the existing local start. Both go through the same checks.
//! A drag carries only what was visible when it started. Recheck against the
//! current board on release. Parallel appointments are valid placements.
use super::*;
use gpui_kit::{Pixels, Point, WeakEntity, rgba};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum EventKind {
    Week(TimeBlock),
    Month(TimeBlock),
    Due,
    Pending,
}

#[derive(Clone)]
pub(super) struct DragBlock {
    context: DraftContext,
    zone: Tz,
    mode: Mode,
    id: Id,
    title: String,
    previous: Option<TimeBlock>,
    // Only a block drawn on a specific day has a grab position. A list
    // entry or an unscheduled chip still places its start under the cursor.
    day: Option<NaiveDate>,
}

impl DragBlock {
    fn current(&self, app: &Workbench) -> bool {
        !app.lost_access()
            && self.context == DraftContext::new(&app.shown)
            && self.zone == app.shown.zone
            && self.mode == app.nav.mode
    }
}

struct Preview {
    app: WeakEntity<Workbench>,
    source: DragBlock,
    offset: Point<Pixels>,
    edge: Option<(i8, std::time::Instant)>,
}

impl Preview {
    // A short dwell lets the pointer cross the edge without losing the
    // target. Continue scrolling while held, even without mouse movement.
    fn scroll_edge(&mut self, scroll: &ScrollHandle, unit: f32, w: &mut Window) {
        let bounds = scroll.bounds();
        let y = w.mouse_position().y;
        let step = if y < bounds.top() + px(10.) {
            1
        } else if y >= bounds.bottom() - px(10.) {
            -1
        } else {
            self.edge = None;
            return;
        };
        let old = scroll.offset().y;
        let next = (old + px(step as f32 * unit / 4.)).clamp(-scroll.max_offset().y, px(0.));
        if next == old {
            return;
        }
        let now = std::time::Instant::now();
        match self.edge {
            Some((dir, at)) if dir == step && at <= now => {
                self.edge = Some((step, now + Duration::from_millis(100)));
                let scroll = scroll.clone();
                w.on_next_frame(move |w, cx| {
                    if cx.has_active_drag() && scroll.offset().y == old && w.mouse_position().y == y
                    {
                        scroll.set_offset(point(px(0.), next));
                        w.refresh();
                    }
                });
            }
            Some((dir, _)) if dir == step => (),
            _ => self.edge = Some((step, now + Duration::from_millis(450))),
        }
        w.request_animation_frame();
    }
}

#[derive(Debug, PartialEq)]
struct Slot {
    date: NaiveDate,
    minute: u32,
    pointer_minute: u32,
    origin: Point<Pixels>,
    width: f32,
}

fn hit(
    mode: Mode,
    date: NaiveDate,
    bounds: gpui_kit::Bounds<Pixels>,
    scroll: Pixels,
    pointer: Point<Pixels>,
    unit: f32,
    zone: Tz,
) -> Option<Slot> {
    if mode != Mode::Week
        || !bounds.contains(&pointer)
        || pointer.x >= bounds.right()
        || pointer.y >= bounds.bottom()
    {
        return None;
    }
    let available = bounds.size.width.to_f64() as f32;
    let gutter = WEEK_AXIS;
    let visible = timeline_days(available, date);
    let width = (available - gutter) / visible.len() as f32;
    if width <= 0. || unit <= 0. {
        return None;
    }
    let origin = bounds.origin + point(px(gutter), scroll);
    let local = pointer - origin;
    let day = (local.x.to_f64() as f32 / width).floor();
    let half = (local.y.to_f64() as f32 / (unit / 2.)).floor();
    if !(0. ..visible.len() as f32).contains(&day) || half < 0. {
        return None;
    }
    let date =
        monday(date).checked_add_days(chrono::Days::new((visible.start + day as usize) as u64))?;
    let day_axis = DayAxis::new(date, zone)?;
    let elapsed = half as u32 * 30;
    if elapsed >= day_axis.minutes {
        return None;
    }
    let minute = day_axis.local(elapsed).num_seconds_from_midnight() / 60;
    let offset = (f32::from(local.y) * 60. / unit - elapsed as f32).clamp(0., 29.);
    Some(Slot {
        date,
        minute,
        pointer_minute: minute + offset as u32,
        origin: origin + point(px(day * width), px(half * unit / 2.)),
        width,
    })
}

fn initial_offset(first: Option<u32>, work_start: u32, unit: f32) -> f32 {
    // Leave an hour of context before the first appointment. An empty week
    // opens at the configured start, keeping the first timestamp visible.
    match first {
        Some(minute) => (minute / 60).saturating_sub(1) as f32 * unit,
        None => (work_start as f32 * unit / 60. - 10.).max(0.),
    }
}

impl Slot {
    fn drop_minute(&self, source: &DragBlock) -> u32 {
        if source.day.is_some() {
            self.pointer_minute
        } else {
            self.minute
        }
    }
}

// Snap the movement, not the original start. This keeps e.g. 09:15 and
// lets the user grab the second half of a block that crosses midnight.
fn shifted_start(
    start: chrono::NaiveDateTime,
    grab: chrono::NaiveDateTime,
    target: chrono::NaiveDateTime,
) -> Option<chrono::NaiveDateTime> {
    let steps = ((target - grab).num_minutes() as f64 / 30.).round() as i64;
    start.checked_add_signed(TimeDelta::try_minutes(steps * 30)?)
}

// The hit area already identifies an instant, including during a repeated
// hour. Preserve that instant while using the SDK's elapsed-duration policy.
fn selected_block(local: DateTime<Tz>, previous: Option<TimeBlock>) -> Option<TimeBlock> {
    place_block(local.naive_utc(), previous, chrono_tz::UTC)
}

fn civil_start(
    date: NaiveDate,
    minute: Option<u32>,
    previous: Option<TimeBlock>,
    zone: Tz,
) -> Option<chrono::NaiveDateTime> {
    match minute {
        Some(m) => date.and_hms_opt(m / 60, m % 60, 0),
        None => Some(date.and_time(previous?.start.with_timezone(&zone).time())),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PlacementHint {
    Normal,
    Parallel,
    OutsideHours,
    TimingRisk,
}

impl PlacementHint {
    fn label(self, title: &str) -> &str {
        match self {
            Self::Normal => title,
            Self::Parallel => "并行安排",
            Self::OutsideHours => "偏好时段外",
            Self::TimingRisk => "依赖或截止风险",
        }
    }

    // A click proposes a time. A deliberate drag places the appointment,
    // including during a parallel event or outside the preferred hours.
    fn needs_editor(self, dragged: bool) -> bool {
        !dragged || self == Self::TimingRisk
    }
}

impl Render for Preview {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let pointer = w.mouse_position();
        // GPUI anchors the drag view at the source. Keep its label beside the
        // pointer even if the original row was wider than the target column.
        let offset = self.offset - pointer;
        let mut view = div().size(px(1.)).relative();
        let mut tint = colors().accent;
        let mut label = None;
        let mut prefix = String::new();
        let mut pos = pointer + point(px(14.), px(12.));
        if let Some(app) = self.app.upgrade() {
            let app = app.read(cx);
            if !self.source.current(app) {
                tint = colors().red;
                label = Some("日程已更新，请重新拖动");
            } else if let Some(slot) = app.slot_at(pointer) {
                self.scroll_edge(&app.week_scroll, app.hour_height(), w);
                let desk = &app.shown;
                let previous = self.source.previous;
                if let Some(at) = app.drop_start(
                    &self.source,
                    slot.date,
                    Some(slot.drop_minute(&self.source)),
                    previous,
                ) && let Some(block) = place_block(at, previous, desk.zone)
                    && let Some((begin, end)) = project_minutes(block, slot.date, desk.zone)
                {
                    let hint = app.placement_hint(self.source.id, block);
                    let unit = app.hour_height();
                    let (y, height) = event_bounds(begin, end, unit);
                    let start = app.week_scroll.bounds().top() + app.week_scroll.offset().y + px(y);
                    let bounds = app.week_scroll.bounds();
                    let top = start.max(bounds.top());
                    let height = ((start + px(height)).min(bounds.bottom()) - top).max(px(0.));
                    let from = block.start.with_timezone(&desk.zone);
                    let to = block.end.with_timezone(&desk.zone);
                    let when = if from.date_naive() != to.date_naive() {
                        format!("{}–{}", from.format("%m/%d %R"), to.format("%m/%d %R"))
                    } else {
                        agenda::time_label(desk, block)
                    };
                    prefix = format!("{when}  ·  ");
                    label = Some(hint.label(&self.source.title));
                    if hint == PlacementHint::TimingRisk {
                        tint = colors().amber;
                    }
                    let viewport = bounds;
                    let left = slot.origin.x.max(viewport.left() + px(WEEK_AXIS));
                    let right = (slot.origin.x + px(slot.width)).min(viewport.right());
                    view = view.child(
                        div()
                            .absolute()
                            .top(top + offset.y)
                            .left(left + offset.x)
                            .w((right - left).max(px(0.)))
                            .h(height)
                            .border_1()
                            .overflow_hidden()
                            .rounded_md()
                            .border_color(rgb(tint))
                            .bg(rgba(tint << 8 | 0x44)),
                    );
                    pos = point(slot.origin.x, slot.origin.y - px(34.));
                } else {
                    tint = colors().red;
                    label = Some("此时刻不存在或有歧义");
                }
            }
        }
        let width = px(225.);
        let max = w.viewport_size();
        let left = pos.x.min(max.width - width - px(4.)).max(px(4.));
        let top = pos.y.min(max.height - px(38.)).max(px(4.));
        view.child(
            div()
                .absolute()
                .left(left + offset.x)
                .top(top + offset.y)
                .w(width)
                .px_2()
                .py_1()
                .rounded_md()
                .shadow(crate::components::flyout_shadow())
                .bg(rgb(tint))
                .text_color(rgb(colors().bg))
                .text_size(px(13.))
                .truncate()
                .child(crate::reading::decorated(
                    &prefix,
                    label.unwrap_or(&self.source.title),
                    "",
                )),
        )
    }
}

// A missed block still has a time. Keep it on the grid and in the review
// list, not in the tray for work that has never been assigned a slot.
pub(super) fn pending(rows: &[Row]) -> Vec<&Row> {
    let mut work: Vec<_> = rows.iter().filter(|r| navigation::unscheduled(r)).collect();
    work.sort_by_key(|r| (r.item.due.is_none(), r.item.due, !r.ready));
    work
}

impl Workbench {
    fn can_add_slot(&self) -> bool {
        self.nav.mode == Mode::Week
            && self.enabled(Task::Add)
            && self.can_write()
            && !self.shown.confirm
            && !self.lost_access()
    }

    fn open_slot(
        &mut self,
        local: DateTime<Tz>,
        selected: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if selected
            && let Some(r) = self.placement_selection()
            && let Some(block) = selected_block(local, self.selected_segment(r))
        {
            self.offer_placement(r.item.id, block, self.selected_segment(r), false, w, cx);
        } else if self.can_add_slot()
            && !selected
            && let Some(at) = selected_block(local, None)
        {
            self.edit(
                "新工作",
                FormKind::AddAt(at),
                &FormValue::Text(String::new()),
                w,
                cx,
            );
        } else {
            self.show_date(local.date_naive(), w, cx);
        }
    }

    fn placement_hint(&self, id: Id, block: TimeBlock) -> PlacementHint {
        let zone = self.shown.zone;
        if !self.time_limits(id, &[], false).allows(block, zone) {
            PlacementHint::TimingRisk
        } else if self.calendar_items().occupied(id, block) {
            PlacementHint::Parallel
        } else if !self.preference_layers.hours().contains(block, zone) {
            PlacementHint::OutsideHours
        } else {
            PlacementHint::Normal
        }
    }

    fn placement_selection(&self) -> Option<&Row> {
        self.selected()
            .filter(|r| self.nav.calendar_details == CalendarDetails::Work && self.can_place(r))
    }

    pub(in crate::desk::ui) fn can_place(&self, r: &Row) -> bool {
        self.page == Page::Board
            && !self.nav.preview(r.item.id)
            && self.week_matches(r)
            && r.item.status.is_active()
            && !r.item.inbox
            && self.can_write()
            && !self.nav.multi
            && !self.shown.confirm
            && !self.lost_access()
            && self.offline.is_none()
            && self.form.is_none()
            && self.shown.can_write_work()
    }

    fn drop_start(
        &self,
        dragged: &DragBlock,
        date: NaiveDate,
        minute: Option<u32>,
        previous: Option<TimeBlock>,
    ) -> Option<chrono::NaiveDateTime> {
        let zone = self.shown.zone;
        let target = civil_start(date, minute, previous, zone)?;
        let Some(day) = dragged.day else {
            return Some(target);
        };
        let start = previous?.start.with_timezone(&zone).naive_local();
        let grab = if minute.is_some() {
            let (id, at) = self.panels.week_grab?;
            if id != dragged.id || at.date() != day {
                return None;
            }
            at
        } else {
            day.and_time(start.time())
        };
        shifted_start(start, grab, target)
    }

    pub(super) fn drop_slot(
        &mut self,
        dragged: &DragBlock,
        date: NaiveDate,
        minute: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !dragged.current(self) {
            self.error = Some("工作区已变化，请核对时间后再移动。".into());
            cx.notify();
            return;
        }
        let id = dragged.id;
        let Some(r) = self
            .agenda_rows()
            .iter()
            .find(|r| r.item.id == id && self.can_place(r))
        else {
            self.error = Some("当前无法改期，请核对工作状态后重新拖动。".into());
            cx.notify();
            return;
        };
        let previous = dragged.previous;
        if previous.is_some_and(|b| !r.item.blocks().any(|current| current == b)) {
            self.error = Some("原时段已变化，请重新选择。".into());
            cx.notify();
            return;
        }
        let Some(at) = self.drop_start(dragged, date, minute, previous) else {
            self.error = Some("没有找到原来的时间位置，请重新拖动。".into());
            cx.notify();
            return;
        };
        if previous.is_some_and(|b| b.start.with_timezone(&self.shown.zone).naive_local() == at) {
            return;
        }
        let Some(block) = place_block(at, previous, self.shown.zone) else {
            self.select(id, cx);
            self.edit(
                "指定新时段",
                FormKind::Segment(previous),
                &FormValue::Time(at.format("%F %T").to_string(), String::new()),
                window,
                cx,
            );
            self.error = Some("这个本地时间不存在或有两种偏移，请明确指定时间和偏移。".into());
            cx.notify();
            return;
        };
        self.offer_placement(id, block, previous, true, window, cx);
    }

    fn offer_placement(
        &mut self,
        id: Id,
        block: TimeBlock,
        previous: Option<TimeBlock>,
        dragged: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let multi = self
            .shown
            .view
            .rows
            .iter()
            .any(|r| r.item.id == id && !r.item.extra_blocks.is_empty());
        if multi && previous.is_none() {
            self.error = Some("这项工作有多个时段，请先点选要移动的原时段。".into());
            cx.notify();
            return;
        }
        if self.placement_hint(id, block).needs_editor(dragged) {
            self.select(id, cx);
            self.edit(
                if previous.is_some() {
                    "移动时段"
                } else {
                    "安排时间"
                },
                if multi {
                    FormKind::Segment(previous)
                } else {
                    FormKind::Schedule
                },
                &FormValue::schedule(&self.shown, Some(block)),
                window,
                cx,
            );
        } else {
            if multi {
                self.nav.calendar_details = CalendarDetails::Work;
                self.select(id, cx);
                self.submit(
                    Source::Segment(segments::Edit {
                        item: id,
                        context: Box::new(DraftContext::new(&self.shown)),
                        from: previous,
                        to: Some(block),
                    }),
                    window,
                    cx,
                );
            } else {
                self.place_event(id, block, window, cx);
            }
        }
    }

    pub(in crate::desk::ui) fn draggable(
        &self,
        card: Stateful<Div>,
        row: &Row,
        previous: Option<TimeBlock>,
        day: Option<NaiveDate>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.can_place(row) || (self.nav.mode == Mode::Month && row.item.block.is_none()) {
            return card;
        }
        let source = DragBlock {
            context: DraftContext::new(&self.shown),
            zone: self.shown.zone,
            mode: self.nav.mode,
            id: row.item.id,
            title: row.item.title.clone(),
            previous,
            day,
        };
        let id = source.id;
        let card = if day.is_some() && self.nav.mode == Mode::Week {
            // GPUI's drag callback runs after crossing the movement threshold.
            // Capture the actual press before a fast gesture can skip a slot.
            card.on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(move |app, e: &gpui_kit::MouseDownEvent, _, _| {
                    app.panels.week_grab = app.slot_at(e.position).and_then(|slot| {
                        let minute = slot.pointer_minute;
                        Some((id, slot.date.and_hms_opt(minute / 60, minute % 60, 0)?))
                    });
                }),
            )
        } else {
            card
        };
        let app = cx.weak_entity();
        card.cursor_grab()
            .on_drag(source, move |source, offset, _, cx| {
                cx.new(|_| Preview {
                    source: source.clone(),
                    edge: None,
                    offset,
                    app: app.clone(),
                })
            })
    }

    pub(super) fn event_button(
        &self,
        row: &Row,
        date: NaiveDate,
        kind: EventKind,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let key = match kind {
            EventKind::Week(_) => "week-event",
            EventKind::Month(_) => "month-event",
            EventKind::Due => "deadline",
            EventKind::Pending => "pending",
        };
        let id = row.item.id;
        // Each occurrence owns its geometry, including month cells and overlapping lanes.
        let anchor = std::rc::Rc::new(std::cell::Cell::new(None));
        let measured = anchor.clone();
        let probe = gpui_kit::canvas(
            move |mut bounds, window, _| {
                if cfg!(target_os = "android") {
                    bounds.origin -= window.fully_visible_bounds().origin;
                }
                measured.set(Some(bounds));
            },
            |_, _, _, _| (),
        )
        .absolute()
        .inset_0()
        .size_full();
        let card = column()
            .child(probe)
            .id(match kind {
                EventKind::Week(b) | EventKind::Month(b) => {
                    format!("{key}-{date}-{id}-{}", b.start)
                }
                _ => format!("{key}-{date}-{id}"),
            })
            .overflow_hidden()
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                let source = match kind {
                    EventKind::Week(b) | EventKind::Month(b) => Some(b),
                    _ => None,
                };
                app.open_appointment(id, date, source, anchor.get(), w, cx);
            }));
        match kind {
            EventKind::Due => card,
            EventKind::Pending => self.draggable(card, row, None, None, cx),
            EventKind::Week(b) | EventKind::Month(b) => {
                self.draggable(card, row, Some(b), Some(date), cx)
            }
        }
    }

    fn slot_at(&self, pointer: Point<Pixels>) -> Option<Slot> {
        let scroll = &self.week_scroll;
        hit(
            self.nav.mode,
            self.shown.view.date,
            scroll.bounds(),
            scroll.offset().y,
            pointer,
            self.hour_height(),
            self.shown.zone,
        )
    }

    pub(super) fn timeline(
        &self,
        days: &[Day],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let unit = self.hour_height();
        let axis = WEEK_AXIS;
        let col_width = (width - axis) / days.len() as f32;
        let length = days
            .iter()
            .filter_map(|d| d.axis.map(|a| a.minutes))
            .max()
            .unwrap_or(1440);
        let hours = self.preference_layers.hours();
        let scroll = &self.week_scroll;
        if scroll.bounds().size.height == px(0.) && scroll.offset().y == px(0.) {
            let first = days
                .iter()
                .filter_map(|d| d.events.first())
                .map(|e| e.start)
                .min();
            scroll.set_offset(point(px(0.), px(-initial_offset(first, hours.start, unit))));
        }
        let view_top = -f32::from(scroll.offset().y);
        let ruler = column()
            .absolute()
            .left_0()
            .top_0()
            .h_full()
            .occlude()
            .bg(rgb(colors().panel))
            .w(px(axis))
            .flex_none()
            .children((0..24).map(|hour| {
                // Center the label on the rule, except where it would be clipped
                // at the top of the viewport. The grid and drag targets stay put.
                let y = hour as f32 * unit;
                let top = if (y - view_top).abs() < 7.75 {
                    view_top
                } else {
                    (y - 7.75).max(0.)
                };
                caption(format!("{hour:02}:00"))
                    .absolute()
                    .right(px(7.))
                    .top(px(top))
                    .line_height(px(15.5))
                    .text_size(px(10.))
                    .text_color(rgb(colors().muted))
            }));
        let measured = scroll.clone();
        let hours_on_screen = crate::appearance::preferences().week_hours();
        let previous_height = f32::from(measured.bounds().size.height);
        // The scroll handle is populated during GPUI prepaint. Re-render
        // once after layout if the actual viewport differs from the previous
        // measurement, including on first open without any user input.
        let probe = gpui_kit::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let height = f32::from(measured.bounds().size.height);
                if height > 0.
                    && hours_on_screen.is_some()
                    && (week_unit(height, hours_on_screen) != unit || height != previous_height)
                {
                    window.request_animation_frame();
                }
            },
        )
        .absolute()
        .size_full();
        let mut timeline = row()
            .relative()
            .gap_0()
            .items_stretch()
            .w_full()
            .h(px(length as f32 * unit / 60.))
            .flex_none()
            .child(probe)
            .child(div().w(px(axis)).flex_none());
        let place = self.placement_selection().is_some();
        let add = self.can_add_slot();
        let now = Utc::now().with_timezone(&self.shown.zone);
        for day in days {
            let date = day.date;
            let mut col = column()
                .relative()
                .flex_1()
                .min_w_0()
                .bg(rgb(colors().panel))
                .border_l_1()
                .border_color(rgb(colors().grid_minor));
            let Some(day_axis) = day.axis else {
                timeline = timeline.child(col.child(caption("本地无此日期")));
                continue;
            };
            for half in 0..day_axis.minutes.div_ceil(30) {
                let elapsed = half * 30;
                let local = day_axis.local(elapsed);
                let minute = local.num_seconds_from_midnight() / 60;
                let shifted = day_axis.minutes != 1440;
                let mut slot = div()
                    .id(("slot", half as usize))
                    .group("calendar-slot")
                    .h(px(unit * (day_axis.minutes - elapsed).min(30) as f32 / 60.))
                    .flex_none();
                // Draw one rule per hour. Each half still has an independent
                // hit area, including both copies of a repeated civil hour.
                if !half.is_multiple_of(2) {
                    slot = slot.border_b_1().border_color(rgb(colors().rule));
                }
                slot = slot
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                        app.open_slot(local, e.modifiers().shift, w, cx)
                    }));
                // The common ruler shows ordinary days. A transition day
                // carries its own local clock, including the repeated offset.
                let label = if shifted {
                    local.format("%R %:z").to_string()
                } else {
                    hhmm(minute)
                };
                if shifted && half.is_multiple_of(2) {
                    slot = slot.child(
                        caption(label.clone())
                            .absolute()
                            .left(px(5.))
                            .text_size(px(11.))
                            .line_height(px(14.))
                            .text_color(rgb(colors().muted))
                            .group_hover(
                                "calendar-slot",
                                move |s| if add { s.invisible() } else { s },
                            ),
                    );
                }
                if add {
                    let mut hint = format!("在 {date} {label} 新建工作");
                    if place {
                        hint.push_str("\nShift + 单击可为当前选中的工作排期");
                    }
                    slot = slot
                        .aria_label(hint.clone())
                        .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                        .child(
                            caption(if col_width < 76. || shifted {
                                label
                            } else {
                                format!("＋ {label} 新建")
                            })
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .truncate()
                            .pl_1()
                            .text_color(rgb(colors().accent))
                            .invisible()
                            .group_hover("calendar-slot", |s| s.visible()),
                        );
                }
                col = col.child(slot);
            }
            if day_axis.minutes < length {
                col = col.child(div().flex_1().bg(rgb(colors().soft)));
            }
            // Appointments cover the rule, leaving the minute dot at the edge.
            let now_y = (date == now.date_naive())
                .then(|| day_axis.minute(now.to_utc()) as f32 * unit / 60.);
            if let Some(y) = now_y {
                col = col.child(
                    div()
                        .absolute()
                        .top(px(y))
                        .left_0()
                        .w_full()
                        .h(px(1.))
                        .bg(rgb(colors().accent)),
                );
            }
            let mut overflow = Vec::new();
            let mut previous = 0;
            for (i, event) in day.events.iter().enumerate() {
                let lanes = Lanes::for_column(col_width, event.width);
                if event.lane < lanes.visible {
                    let next = day
                        .events
                        .get(i + 1)
                        .map_or(day_axis.minutes, |next| next.start);
                    let limits = event_limits(event, previous, next, day_axis.minutes, unit);
                    col = col.child(self.week_event(date, event, col_width, lanes, limits, cx));
                } else {
                    More::push(&mut overflow, event);
                }
                previous = previous.max(event.visual_end());
            }
            for group in overflow {
                col = col.child(self.more_events(date, group, cx));
            }
            if let Some(y) = now_y {
                col = col.child(
                    div()
                        .absolute()
                        .top(px(y - 2.))
                        .left_0()
                        .size(px(5.))
                        .rounded_full()
                        .bg(rgb(colors().accent)),
                );
            }
            timeline = timeline.child(col.id(format!("time-col-{date}")));
        }
        // One target covers empty and occupied slots alike.
        crate::components::pane::scroll("timeline")
            .track_scroll(scroll)
            .on_drop(cx.listener(|app, item: &DragBlock, w, cx| {
                if let Some(slot) = app.slot_at(w.mouse_position()) {
                    app.drop_slot(item, slot.date, Some(slot.drop_minute(item)), w, cx)
                }
            }))
            .child(timeline.child(ruler))
            .children(self.to_schedule(width, cx))
    }

    pub(super) fn to_schedule(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.shown;
        let mut work = pending(self.agenda_rows());
        work.retain(|r| self.week_matches(r));
        if work.is_empty() {
            return None;
        }
        let total = work.len();
        let mut heading = row()
            .justify_between()
            .child(title("待安排").text_size(px(13.)));
        let mut tags = row().gap(px(8.)).flex_wrap();
        // Bound initial layout work in very large workspaces. The heading
        // opens the full filtered list, even when all chips fit.
        let limit = if self.page == Page::Board { 24 } else { total };
        for item in work.into_iter().take(limit) {
            let due = item.item.due;
            let urgent = due.is_some_and(|date| date <= desk.view.date);
            let mut hint = self.appointment_note(item);
            if self.can_place(item) {
                hint.push_str(if self.nav.mode == Mode::Month {
                    "\n点击查看详情，可在周历中拖动排期"
                } else {
                    "\n可拖到周历"
                });
            }
            tags = tags.child(
                self.event_button(item, desk.view.date, EventKind::Pending, cx)
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .max_w(px((width - 34.).min(300.)))
                    .flex_none()
                    .h(px(30.))
                    .justify_center()
                    .px_2()
                    .rounded_md()
                    .border_1()
                    .border_color(rgb(colors().border))
                    .bg(rgb(colors().panel))
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .text_size(px(12.))
                    .text_color(rgb(if urgent {
                        colors().amber
                    } else {
                        colors().subtle
                    }))
                    .child(
                        div()
                            .size(px(11.))
                            .flex_none()
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(colors().muted)),
                    )
                    .tooltip(move |w, cx| hover_work(&hint).build(w, cx))
                    .child(
                        div()
                            .truncate()
                            .child(crate::reading::inline(&item.item.title)),
                    ),
            );
        }
        if self.page == Page::Board && !self.nav.multi && self.form.is_none() && !self.shown.confirm
        {
            heading = heading.child(
                control("all-unscheduled")
                    .h(px(26.))
                    .text_size(px(12.))
                    .text_color(rgb(colors().accent))
                    .child(format!("全部 {total}"))
                    .child(icon(Icon::Right, colors().accent))
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.set_mode(Mode::Items, w, cx);
                        if app.nav.mode == Mode::Items {
                            app.nav.filter = Filter::Unscheduled;
                            app.clear_search(w, cx);
                        }
                    })),
            );
        }
        Some(
            column()
                .flex_none()
                .border_t_1()
                .border_color(rgb(colors().border))
                .gap(px(9.))
                .px(px(17.))
                .py(px(14.))
                .child(heading)
                .child(tags),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Bounds, size};
    const HOUR: f32 = 48.;

    #[test]
    fn repeated_hour_slots_retain_their_own_offset_through_the_editor() {
        let mut desk = crate::desk::tests::desk();
        desk.zone = chrono_tz::America::New_York;
        let date = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let axis = DayAxis::new(date, desk.zone).unwrap();
        let blocks = [90, 150].map(|minute| {
            let local = axis.local(minute);
            assert_eq!(local.format("%H:%M").to_string(), "01:30");
            let block = selected_block(local, None).unwrap();
            assert_eq!(block.end - block.start, TimeDelta::hours(1));
            let FormValue::Time(start, end) = FormValue::schedule(&desk, Some(block)) else {
                panic!("expected time fields")
            };
            assert_eq!(
                schedule_value(&start, &end, date, desk.zone).unwrap(),
                block
            );
            block
        });
        assert_eq!(blocks[0].end, blocks[1].start);
    }

    #[test]
    fn parallel_and_outside_hours_are_advisory_on_drop() {
        for hint in [
            PlacementHint::Normal,
            PlacementHint::Parallel,
            PlacementHint::OutsideHours,
        ] {
            assert!(!hint.needs_editor(true));
            assert!(hint.needs_editor(false));
        }
        assert!(PlacementHint::TimingRisk.needs_editor(true));
        assert_eq!(PlacementHint::Parallel.label("阅读"), "并行安排");
    }

    #[test]
    fn first_event_and_empty_week_use_the_same_measured_grid_as_drop_targets() {
        let date = "2026-12-21".parse().unwrap();
        for height in [420., 589., 1280.] {
            let unit = week_unit(height, Some(8));
            let bounds = Bounds::new(point(px(0.), px(80.)), size(px(890.), px(height)));
            for (first, minute) in [(Some(420), 420), (None, 510)] {
                let offset = initial_offset(first, 510, unit);
                let at = |y| {
                    hit(
                        Mode::Week,
                        date,
                        bounds,
                        px(-offset),
                        point(px(116.), px(y)),
                        unit,
                        chrono_tz::UTC,
                    )
                };
                let top = 80. + if first.is_some() { unit } else { 10. };
                assert_eq!(at(top - 1.).unwrap().minute, minute - 30);
                assert_eq!(at(top).unwrap().minute, minute);
                assert_eq!(at(top + unit / 2.).unwrap().minute, minute + 30);
            }
            assert_eq!(initial_offset(Some(0), 510, unit), 0.);
        }
    }

    #[test]
    fn scroll_and_day_boundaries_use_the_same_half_hour_in_preview_and_drop() {
        let date = "2026-12-16".parse().unwrap();
        let bounds = Bounds::new(point(px(30.), px(90.)), size(px(764.), px(200.)));
        let scroll = px(-HOUR * 8.);
        let at = |mode, x, y| {
            hit(
                mode,
                date,
                bounds,
                scroll,
                point(px(x), px(y)),
                HOUR,
                chrono_tz::UTC,
            )
        };
        // Column edges follow the same gutter as the day header.
        let col = (764. - WEEK_AXIS) / 7.;
        let x0 = 30. + WEEK_AXIS;
        let mid = |i| x0 + (i as f32 + 0.5) * col;
        assert_eq!(at(Mode::Week, mid(0), 89.), None);
        assert_eq!(at(Mode::Week, mid(0), 90.).unwrap().minute, 8 * 60);
        assert_eq!(at(Mode::Week, mid(1), 113.).unwrap().minute, 8 * 60);
        assert_eq!(at(Mode::Week, mid(1), 114.).unwrap().minute, 8 * 60 + 30);
        assert_eq!(at(Mode::Week, x0 - 1., 110.), None);
        assert_eq!(at(Mode::Week, x0, 110.).unwrap().date, monday(date));
        assert_eq!(at(Mode::Week, mid(2), 114.).unwrap().date, date);
        assert_eq!(
            at(Mode::Week, 793., 111.).unwrap().date,
            monday(date) + TimeDelta::days(6)
        );
        assert_eq!(at(Mode::Week, 794., 111.), None);
        assert_eq!(at(Mode::Week, mid(0), 291.), None);
        assert_eq!(at(Mode::Month, mid(0), 111.), None);
        let compact = |y| {
            hit(
                Mode::Week,
                date,
                bounds,
                px(-MIN_HOUR * 7.),
                point(px(mid(0)), px(y)),
                MIN_HOUR,
                chrono_tz::UTC,
            )
            .unwrap()
        };
        assert_eq!(compact(105.).minute, 420);
        assert_eq!(compact(106.).minute, 450);
        assert_eq!(compact(121.).minute, 480);
    }

    #[test]
    fn week_hit_resolves_the_selected_day_or_all_seven_across_new_year() {
        let date = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let first = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        for width in [
            390.,
            490.,
            WEEK_BREAKPOINT - 1.,
            WEEK_BREAKPOINT,
            629.,
            630.,
            926.,
        ] {
            let bounds = Bounds::new(point(px(17.), px(42.)), size(px(width), px(520.)));
            let column = (width - WEEK_AXIS) / if width < WEEK_BREAKPOINT { 1. } else { 7. };
            for i in 0..7 {
                let x = 17. + WEEK_AXIS + (i as f32 + 0.5) * (width - WEEK_AXIS) / 7.;
                let slot = hit(
                    Mode::Week,
                    date,
                    bounds,
                    px(-7. * MIN_HOUR),
                    point(px(x), px(42. + 15.5 * MIN_HOUR)),
                    MIN_HOUR,
                    chrono_tz::UTC,
                )
                .unwrap();
                assert_eq!(
                    slot.date,
                    if width < WEEK_BREAKPOINT {
                        date
                    } else {
                        first + TimeDelta::days(i)
                    }
                );
                assert_eq!(slot.minute, 22 * 60 + 30);
                assert_eq!(slot.width, column);
            }
        }
    }

    #[test]
    fn zoom_dpi_and_scrolling_keep_hit_test_in_day_and_half_hour() {
        let date = "2026-12-21".parse().unwrap();
        for dpi in [1., 1.25, 1.5, 2.] {
            let width = 935. / dpi;
            let height = 489. / dpi;
            let x = 63. / dpi;
            let y = 127. / dpi;
            let bounds = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
            for choice in [None, Some(6), Some(7), Some(8), Some(10), Some(12)] {
                let unit = week_unit(height, choice);
                let visible = timeline_days(width, date);
                let col = (width - WEEK_AXIS) / visible.len() as f32;
                for half in [0, 17, 47] {
                    let top = half as f32 * unit / 2.;
                    let scroll = (top - height / 2.).clamp(0., unit * 24. - height);
                    for (i, day) in visible.clone().enumerate() {
                        let left = x + WEEK_AXIS + i as f32 * col;
                        let pointer = point(px(left + col / 2.), px(y + top - scroll + unit / 4.));
                        let slot = hit(
                            Mode::Week,
                            date,
                            bounds,
                            px(-scroll),
                            pointer,
                            unit,
                            chrono_tz::UTC,
                        )
                        .unwrap();
                        assert_eq!(slot.date, date + TimeDelta::days(day as i64));
                        assert_eq!(slot.minute, half * 30);
                        assert!((f32::from(slot.origin.y) - (y + top - scroll)).abs() < 0.001);
                        assert!((f32::from(slot.origin.x) - left).abs() < 0.001);
                    }
                }
            }
        }
    }

    #[test]
    fn dst_hit_targets_skip_missing_clocks_and_include_the_twenty_fifth_hour() {
        let zone = chrono_tz::America::New_York;
        let bounds = Bounds::new(point(px(0.), px(0.)), size(px(904.), px(26. * HOUR)));
        let at = |date, hour: f32| {
            hit(
                Mode::Week,
                date,
                bounds,
                px(0.),
                point(px(860.), px(hour * HOUR)),
                HOUR,
                zone,
            )
            .map(|slot| slot.minute)
        };
        let autumn = "2026-11-01".parse().unwrap();
        assert_eq!(at(autumn, 1.5), Some(90));
        assert_eq!(at(autumn, 2.5), Some(90));
        assert_eq!(at(autumn, 24.5), Some(1410));
        assert_eq!(at(autumn, 25.), None);
        let spring = "2026-03-08".parse().unwrap();
        assert_eq!(at(spring, 1.5), Some(90));
        assert_eq!(at(spring, 2.), Some(180));
        assert_eq!(at(spring, 22.5), Some(1410));
        assert_eq!(at(spring, 23.), None);
    }

    #[test]
    fn moving_a_continuation_preserves_the_grabbed_day_and_off_grid_minutes() {
        let at = |day, h, m| {
            NaiveDate::from_ymd_opt(2026, 12, day)
                .unwrap()
                .and_hms_opt(h, m, 0)
                .unwrap()
        };
        let start = at(19, 23, 15);
        let grab = at(20, 0, 37);
        assert_eq!(shifted_start(start, grab, grab), Some(start));
        assert_eq!(shifted_start(start, grab, at(20, 0, 39)), Some(start));
        assert_eq!(
            shifted_start(start, grab, at(21, 0, 37)),
            Some(at(20, 23, 15))
        );
        assert_eq!(
            shifted_start(start, grab, at(20, 1, 10)),
            Some(at(19, 23, 45))
        );
        assert_eq!(
            shifted_start(start, grab, at(19, 23, 34)),
            Some(at(19, 22, 15))
        );
    }

    #[test]
    fn month_drops_preserve_local_clock_and_duration_but_week_sets_a_new_time() {
        let zone = chrono_tz::America::New_York;
        let source = TimeBlock {
            start: "2026-10-31T11:15:00Z".parse().unwrap(),
            end: "2026-10-31T12:45:00Z".parse().unwrap(),
        };
        let target = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
        let placement = |date, minute, previous, zone| {
            place_block(civil_start(date, minute, previous, zone)?, previous, zone)
        };
        let month = placement(target, None, Some(source), zone).unwrap();
        assert_eq!(
            month.start,
            "2026-11-01T12:15:00Z".parse::<DateTime<Utc>>().unwrap()
        );
        assert_eq!(month.end - month.start, source.end - source.start);
        assert_eq!(placement(target, None, None, zone), None);
        let week = placement(target, Some(8 * 60 + 30), Some(source), zone).unwrap();
        assert_eq!(clock(week.start, target, zone), 510);
        assert_eq!(week.end - week.start, source.end - source.start);
        assert_eq!(placement(target, Some(90), Some(source), zone), None);
        assert_eq!(
            civil_start(target, Some(90), Some(source), zone),
            target.and_hms_opt(1, 30, 0)
        );
        let gap = NaiveDate::from_ymd_opt(2026, 3, 8).unwrap();
        assert_eq!(placement(gap, Some(150), None, zone), None);
        assert_eq!(
            civil_start(gap, Some(150), None, zone),
            gap.and_hms_opt(2, 30, 0)
        );
    }
}
