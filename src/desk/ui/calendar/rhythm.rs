//! One week, two timelines. Planned blocks belong to today's assignee.
//! A run stays with its recorded performer even if the task is reassigned.
use super::*;
mod picker;
#[cfg(feature = "team")]
use crate::desk::team;
#[cfg(feature = "team")]
use mcbtodo_client::desk::{Performer, Run, RunStatus};

#[derive(Clone, Default, PartialEq, Eq, Hash)]
pub(super) struct Actor {
    #[cfg(feature = "team")]
    who: Option<Performer>,
}

impl Actor {
    pub(super) fn for_row(_desk: &Desk, _row: &Row) -> Self {
        #[cfg(feature = "team")]
        {
            let execution = &_row.item.execution;
            let who = execution
                .assignment
                .executor
                .as_ref()
                .map(|p| team::actor(p, execution.assigned_by, _desk.user_id()));
            Self { who }
        }
        #[cfg(not(feature = "team"))]
        Self::default()
    }

    #[cfg(feature = "team")]
    fn for_run(desk: &Desk, run: &Run) -> Self {
        Self {
            who: Some(team::actor(
                &run.executor,
                Some(run.assigned_by),
                desk.user_id(),
            )),
        }
    }

    pub(super) fn name(&self, _app: &Workbench) -> String {
        #[cfg(feature = "team")]
        if let Some(p) = &self.who {
            return _app.members.label(&_app.shown, p);
        }
        "未指派".into()
    }

    pub(super) fn full_name(&self, app: &Workbench) -> String {
        #[cfg(feature = "team")]
        if let Some(p) = &self.who {
            return app.members.full_label(&app.shown, p);
        }
        self.name(app)
    }

    fn short_name(&self, app: &Workbench) -> String {
        let name = self.name(app);
        // The row's glyph already distinguishes accounts and Agents. A
        // free-form label keeps its prefix, even if it looks like an account.
        #[cfg(feature = "team")]
        if matches!(self.who, Some(Performer::Member(_) | Performer::Agent(_)))
            && let Some((kind, rest)) = name.split_once(" · ")
            && matches!(kind, "账号" | "Agent")
        {
            return rest.to_owned();
        }
        name
    }

    fn scroll_key(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut hasher = std::hash::DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }

    fn color(&self) -> u32 {
        #[cfg(feature = "team")]
        if let Some(Performer::Agent(_)) = &self.who {
            return colors().violet;
        }
        if self == &Self::default() {
            colors().muted
        } else {
            colors().blue
        }
    }

    fn agent(&self) -> bool {
        #[cfg(feature = "team")]
        return matches!(self.who, Some(Performer::Agent(_)));
        #[cfg(not(feature = "team"))]
        false
    }

    #[cfg(feature = "team")]
    fn rank(&self) -> u8 {
        match self.who {
            Some(Performer::Me) => 0,
            Some(Performer::Member(_) | Performer::Person(_)) => 1,
            Some(Performer::Agent(_)) => 2,
            None => 3,
        }
    }
}

pub(super) fn duration_text(value: TimeDelta) -> String {
    if value > TimeDelta::zero() && value < TimeDelta::minutes(1) {
        "<1 分".into()
    } else {
        minutes(value.num_minutes())
    }
}

#[derive(Default)]
struct Pulse {
    planned: Vec<(u32, u32)>,
    actual: Vec<(u32, u32)>,
    done: usize,
    review: usize,
    running: usize,
    failed: usize,
    elapsed: TimeDelta,
    budget: TimeDelta,
}

impl Pulse {
    fn label(&self, aggregate: bool, narrow: bool) -> (String, u32) {
        let with_elapsed = |label: String| {
            if narrow {
                label
            } else {
                format!("{label} · {}", duration_text(self.elapsed))
            }
        };
        if self.running > 0 {
            let label = if self.review > 0 && !narrow {
                format!("{} 执行中 · {} 待复核", self.running, self.review)
            } else {
                with_elapsed(format!("{} 执行中", self.running))
            };
            return (label, colors().mint);
        }
        if self.review > 0 {
            return (
                with_elapsed(format!("{} 待复核", self.review)),
                colors().amber,
            );
        }
        if self.failed > 0 {
            return (
                with_elapsed(format!("{} 需跟进", self.failed)),
                colors().red,
            );
        }
        if !self.actual.is_empty() {
            let label = if !narrow && self.budget > TimeDelta::zero() {
                format!(
                    "{}  实 {}",
                    duration_text(self.budget),
                    duration_text(self.elapsed)
                )
            } else {
                format!("实 {}", duration_text(self.elapsed))
            };
            return (label, colors().mint);
        }
        let count = self.planned.len();
        let label = if count == 0 {
            String::new()
        } else if aggregate || self.done > 0 {
            if narrow {
                format!("{}/{count}", self.done)
            } else {
                format!("完成 {} / {count}", self.done)
            }
        } else if narrow {
            duration_text(self.budget)
        } else {
            format!("{count} 项   {}", duration_text(self.budget))
        };
        (label, colors().subtle)
    }
}

