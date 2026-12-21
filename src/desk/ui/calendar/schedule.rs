//! The week uses one time scale for hit testing and previews. Month drops
//! preserve the existing local start. Both go through the same checks.
//! A drag carries only what was visible when it started. Recheck against the
//! current board on release. Parallel appointments are valid placements.
use super::*;
use gpui_kit::{Pixels, Point, WeakEntity, rgba};

pub(super) fn axis(width: f32) -> f32 {
    if width < 540. {
        48.
    } else if width < 825. {
        64.
    } else {
        94.
    }
}

#[derive(Clone)]
pub(super) struct DragBlock {
    view_date: NaiveDate,
    zone: Tz,
    mode: Mode,
    id: Id,
    title: String,
    cursor: Cursor,
    scope: Id,
}

impl DragBlock {
    fn current(&self, app: &Workbench) -> bool {
        self.cursor == app.shown.view.cursor
            && self.scope == app.shown.scope
            && self.view_date == app.shown.view.date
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
) -> Option<Slot> {
    if mode != Mode::Week || !bounds.contains(&pointer) {
        return None;
    }
    let available = bounds.size.width.to_f64() as f32;
    let gutter = axis(available);
    let width = (available - gutter) / COLUMNS as f32;
    if width <= 0. || unit <= 0. {
        return None;
    }
    let origin = bounds.origin + point(px(gutter), scroll);
    let local = pointer - origin;
    let day = (local.x.to_f64() as f32 / width).floor();
    let half = (local.y.to_f64() as f32 / (unit / 2.)).floor();
    if !(0. ..COLUMNS as f32).contains(&day) || !(0. ..48.).contains(&half) {
        return None;
    }
    Some(Slot {
        date: monday(date) + TimeDelta::days(day as i64),
        minute: half as u32 * 30,
        origin: origin + point(px(day * width), px(half * unit / 2.)),
        width,
    })
}

fn initial_offset(first: Option<u32>, work_start: u32, unit: f32) -> f32 {
    // Leave the first timestamp fully legible above its hour line.
    (first.unwrap_or(work_start) as f32 * unit / 60. - 10.).max(0.)
}

fn placement(
    date: NaiveDate,
    minute: Option<u32>,
    previous: Option<TimeBlock>,
    zone: Tz,
) -> Option<TimeBlock> {
    let at = match minute {
        Some(m) => date.and_hms_opt(m / 60, m % 60, 0)?,
        None => date.and_time(previous?.start.with_timezone(&zone).time()),
    };
    place_block(at, previous, zone)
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
        let mut tint = colors().blue;
        let mut label = self.source.title.clone();
        let mut pos = pointer + point(px(14.), px(12.));
        if let Some(app) = self.app.upgrade() {
            let app = app.read(cx);
            if !self.source.current(app) {
                tint = colors().red;
                label = "日程已更新，请重新拖动".into();
            } else if let Some(slot) = app.slot_at(pointer) {
                self.scroll_edge(&app.week_scroll, app.hour_height(), w);
                let desk = &app.shown;
                let previous = desk
                    .view
                    .rows
                    .iter()
                    .find(|r| r.item.id == self.source.id)
                    .and_then(|r| r.item.block);
                if let Some(block) = placement(slot.date, Some(slot.minute), previous, desk.zone) {
                    let hint = app.placement_hint(self.source.id, block);
                    let end = clock(block.end, slot.date, desk.zone);
                    let height =
                        (end.saturating_sub(slot.minute) as f32 * app.hour_height() / 60.).max(12.);
                    let bounds = app.week_scroll.bounds();
                    let top = slot.origin.y.max(bounds.top());
                    let height = (slot.origin.y + px(height)).min(bounds.bottom()) - top;
                    label = format!(
                        "{}  ·  {}",
                        agenda::time_label(desk, block),
                        hint.label(&self.source.title)
                    );
                    if hint == PlacementHint::TimingRisk {
                        tint = colors().amber;
                    }
                    let origin = slot.origin + offset;
                    view = view.child(
                        div()
                            .absolute()
                            .top(top + offset.y)
                            .left(origin.x)
                            .w(px(slot.width))
                            .h(height)
                            .border_2()
                            .rounded_md()
                            .border_color(rgb(tint))
                            .bg(rgba(tint << 8 | 0x44)),
                    );
                    pos = point(slot.origin.x, slot.origin.y - px(34.));
                } else {
                    tint = colors().red;
                    label = "此时刻不存在或有歧义".into();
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
                .shadow_md()
                .bg(rgb(tint))
                .text_color(rgb(colors().bg))
                .text_size(px(13.))
                .truncate()
                .child(label),
        )
    }
}

// A missed block still has a time. Keep it on the grid and in the review
// list, not in the tray for work that has never been assigned a slot.
pub(super) fn pending(desk: &Desk) -> Vec<&Row> {
    let mut work: Vec<_> = desk
        .view
        .rows
        .iter()
        .filter(|r| navigation::unscheduled(r))
        .collect();
    work.sort_by_key(|r| (r.item.due.is_none(), r.item.due, !r.ready));
    work
}

impl Workbench {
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
            && self.week_matches(r)
            && r.item.status.is_active()
            && !r.item.inbox
            && self.can_write()
            && !self.nav.multi
            && !self.shown.confirm
            && self.offline.is_none()
            && self.form.is_none()
            && self.shown.can_write_work()
    }

    pub(super) fn drop_slot(
        &mut self,
        dragged: Option<&DragBlock>,
        date: NaiveDate,
        minute: Option<u32>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = if let Some(source) = dragged {
            if !source.current(self) {
                self.error = Some("工作区已变化，请核对时间后再移动。".into());
                cx.notify();
                return;
            }
            source.id
        } else if let Some(r) = self.placement_selection() {
            r.item.id
        } else {
            self.show_date(date, window, cx);
            return;
        };
        let Some(r) = self
            .shown
            .view
            .rows
            .iter()
            .find(|r| r.item.id == id && self.can_place(r))
        else {
            if dragged.is_some() {
                self.error = Some("当前无法改期，请核对工作状态后重新拖动。".into());
                cx.notify();
            }
            return;
        };
        let previous = r.item.block;
        let Some(block) = placement(date, minute, previous, self.shown.zone) else {
            self.error = Some("这个时间不存在或有两种偏移，请在「安排」中指定准确时间。".into());
            cx.notify();
            return;
        };
        if dragged.is_some() && previous == Some(block) {
            return;
        }
        if self
            .placement_hint(id, block)
            .needs_editor(dragged.is_some())
        {
            self.select(id, cx);
            self.nav.hide_details = false;
            self.nav.compact_details = window.viewport_size().width < px(layout::SPLIT);
            self.edit(
                if previous.is_some() {
                    "移动时段"
                } else {
                    "安排时间"
                },
                FormKind::Schedule,
                &FormValue::schedule(&self.shown, Some(block)),
                window,
                cx,
            );
        } else {
            self.place_event(id, block, window, cx);
        }
    }

    pub(in crate::desk::ui) fn draggable(
        &self,
        card: Stateful<Div>,
        row: &Row,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if !self.can_place(row) || (self.nav.mode == Mode::Month && row.item.block.is_none()) {
            return card;
        }
        let source = DragBlock {
            view_date: self.shown.view.date,
            zone: self.shown.zone,
            mode: self.nav.mode,
            id: row.item.id,
            title: row.item.title.clone(),
            scope: self.shown.scope,
            cursor: self.shown.view.cursor.clone(),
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
        key: &'static str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let id = row.item.id;
        let card = column()
            .id(format!("{key}-{date}-{id}"))
            .overflow_hidden()
            .cursor_pointer()
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                app.open_appointment(id, date, w, cx);
            }));
        self.draggable(card, row, cx)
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
        )
    }

    pub(super) fn timeline(
        &self,
        days: &[Day; COLUMNS],
        width: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let desk = &self.shown;
        let unit = self.hour_height();
        let now = Utc::now().with_timezone(&desk.zone);
        let axis = axis(width);
        let col_width = (width - axis) / days.len() as f32;
        let ruler = column()
            .relative()
            .w(px(axis))
            .flex_none()
            .children((0..24).map(|hour| {
                mono(if axis < 44. {
                    format!("{hour:02}")
                } else {
                    format!("{hour:02}:00")
                })
                .absolute()
                .right(px(8.))
                .top(px((hour as f32 * unit - 7.).max(0.)))
                .line_height(px(14.))
                .text_size(px(11.5))
                .text_color(rgb(colors().muted))
            }));
        let scroll = &self.week_scroll;
        let measured = scroll.clone();
        let hours_on_screen = crate::appearance::preferences().week_hours();
        // The scroll handle is populated during GPUI prepaint. Re-render
        // once after layout if the actual viewport differs from the previous
        // measurement, including on first open without any user input.
        let probe = gpui_kit::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let height = f32::from(measured.bounds().size.height);
                if height > 0. && week_unit(height, hours_on_screen) != unit {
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
            .h(px(24. * unit))
            .flex_none()
            .child(probe)
            .child(ruler);
        let place = self.placement_selection().is_some();
        let hours = self.preference_layers.hours();
        for day in days {
            let date = day.date;
            let tint = if date == desk.view.date {
                rgba(colors().blue << 8 | 0x08)
            } else if date.weekday().num_days_from_monday() >= 5 {
                rgba(colors().muted << 8 | 0x08)
            } else {
                rgba(0)
            };
            let mut col = column()
                .relative()
                .flex_1()
                .bg(rgb(colors().bg).blend(tint))
                .border_l_1()
                .border_color(rgb(colors().rule));
            // Shade only the off-hours backdrop. Keep all appointments
            // visible and all 24 hours available for deliberate placement.
            for (a, b) in [(0, hours.start), (hours.end, 1440)] {
                if a < b {
                    col = col.child(
                        div()
                            .absolute()
                            .w_full()
                            .top(px(a as f32 * unit / 60.))
                            .h(px((b - a) as f32 * unit / 60.))
                            .bg(rgba(colors().muted << 8 | 0x14)),
                    );
                }
            }
            for half in 0..48 {
                let minute = half * 30;
                let mut slot = div()
                    .id(("slot", half as usize))
                    .group("calendar-slot")
                    .h(px(unit / 2.))
                    .flex_none();
                slot = slot.border_t_1().border_color(if half % 2 == 0 {
                    rgb(colors().border)
                } else {
                    rgba(colors().muted << 8 | 0x16)
                });
                slot = slot
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.drop_slot(None, date, Some(minute), w, cx)
                    }));
                if place {
                    slot = slot.child(
                        caption(if col_width < 76. {
                            hhmm(minute)
                        } else {
                            format!("＋ {}", hhmm(minute))
                        })
                        .text_size(px(12.))
                        .pl_1()
                        .text_color(rgb(colors().blue))
                        .invisible()
                        .group_hover("calendar-slot", |s| s.visible()),
                    );
                }
                col = col.child(slot);
            }
            let mut overflow = Vec::new();
            for event in &day.events {
                let lanes = Lanes::for_column(col_width, event.width);
                if event.lane < lanes.visible {
                    col = col.child(self.week_event(date, event, col_width, lanes, cx));
                } else {
                    More::push(&mut overflow, event);
                }
            }
            for group in overflow {
                col = col.child(self.more_events(date, group, cx));
            }
            if date == now.date_naive() {
                let minute = now.num_seconds_from_midnight() as f32 / 60.;
                col = col.child(
                    div()
                        .absolute()
                        .top(px(minute * unit / 60.))
                        .w_full()
                        .h(px(1.))
                        .bg(rgb(colors().red))
                        .child(
                            div()
                                .absolute()
                                .left(px(-3.))
                                .top(px(-3.))
                                .size(px(7.))
                                .rounded_full()
                                .bg(rgb(colors().red)),
                        ),
                );
            }
            timeline = timeline.child(col.id(format!("time-col-{date}")));
        }
        if scroll.bounds().size.height == px(0.) && scroll.offset().y == px(0.) {
            let first = days
                .iter()
                .filter_map(|d| d.events.first())
                .map(|e| e.start)
                .min();
            scroll.set_offset(point(px(0.), px(-initial_offset(first, hours.start, unit))));
        }
        // One target covers empty and occupied slots alike.
        column()
            .id("timeline")
            .flex_1()
            .overflow_y_scroll()
            .track_scroll(scroll)
            .on_drop(cx.listener(|app, item: &DragBlock, w, cx| {
                if let Some(slot) = app.slot_at(w.mouse_position()) {
                    app.drop_slot(Some(item), slot.date, Some(slot.minute), w, cx)
                }
            }))
            .child(timeline)
    }

    pub(super) fn to_schedule(&self, width: f32, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.shown;
        let mut work = pending(desk);
        work.retain(|r| self.week_matches(r));
        if work.is_empty() {
            return None;
        }
        // Keep both outer controls clear even when the window's sidebar
        // and inspector are collapsed. The tray is only one row tall.
        let available = (width - 2. * shell::CORNER_INSET - 148.).max(70.);
        let total = work.len();
        let count = work
            .len()
            .min((available / 126.).floor().clamp(1., 5.) as usize);
        let tag_width = (available / count as f32 - 6.).min(192.);
        let mut tray = row()
            .h(px(36.))
            .gap(px(4.))
            .px(px(shell::CORNER_INSET))
            .flex_none()
            .border_t_1()
            .border_color(rgb(colors().border))
            .child(caption("待安排").w(px(38.)).flex_none().text_size(px(12.)));
        for item in work.into_iter().take(count) {
            let tone = overview::scope_tone(desk, item.item.home);
            let due = item.item.due;
            let urgent = due.is_some_and(|date| date <= desk.view.date);
            let mut hint = self.appointment_note(item);
            if self.can_place(item) {
                hint.push_str("\n可拖到周历");
            }
            tray = tray.child(
                self.event_button(item, desk.view.date, "pending", cx)
                    .max_w(px(tag_width))
                    .flex_none()
                    .h(px(24.))
                    .justify_center()
                    .px_2()
                    .rounded_md()
                    .bg(rgb(tone.fill))
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .text_size(px(12.))
                    .text_color(rgb(if urgent { colors().amber } else { tone.ink }))
                    .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                    .child(div().truncate().child(item.item.title.clone())),
            );
        }
        tray = tray.child(div().flex_1());
        if self.page == Page::Board && !self.nav.multi && self.form.is_none() && !self.shown.confirm
        {
            tray = tray.child(
                control("all-unscheduled")
                    .h(px(26.))
                    .text_size(px(12.))
                    .text_color(rgb(colors().blue))
                    .child(format!("全部 {total}"))
                    .child(icon(Icon::Right, colors().blue))
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.set_mode(Mode::Items, w, cx);
                        if app.nav.mode == Mode::Items {
                            app.nav.filter = Filter::Unscheduled;
                            app.clear_search(w, cx);
                        }
                    })),
            );
        }
        Some(tray)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::{Bounds, size};
    const HOUR: f32 = 48.;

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
            let unit = week_unit(height, 8);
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
                    )
                };
                assert_eq!(at(89.).unwrap().minute, minute - 30);
                assert_eq!(at(90.).unwrap().minute, minute);
                assert_eq!(at(90. + unit / 2.).unwrap().minute, minute + 30);
            }
            assert_eq!(initial_offset(Some(0), 510, unit), 0.);
        }
    }

    #[test]
    fn scroll_and_day_boundaries_use_the_same_half_hour_in_preview_and_drop() {
        let date = "2026-12-16".parse().unwrap();
        let bounds = Bounds::new(point(px(30.), px(90.)), size(px(764.), px(200.)));
        let scroll = px(-HOUR * 8.);
        let at = |mode, x, y| hit(mode, date, bounds, scroll, point(px(x), px(y)), HOUR);
        assert_eq!(at(Mode::Week, 94., 89.), None);
        assert_eq!(at(Mode::Week, 94., 90.).unwrap().minute, 8 * 60);
        assert_eq!(at(Mode::Week, 175., 113.).unwrap().minute, 8 * 60);
        assert_eq!(at(Mode::Week, 175., 114.).unwrap().minute, 8 * 60 + 30);
        assert_eq!(at(Mode::Week, 93., 110.), None);
        assert_eq!(at(Mode::Week, 94., 110.).unwrap().date, monday(date));
        assert_eq!(at(Mode::Week, 294., 114.).unwrap().date, date);
        assert_eq!(
            at(Mode::Week, 793., 111.).unwrap().date,
            monday(date) + TimeDelta::days(6)
        );
        assert_eq!(at(Mode::Week, 794., 111.), None);
        assert_eq!(at(Mode::Week, 293., 291.), None);
        assert_eq!(at(Mode::Month, 293., 111.), None);
        let compact = |y| {
            hit(
                Mode::Week,
                date,
                bounds,
                px(-MIN_HOUR * 7.),
                point(px(94.), px(y)),
                MIN_HOUR,
            )
            .unwrap()
        };
        assert_eq!(compact(105.).minute, 420);
        assert_eq!(compact(106.).minute, 450);
        assert_eq!(compact(121.).minute, 480);
    }

    #[test]
    fn narrow_week_click_and_drop_follow_all_seven_dates_across_new_year() {
        let date = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let first = NaiveDate::from_ymd_opt(2026, 12, 28).unwrap();
        for width in [390., 629., 630., 926.] {
            let bounds = Bounds::new(point(px(17.), px(42.)), size(px(width), px(520.)));
            let column = (width - axis(width)) / 7.;
            for i in 0..7 {
                let x = 17. + axis(width) + (i as f32 + 0.5) * column;
                let slot = hit(
                    Mode::Week,
                    date,
                    bounds,
                    px(-7. * MIN_HOUR),
                    point(px(x), px(42. + 15.5 * MIN_HOUR)),
                    MIN_HOUR,
                )
                .unwrap();
                assert_eq!(slot.date, first + TimeDelta::days(i));
                assert_eq!(slot.minute, 22 * 60 + 30);
                assert_eq!(slot.width, column);
            }
        }
    }

    #[test]
    fn month_drops_preserve_local_clock_and_duration_but_week_sets_a_new_time() {
        let zone = chrono_tz::America::New_York;
        let source = TimeBlock {
            start: "2026-10-31T11:15:00Z".parse().unwrap(),
            end: "2026-10-31T12:45:00Z".parse().unwrap(),
        };
        let target = NaiveDate::from_ymd_opt(2026, 11, 1).unwrap();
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
    }
}