#[derive(Default)]
struct Track {
    actor: Actor,
    days: [Pulse; COLUMNS],
}

#[derive(Default)]
pub(super) struct Rhythm {
    tracks: Vec<Track>,
}

impl Rhythm {
    fn for_actor(&mut self, positions: &mut HashMap<Actor, usize>, actor: Actor) -> &mut Track {
        let index = positions.entry(actor).or_insert_with_key(|actor| {
            let index = self.tracks.len();
            self.tracks.push(Track {
                actor: actor.clone(),
                ..Default::default()
            });
            index
        });
        &mut self.tracks[*index]
    }

    pub(super) fn new(desk: &Desk, days: &[Day; COLUMNS], selected: Option<&Actor>) -> Self {
        let mut week = Self::default();
        let mut positions = HashMap::new();
        if let Some(actor) = selected {
            week.for_actor(&mut positions, actor.clone());
        }
        for (day, data) in days.iter().enumerate() {
            for event in &data.events {
                let track = week.for_actor(&mut positions, Actor::for_row(desk, event.row));
                let pulse = &mut track.days[day];
                pulse.planned.push((event.start, event.visual_end()));
                pulse.done += usize::from(!event.row.item.status.is_active());
                if let Some(block) = event
                    .row
                    .item
                    .block
                    .and_then(|b| clipped(b, data.date, desk.zone))
                {
                    pulse.budget += block.end - block.start;
                }
            }
        }
        #[cfg(feature = "team")]
        {
            let now = Utc::now();
            for row in desk.view.rows.iter().filter(|r| overview::on_calendar(r)) {
                let actor = Actor::for_row(desk, row);
                if navigation::unscheduled(row)
                    || row
                        .item
                        .due
                        .is_some_and(|date| date >= days[0].date && date <= days[6].date)
                {
                    week.for_actor(&mut positions, actor);
                }
                for run in &row.item.execution.runs {
                    let block = actual(run, now);
                    for (day, data) in days.iter().enumerate() {
                        let Some(part) = clipped(block, data.date, desk.zone) else {
                            continue;
                        };
                        let pulse = &mut week
                            .for_actor(&mut positions, Actor::for_run(desk, run))
                            .days[day];
                        let start = clock(part.start, data.date, desk.zone);
                        let end = clock(part.end, data.date, desk.zone).max(start + 1);
                        pulse.actual.push((start, end));
                        pulse.elapsed += part.end - part.start;
                        // A run spanning several days has a single outcome.
                        if part.end == block.end
                            && row
                                .item
                                .execution
                                .runs
                                .last()
                                .is_some_and(|latest| latest.id == run.id)
                        {
                            match run.status {
                                RunStatus::PendingReview => pulse.review += 1,
                                RunStatus::Running => pulse.running += 1,
                                RunStatus::Stopped => {}
                                RunStatus::Failed | RunStatus::Returned => pulse.failed += 1,
                                RunStatus::Approved => (),
                            }
                        }
                    }
                }
            }
        }
        #[cfg(feature = "team")]
        week.tracks
            .sort_by_key(|t| (selected != Some(&t.actor), t.actor.rank()));
        week
    }

    pub(super) fn aggregate(&self) -> bool {
        self.tracks.iter().all(|t| t.actor == Actor::default())
    }

    pub(super) fn len(&self) -> usize {
        self.tracks.len()
    }
}

#[cfg(feature = "team")]
fn actual(run: &Run, now: DateTime<Utc>) -> TimeBlock {
    let end = run
        .ended
        .unwrap_or(now)
        .max(run.started + TimeDelta::milliseconds(1));
    TimeBlock {
        start: run.started,
        end,
    }
}

// Sum attempts on the instant timeline. Each attempt has the identity of
// the original performer, independent of today's plan or reassignments.
#[cfg(feature = "team")]
fn actual_totals(
    desk: &Desk,
    first: NaiveDate,
    last: NaiveDate,
    selection: Option<&Actor>,
    now: DateTime<Utc>,
) -> Option<(usize, TimeDelta)> {
    let (start, end) = date_window(DateSpan::new(first, last).ok()?, desk.zone)?;
    let mut count = 0;
    let mut total = TimeDelta::zero();
    for row in desk.view.rows.iter().filter(|r| overview::on_calendar(r)) {
        for run in &row.item.execution.runs {
            let span = actual(run, now);
            let left = span.start.max(start);
            let right = span.end.min(end);
            if left < right && selection.is_none_or(|actor| *actor == Actor::for_run(desk, run)) {
                count += 1;
                total += right - left;
            }
        }
    }
    (count > 0).then_some((count, total))
}

pub(in crate::desk::ui) struct Actual {
    pub count: usize,
    pub elapsed: TimeDelta,
}

impl Actual {
    pub fn label(&self) -> String {
        duration_text(self.elapsed)
    }
}

impl Workbench {
    pub(super) fn week_actor(&self) -> Option<Actor> {
        #[cfg(feature = "team")]
        if self.nav.mode == Mode::Week {
            return self.nav.week_executor.as_ref().map(|who| Actor {
                who: who
                    .as_ref()
                    .map(|p| team::actor(p, None, self.shown.user_id())),
            });
        }
        None
    }

    pub(in crate::desk::ui) fn week_matches(&self, r: &Row) -> bool {
        self.week_actor()
            .is_none_or(|actor| actor == Actor::for_row(&self.shown, r))
    }

    pub(in crate::desk::ui) fn week_actor_name(&self) -> Option<String> {
        self.week_actor().map(|a| a.name(self))
    }

    pub(in crate::desk::ui) fn week_actor_hint(&self) -> Option<String> {
        self.week_actor().map(|a| a.full_name(self))
    }

    pub(in crate::desk::ui) fn clear_week_actor(&mut self, cx: &mut Context<Self>) {
        self.pick_actor(None, cx);
    }

    pub(in crate::desk::ui) fn actual_summary(
        &self,
        first: NaiveDate,
        last: NaiveDate,
    ) -> Option<Actual> {
        #[cfg(feature = "team")]
        {
            actual_totals(
                &self.shown,
                first,
                last,
                self.week_actor().as_ref(),
                Utc::now(),
            )
            .map(|(count, elapsed)| Actual { count, elapsed })
        }
        #[cfg(not(feature = "team"))]
        {
            let _ = (first, last);
            None
        }
    }

    pub(super) fn pick_actor(&mut self, _actor: Option<Actor>, cx: &mut Context<Self>) {
        #[cfg(feature = "team")]
        {
            if self.form.is_some() || self.sending || self.nav.mode != Mode::Week {
                return;
            }
            let selection = _actor.map(|actor| actor.who);
            if self.nav.week_executor != selection {
                self.week_scroll = ScrollHandle::new();
                self.nav.week_executor = selection;
                if matches!(self.nav.calendar_details, CalendarDetails::Parallel { .. }) {
                    self.nav.calendar_details = CalendarDetails::Date;
                }
            }
            if self.nav.calendar_details == CalendarDetails::Work
                && self.selected().is_some_and(|r| !self.week_matches(r))
            {
                self.nav.calendar_details = CalendarDetails::Date;
            }
            cx.notify();
        }
        #[cfg(not(feature = "team"))]
        let _ = cx;
    }

    #[cfg(feature = "team")]
    pub(super) fn dated_run<'a>(&self, row: &'a Row, date: NaiveDate) -> Option<&'a Run> {
        let selection = self.week_actor();
        let now = Utc::now();
        row.item.execution.runs.iter().rev().find(|run| {
            selection
                .as_ref()
                .is_none_or(|a| *a == Actor::for_run(&self.shown, run))
                && clipped(actual(run, now), date, self.shown.zone).is_some()
        })
    }

    #[cfg(feature = "team")]
    pub(super) fn run_description(&self, run: &Run) -> String {
        let desk = &self.shown;
        let start = run.started.with_timezone(&desk.zone);
        let end = run.ended.map_or_else(
            || "现在".to_owned(),
            |t| {
                let t = t.with_timezone(&desk.zone);
                if t.date_naive() == start.date_naive() {
                    t.format("%H:%M").to_string()
                } else {
                    t.format("%m/%d %H:%M").to_string()
                }
            },
        );
        format!(
            "{}   实际 {}–{}   {}   {}",
            team::status(run.status),
            start.format("%m/%d %H:%M"),
            end,
            duration_text(actual(run, Utc::now()).end - run.started),
            Actor::for_run(desk, run).name(self)
        )
    }

    #[cfg(feature = "team")]
    pub(super) fn event_executor(&self, row: &Row) -> Option<(String, u32)> {
        let actor = Actor::for_row(&self.shown, row);
        actor.who.as_ref()?;
        if let Some(run) = row.item.execution.runs.last()
            && Actor::for_run(&self.shown, run) == actor
        {
            let ink = match run.status {
                RunStatus::Running | RunStatus::Approved => colors().mint,
                RunStatus::PendingReview => colors().amber,
                RunStatus::Stopped => colors().muted,
                RunStatus::Failed | RunStatus::Returned => colors().red,
            };
            return Some((
                format!("{}  {}", team::status(run.status), actor.short_name(self)),
                ink,
            ));
        }
        Some((actor.name(self), actor.color()))
    }
}

// Coalesce adjacent minutes, while retaining parallel portions as darker ink.
// All seven days share the same midnight-to-midnight horizontal scale.
fn segments(spans: &[(u32, u32)]) -> Vec<(u32, u32, bool)> {
    let mut edges = Vec::with_capacity(2 * spans.len());
    for &(start, end) in spans {
        edges.extend([(start, 1_i32), (end, -1)]);
    }
    edges.sort_unstable();
    let mut result: Vec<(u32, u32, bool)> = Vec::new();
    let mut count = 0;
    for pair in edges.windows(2) {
        count += pair[0].1;
        let (a, b) = (pair[0].0, pair[1].0);
        if a == b || count == 0 {
            continue;
        }
        let parallel = count > 1;
        if let Some(last) = result.last_mut()
            && last.1 == a
            && last.2 == parallel
        {
            last.1 = b;
        } else {
            result.push((a, b, parallel));
        }
    }
    result
}

fn visible_tracks(height: f32) -> usize {
    if height >= 820. {
        6
    } else if height >= 675. {
        5
    } else if height >= 570. {
        4
    } else if height >= 495. {
        3
    } else if height >= 408. {
        2
    } else {
        1
    }
}

// Small runs get a marker centered on their clock position. Clamp both
// ends so a few seconds before midnight remain as visible as at noon.
fn marker(a: u32, b: u32, width: f32, actual: bool) -> (f32, f32) {
    let min = if actual { 6. } else { 4. };
    let span = ((b - a) as f32 / 1440.).max(min / width.max(1.)).min(1.);
    let left = ((a + b) as f32 / 2880. - span / 2.).clamp(0., 1. - span);
    (left, span)
}

fn ribbon(spans: &[(u32, u32)], color: u32, height: f32, width: f32, actual: bool) -> Div {
    let mut band = div()
        .relative()
        .overflow_hidden()
        .w_full()
        .h(px(height))
        .flex_none()
        .bg(gpui_kit::rgba(
            colors().muted << 8 | if spans.is_empty() { 0x00 } else { 0x12 },
        ));
    for (a, b, parallel) in segments(spans) {
        let (left, span) = marker(a, b, width, actual);
        band = band.child(
            div()
                .absolute()
                .left(relative(left))
                .w(relative(span))
                .rounded(px(height / 2.))
                .h_full()
                .bg(gpui_kit::rgba(
                    color << 8 | if parallel || actual { 0xff } else { 0xc4 },
                )),
        );
    }
    band
}

impl Rhythm {
    pub(super) fn legend(
        &self,
        app: &Workbench,
        width: f32,
        height: f32,
        selected: bool,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let mut legend = column()
            .w(px(schedule::axis(width)))
            .h_full()
            .flex_none()
            .items_center()
            .justify_center()
            .gap_0p5();
        if self.aggregate() && !selected {
            return legend
                .child(
                    caption("本周")
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(caption("已排").text_size(px(11.)));
        }
        legend = legend.child(self.picker(app, width, selected, cx));
        let expanded = app.nav.week_expanded;
        let extra = self.len().saturating_sub(visible_tracks(height));
        let label = if selected {
            if width < 540. {
                "全部"
            } else {
                "显示全部"
            }
            .to_owned()
        } else if expanded {
            if extra > 0 && width >= 825. {
                format!("收起 · ↕ {extra}")
            } else {
                "收起".into()
            }
        } else if width >= 825. || (width >= 540. && self.len() < 100) {
            format!("展开 {}", self.len())
        } else {
            "展开".into()
        };
        let tip = if selected {
            "清除执行者筛选".to_owned()
        } else if expanded {
            if extra > 0 {
                format!("收起执行者明细 · 滚动可查看其余 {extra} 行")
            } else {
                "收起执行者明细".to_owned()
            }
        } else {
            format!("展开 {} 行，按执行者查看计划与实际", self.len())
        };
        legend.child(
            control("week-expand")
                .h(px(20.))
                .px_1()
                .text_size(px(11.))
                .text_color(rgb(if selected {
                    colors().blue
                } else {
                    colors().subtle
                }))
                .gap_0p5()
                .children((!selected && width >= 825.).then(|| {
                    icon(
                        if expanded { Icon::Down } else { Icon::Right },
                        colors().muted,
                    )
                }))
                .child(div().min_w_0().truncate().child(label))
                .tooltip(move |w, cx| hover_note(&tip).build(w, cx))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if selected {
                        app.pick_actor(None, cx);
                    } else {
                        app.nav.week_expanded = !app.nav.week_expanded;
                        cx.notify();
                    }
                })),
        )
    }

    // The picker and daily totals remain available without allocating one
    // timeline row per performer. A selection pins exactly one row. Personal
    // calendars keep their single progress ribbon when there is a plan.
    fn band_count(&self, selected: bool, expanded: bool) -> usize {
        if selected {
            self.len().min(1)
        } else if self.aggregate() {
            usize::from(
                self.tracks
                    .iter()
                    .any(|t| t.days.iter().any(|d| !d.planned.is_empty())),
            )
        } else if expanded {
            self.len()
        } else {
            0
        }
    }

    pub(super) fn elapsed(&self, day: usize, selected: Option<&Actor>) -> TimeDelta {
        self.tracks
            .iter()
            .filter(|track| selected.is_none_or(|a| a == &track.actor))
            .fold(TimeDelta::zero(), |sum, track| {
                sum + track.days[day].elapsed
            })
    }

    pub(super) fn band(
        self,
        first: NaiveDate,
        width: f32,
        height: f32,
        selection: Option<&Actor>,
        expanded: bool,
        cx: &mut Context<Workbench>,
    ) -> Option<Div> {
        let count = self.band_count(selection.is_some(), expanded);
        if count == 0 {
            return None;
        }
        let axis = schedule::axis(width);
        let cell = (width - axis) / COLUMNS as f32;
        let aggregate = self.aggregate() && selection.is_none();
        let dense = height < 475.;
        let row_height = if dense { 26. } else { 33. };
        let limit = visible_tracks(height);
        let selected = selection.cloned();
        let id = format!(
            "week-tracks-{first}-{:?}",
            selected.as_ref().map(Actor::scroll_key)
        );
        let has_actual = self
            .tracks
            .iter()
            .take(count)
            .any(|t| t.days.iter().any(|d| !d.actual.is_empty()));
        // The viewport is bounded, regardless of the number of members. Only
        // build seven cells and their popovers for each visible performer.
        let layout = Band {
            first,
            width,
            axis,
            cell,
            row_height,
            aggregate,
            dense,
            has_actual,
        };
        let rows = uniform_list(
            id,
            count,
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .map(|i| {
                        let track = &self.tracks[i];
                        let picked = selected.as_ref() == Some(&track.actor);
                        layout.track(track, i, picked, app, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h_full();
        Some(
            column()
                .w_full()
                .flex_none()
                .h(px(row_height * count.min(limit) as f32 + 1.))
                .border_b_1()
                .border_color(rgb(colors().border))
                .child(rows),
        )
    }
}

#[derive(Clone, Copy)]
struct Band {
    first: NaiveDate,
    width: f32,
    axis: f32,
    cell: f32,
    row_height: f32,
    aggregate: bool,
    dense: bool,
    has_actual: bool,
}

impl Band {
    fn track(
        self,
        track: &Track,
        i: usize,
        picked: bool,
        app: &Workbench,
        cx: &mut Context<Workbench>,
    ) -> Div {
        let Self {
            first,
            width,
            axis,
            cell,
            row_height,
            aggregate,
            dense,
            has_actual,
        } = self;
        let actor = track.actor.clone();
        let identity = if aggregate {
            String::new()
        } else {
            actor.full_name(app)
        };
        let color = if aggregate {
            colors().blue
        } else {
            actor.color()
        };
        let name = if aggregate {
            if width < 540. {
                "完成".into()
            } else {
                "完成进度".into()
            }
        } else {
            actor.short_name(app)
        };
        let mut line = row()
            .gap_0()
            .w_full()
            .flex_none()
            .items_stretch()
            .h(px(row_height))
            .border_b_1()
            .border_color(rgb(colors().rule));
        if picked {
            line = line.bg(rgb(colors().blue_fill));
        }
        let mut name_line = row()
            .min_w_0()
            .overflow_hidden()
            .gap_1()
            .justify_center()
            .flex_none();
        if actor.agent() && width >= 630. {
            name_line = name_line.child(icon(Icon::Model, color));
        } else if !aggregate && width >= 825. {
            name_line =
                name_line.child(div().size(px(6.)).flex_none().rounded_full().bg(rgb(color)));
        }
        name_line = name_line.child(
            div()
                .truncate()
                .line_height(px(16.))
                .text_size(px(if width < 540. { 11. } else { 12. }))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if picked {
                    colors().blue
                } else {
                    colors().subtle
                }))
                .child(name),
        );
        let mut heading = column()
            .w(px(axis))
            .h_full()
            .px_1()
            .flex_none()
            .justify_center()
            .child(name_line);
        if !dense && width >= 825. {
            let budget = track
                .days
                .iter()
                .fold(TimeDelta::zero(), |sum, d| sum + d.budget);
            let elapsed = track
                .days
                .iter()
                .fold(TimeDelta::zero(), |sum, d| sum + d.elapsed);
            let summary = if elapsed > TimeDelta::zero() {
                format!("实际 {}", duration_text(elapsed))
            } else {
                format!("本周 {}", duration_text(budget))
            };
            heading = heading.child(
                caption(summary)
                    .truncate()
                    .text_center()
                    .line_height(px(12.))
                    .text_size(px(10.5)),
            );
        }
        if aggregate {
            line = line.child(heading);
        } else {
            let hint = if picked {
                format!("{identity}  ·  取消筛选")
            } else {
                format!("只看 {identity}")
            };
            line = line.child(
                heading
                    .id(("executor", i))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.pick_actor((!picked).then(|| actor.clone()), cx)
                    })),
            );
        }
        for (n, day) in track.days.iter().enumerate() {
            let date = first + TimeDelta::days(n as i64);
            let actor = (!aggregate).then(|| track.actor.clone());
            let (label, ink) = day.label(aggregate, cell < 104.);
            let hint = format!(
                "{}    {}  ·  计划 {} 项，累计 {}，完成 {} 项  ·  实际累计 {}  ·  执行中 {} 项，待复核 {} 项",
                identity,
                date.format("%m/%d"),
                day.planned.len(),
                duration_text(day.budget),
                day.done,
                duration_text(day.elapsed),
                day.running,
                day.review
            );
            let mut detail = column()
                .id(format!("pulse-{i}-{date}"))
                .flex_1()
                .justify_center()
                .overflow_hidden()
                .gap(px(if dense { 1. } else { 2. }))
                .border_l_1()
                .border_color(rgb(colors().rule))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(colors().hover)))
                .tooltip(move |w, cx| hover_note(&hint).build(w, cx))
                .on_click(cx.listener(move |app, _, w, cx| {
                    app.pick_actor(actor.clone(), cx);
                    app.show_date(date, w, cx)
                }))
                .child(
                    div()
                        .truncate()
                        .text_center()
                        .line_height(px(if dense { 12. } else { 14. }))
                        .text_size(px(if dense { 11. } else { 11.5 }))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(ink))
                        .child(label),
                )
                .child(ribbon(
                    &day.planned,
                    color,
                    if dense {
                        3.
                    } else if has_actual {
                        4.
                    } else {
                        5.
                    },
                    cell,
                    false,
                ));
            if !picked && (!day.actual.is_empty() || !day.planned.is_empty()) {
                detail = detail.bg(gpui_kit::rgba(color << 8 | 0x0b));
            }
            if has_actual {
                detail = detail.child(ribbon(
                    &day.actual,
                    colors().mint,
                    if dense { 4. } else { 5. },
                    cell,
                    true,
                ));
            }
            line = line.child(detail);
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::calendar_fixture;
    use super::*;

    #[test]
    fn keep_short_runs_visible_inside_their_date_and_fit_five_rows_on_a_laptop() {
        for width in [48., 94., 162., 300.] {
            for start in [0, 710, 1439] {
                let (x, span) = marker(start, start + 1, width, true);
                assert!(x >= 0. && x + span <= 1.0001);
                assert!(span * width >= 5.99);
            }
        }
        assert_eq!(visible_tracks(778.), 5);
        assert_eq!(visible_tracks(835.), 6);
        assert_eq!(visible_tracks(400.), 1);
    }

    #[test]
    fn running_is_visible_alongside_reviews_and_wins_in_a_narrow_column() {
        let pulse = Pulse {
            running: 1,
            review: 2,
            failed: 1,
            elapsed: TimeDelta::seconds(45),
            ..Default::default()
        };
        assert_eq!(pulse.label(false, true).0, "1 执行中");
        assert_eq!(pulse.label(false, false).0, "1 执行中 · 2 待复核");
    }

    #[cfg(feature = "team")]
    #[test]
    fn identity_is_independent_of_scope_name_aliases_and_assignment_author() {
        let mut desk = calendar_fixture();
        let me = desk.user_id();
        let peer = Id::from_u128(300);
        let other = Id::from_u128(400);
        let view = Arc::make_mut(&mut desk.view);
        for (index, by, actor) in [
            (0, me, Performer::Me),
            (1, other, Performer::Member(me)),
            (2, peer, Performer::Me),
            (3, me, Performer::Member(peer)),
            (5, me, Performer::Member(other)),
        ] {
            let execution = &mut view.rows[index].item.execution;
            execution.assignment.executor = Some(actor);
            execution.assigned_by = Some(by);
        }
        let days = days_from(&desk, desk.view.date);
        let week = Rhythm::new(&desk, &days, None);
        assert_eq!(week.len(), 3);
        assert_eq!(week.tracks[0].actor.who, Some(Performer::Me));
        assert_eq!(week.tracks[0].days[0].planned.len(), 2);
        assert_eq!(week.tracks[1].actor.who, Some(Performer::Member(peer)));
        assert_eq!(week.tracks[1].days[0].planned.len(), 2);
        assert_eq!(week.tracks[2].actor.who, Some(Performer::Member(other)));
        assert_eq!(week.tracks[2].days[0].planned.len(), 1);
    }

    #[cfg(feature = "team")]
    #[test]
    fn first_week_view_prioritizes_people_before_agents_and_open_work() {
        let mut desk = calendar_fixture();
        let user = desk.user_id();
        let view = Arc::make_mut(&mut desk.view);
        for (index, actor) in [
            (1, Performer::Agent("助手".into())),
            (2, Performer::Person("同事".into())),
            (3, Performer::Me),
        ] {
            let execution = &mut view.rows[index].item.execution;
            execution.assignment.executor = Some(actor);
            execution.assigned_by = Some(user);
        }
        let days = days_from(&desk, desk.view.date);
        let week = Rhythm::new(&desk, &days, None);
        assert_eq!(
            week.tracks
                .iter()
                .map(|t| t.actor.rank())
                .collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        let selected = Actor::default();
        let filtered = Rhythm::new(&desk, &days, Some(&selected));
        assert_eq!(filtered.tracks[0].actor.rank(), 3);
        assert_eq!(week.band_count(false, false), 0);
        assert_eq!(week.band_count(false, true), 4);
        assert_eq!(filtered.band_count(true, false), 1);
        assert_eq!(filtered.band_count(true, true), 1);
    }

    #[test]
    fn daily_ribbon_keeps_gaps_and_changes_in_parallelism() {
        let spans = [(450, 480), (420, 450), (450, 465), (460, 470), (530, 540)];
        assert_eq!(
            segments(&spans),
            [
                (420, 450, false),
                (450, 470, true),
                (470, 480, false),
                (530, 540, false)
            ]
        );
        assert_eq!(duration_text(TimeDelta::milliseconds(12)), "<1 分");
        assert_eq!(duration_text(TimeDelta::seconds(120)), "2m");
    }

    #[test]
    fn original_unassigned_scope_has_one_week_of_progress_without_fake_execution() {
        let mut desk = calendar_fixture();
        Arc::make_mut(&mut desk.view).rows[1].item.status =
            mcbtodo_client::model::WorkItemStatus::Completed;
        let days = days_from(&desk, desk.view.date);
        let week = Rhythm::new(&desk, &days, None);
        assert!(week.aggregate());
        assert_eq!(week.len(), 1);
        assert_eq!(week.band_count(false, false), 1);
        assert_eq!(Rhythm::default().band_count(false, true), 0);
        let week = &week.tracks[0].days;
        assert_eq!(week[0].planned.len(), 5);
        assert_eq!(week[0].done, 1);
        assert_eq!(week[0].budget, TimeDelta::minutes(205));
        assert_eq!(week[1].budget, TimeDelta::minutes(60));
        assert!(week.iter().all(|d| d.actual.is_empty()));
    }

    #[cfg(feature = "team")]
    #[test]
    fn reassignment_keeps_each_attempt_with_its_performer_and_only_latest_review() {
        let mut desk = calendar_fixture();
        let user = desk.user_id();
        let agent = Performer::Agent("排期分析".into());
        let person = Performer::Person("排期分析".into());
        let view = Arc::make_mut(&mut desk.view);
        let task = &mut view.rows[1].item;
        let planned = task.block.unwrap();
        task.execution.assignment.executor = Some(person.clone());
        task.execution.assigned_by = Some(user);
        let attempt = |n: u128, status, offset: i64, seconds| {
            let start = planned.start + TimeDelta::seconds(offset);
            Run {
                id: Id::from_u128(n),
                executor: agent.clone(),
                planned: Some(planned),
                assignment: mcbtodo_client::desk::Assignment {
                    executor: Some(agent.clone()),
                    ..Default::default()
                },
                assigned_by: user,
                started: start,
                started_by: user,
                ended: Some(start + TimeDelta::seconds(seconds)),
                ended_by: Some(user),
                status,
                result: "检查".into(),
                feedback: String::new(),
                reviewed_by: None,
                reviewed_with: None,
                review_assigned_by: None,
            }
        };
        task.execution.runs = vec![
            attempt(90, RunStatus::Failed, 90, 3),
            attempt(91, RunStatus::PendingReview, 86400 - 5, 14),
        ];
        let mut days = days_from(&desk, desk.view.date);
        let week = Rhythm::new(&desk, &days, None);
        assert_eq!(week.len(), 3);
        let agent = week
            .tracks
            .iter()
            .find(|t| t.actor.who.as_ref() == Some(&agent))
            .unwrap();
        let person = week
            .tracks
            .iter()
            .find(|t| t.actor.who.as_ref() == Some(&person))
            .unwrap();
        assert_eq!(person.days[0].budget, TimeDelta::hours(1));
        assert_eq!(person.days[0].elapsed, TimeDelta::zero());
        assert_eq!(agent.days[0].budget, TimeDelta::zero());
        assert_eq!(agent.days[0].elapsed, TimeDelta::seconds(8));
        assert_eq!(agent.days[1].elapsed, TimeDelta::seconds(9));
        assert_eq!(agent.days[0].failed, 0);
        assert_eq!(agent.days[0].review, 0);
        assert_eq!(agent.days[1].review, 1);
        days[0].retain(|r| Actor::for_row(&desk, r) == person.actor);
        assert_eq!(days[0].events.len(), 1);
        assert_eq!(days[0].events[0].width, 1);
        let date = desk.view.date;
        let stats = overview::totals_matching(&desk, date, date, |r| {
            Actor::for_row(&desk, r) == person.actor
        });
        assert_eq!((stats.blocks, stats.covered, stats.parallel), (1, 60, 0));
        let next = date.succ_opt().unwrap();
        let now = planned.start + TimeDelta::days(2);
        assert_eq!(
            actual_totals(&desk, date, next, Some(&person.actor), now),
            None
        );
        assert_eq!(
            actual_totals(&desk, date, date, Some(&agent.actor), now),
            Some((2, TimeDelta::seconds(8)))
        );
        assert_eq!(
            actual_totals(&desk, next, next, Some(&agent.actor), now),
            Some((1, TimeDelta::seconds(9)))
        );
        // The overnight attempt appears on both days but counts only once
        // across the week, while the short failed attempt still contributes.
        assert_eq!(
            actual_totals(&desk, date, next, None, now),
            Some((2, TimeDelta::seconds(17)))
        );
    }
}
