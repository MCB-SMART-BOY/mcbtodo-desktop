//! Calendar totals refer to the selected scope. Each row appears once even
//! when the same work is also collected in another scope.
use super::*;
use chrome::minutes;
use chrono::{Days, NaiveDate};
use gpui_kit::relative;
use mcbtodo_client::model::time::{DateSpan, date_window};

#[derive(Clone, Copy)]
pub(super) struct Tone {
    pub ink: u32,
    pub fill: u32,
    pub line: u32,
}

// Ink and the small calendar mark use different contrasts. Avoid depending
// on the color for identity: long blocks and tooltips also name the scope.
pub(super) fn tone(index: usize) -> Tone {
    let dark = std::ptr::eq(colors(), &crate::appearance::DARK);
    palette(index, dark)
}

fn palette(index: usize, dark: bool) -> Tone {
    let palette = if dark {
        [
            (0xa8d6ff, 0x203855, 0x459dff),
            (0xd4c1ff, 0x362b50, 0xb395ff),
            (0x92e4ce, 0x173c37, 0x4ec6a4),
            (0xffbecb, 0x462733, 0xff7894),
            (0xffd199, 0x443022, 0xffa03e),
            (0x9be4f5, 0x183b47, 0x56cce1),
            (0xffc7a5, 0x412c28, 0xff9368),
            (0xffdaa2, 0x403322, 0xeab15e),
            (0xc5c9ff, 0x2b3051, 0x8e98ff),
            (0xffbadb, 0x43263b, 0xf783bd),
            (0xc4ccda, 0x2a303a, 0x93a3b8),
            (0xabe2b2, 0x203c2e, 0x65cb83),
            (0x9cd6ff, 0x1d374b, 0x58b1ee),
        ]
    } else {
        [
            (0x094f99, 0xe1efff, 0x1683fa),
            (0x57329a, 0xeee8ff, 0x9063e9),
            (0x085a4d, 0xdcf5ec, 0x16ac87),
            (0x952441, 0xffe6ec, 0xe84b71),
            (0x8a4205, 0xffeddc, 0xfc8b27),
            (0x005768, 0xdbf4fa, 0x1cabc9),
            (0x8d3d21, 0xffeae1, 0xf0774c),
            (0x784708, 0xfff0d6, 0xeea42e),
            (0x3a438e, 0xe8ebff, 0x6e79ed),
            (0x88205d, 0xffe6f3, 0xe65b9f),
            (0x37465c, 0xe9eff6, 0x8095b0),
            (0x205d35, 0xe1f5e5, 0x36b262),
            (0x075284, 0xdff2ff, 0x2f9fe8),
        ]
    };
    let (ink, fill, line) = palette[index % palette.len()];
    Tone { ink, fill, line }
}

pub(super) fn scope_tone(desk: &Desk, id: Id) -> Tone {
    tone(desk.scopes.iter().position(|s| s.id == id).unwrap_or(0))
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Totals {
    pub blocks: usize,
    /// Sum of work durations, including simultaneous work.
    pub planned: i64,
    pub done: i64,
    /// Elapsed minutes with at least one and at least two active intervals.
    pub covered: i64,
    pub parallel: i64,
}

impl Totals {
    pub fn remaining(self) -> i64 {
        self.planned - self.done
    }
    fn add(&mut self, minutes: i64, active: bool) {
        self.blocks += 1;
        self.planned += minutes;
        if !active {
            self.done += minutes;
        }
    }
}

pub(super) fn on_calendar(r: &Row) -> bool {
    !r.item.inbox
        && (r.item.status.is_active()
            || r.item.status == mcbtodo_client::model::WorkItemStatus::Completed)
}

// Count elapsed time on the instant timeline, including on DST transition
// days. Equal endpoints contribute no time, even when several jobs stop and
// start together. Three simultaneous jobs still add just one parallel minute.
fn coverage<T: Ord + Copy + std::ops::Sub<Output = chrono::TimeDelta>>(
    edges: &mut [(T, i32)],
) -> (i64, i64) {
    edges.sort_unstable_by_key(|e| e.0);
    let mut covered = chrono::TimeDelta::zero();
    let mut parallel = chrono::TimeDelta::zero();
    let mut active = 0;
    for pair in edges.windows(2) {
        active += pair[0].1;
        let elapsed = pair[1].0 - pair[0].0;
        if active > 0 {
            covered += elapsed;
        }
        if active > 1 {
            parallel += elapsed;
        }
    }
    (covered.num_minutes(), parallel.num_minutes())
}

// Clip at local midnights, including on clock-change days. A block spanning
// several days contributes one item and only the minutes inside this period.
pub(super) fn totals(desk: &Desk, first: NaiveDate, last: NaiveDate) -> Totals {
    totals_matching(desk, first, last, |_| true)
}

pub(super) fn totals_matching(
    desk: &Desk,
    first: NaiveDate,
    last: NaiveDate,
    matches: impl Fn(&Row) -> bool,
) -> Totals {
    let mut total = Totals::default();
    let Some((start, end)) = DateSpan::new(first, last)
        .ok()
        .and_then(|d| date_window(d, desk.zone))
    else {
        return total;
    };
    let mut edges = Vec::new();
    for r in &desk.view.rows {
        if on_calendar(r)
            && let Some(b) = r.item.block
            && b.start < end
            && b.end > start
            && matches(r)
        {
            let left = b.start.max(start);
            let right = b.end.min(end);
            edges.extend([(left, 1), (right, -1)]);
            total.add((right - left).num_minutes(), r.item.status.is_active());
        }
    }
    (total.covered, total.parallel) = coverage(&mut edges);
    total
}

impl Workbench {
    fn week_bars(&self, monday: NaiveDate, cx: &mut Context<Self>) -> Div {
        let days = std::array::from_fn::<_, 7, _>(|i| {
            let d = monday + Days::new(i as u64);
            (
                d,
                totals_matching(&self.shown, d, d, |r| self.week_matches(r)),
                self.actual_summary(d, d),
            )
        });
        let compare = days.iter().any(|(_, _, a)| a.is_some());
        let top = days
            .iter()
            .map(|(_, d, a)| {
                d.covered
                    .max(a.as_ref().map_or(0, |a| a.elapsed.num_minutes()))
            })
            .max()
            .unwrap_or(0)
            .max(1) as f32;
        let mut chart = row().gap_1().w_full().py_1();
        for (i, (day, d, actual)) in days.into_iter().enumerate() {
            let picked = self.shown.view.date == day;
            let color = if picked {
                colors().blue
            } else {
                colors().muted
            };
            let mut tooltip = format!(
                "{}  周{}   已排 {}   并行 {}   计划累计 {}",
                day.format("%m 月 %d 日"),
                WEEK[i],
                minutes(d.covered),
                minutes(d.parallel),
                minutes(d.planned)
            );
            if let Some(a) = &actual {
                tooltip.push_str(&format!("\n实际执行 {} 次，累计 {}", a.count, a.label()));
            }
            let bar = column()
                .h(px(30.))
                .w(px(if compare { 6. } else { 10. }))
                .rounded_full()
                .overflow_hidden()
                .justify_end()
                .bg(rgb(colors().card))
                .child(
                    div()
                        .w_full()
                        .h(px(30. * (d.covered - d.parallel) as f32 / top))
                        .bg(rgb(if picked { colors().blue } else { colors().edge })),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(30. * d.parallel as f32 / top))
                        .bg(rgb(tone(1).line)),
                );
            let mut bars = row().gap(px(2.)).items_end().child(bar);
            if compare {
                let size = actual.map_or(0., |a| {
                    (30. * a.elapsed.num_seconds() as f32 / 60. / top).clamp(3., 30.)
                });
                bars = bars.child(
                    column()
                        .w(px(5.))
                        .h(px(30.))
                        .justify_end()
                        .rounded_full()
                        .bg(rgb(colors().card))
                        .child(
                            div()
                                .w_full()
                                .rounded_full()
                                .h(px(size))
                                .bg(rgb(colors().mint)),
                        ),
                );
            }
            let mut column = column()
                .id(("summary-day", i))
                .flex_1()
                .items_center()
                .rounded_md()
                .gap_1()
                .child(bars)
                .child(caption(WEEK[i]).text_size(px(11.)).text_color(rgb(color)))
                .tooltip(move |w, cx| calendar::hover_note(&tooltip).build(w, cx));
            if self.page == Page::Board
                && self.form.is_none()
                && !self.sending
                && self.nav.shift.is_none()
            {
                column = column
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors().hover)))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.panels.drawer = false;
                        app.go_day(day, w, cx);
                    }));
            }
            chart = chart.child(column);
        }
        chart
    }
    pub(super) fn week_summary(&self, height: f32, cx: &mut Context<Self>) -> Div {
        use gpui_kit::prelude::FluentBuilder as _;
        let selected = self.shown.view.date;
        let a = selected - Days::new(selected.weekday().num_days_from_monday().into());
        let b = a + Days::new(6);
        let t = totals_matching(&self.shown, a, b, |r| self.week_matches(r));
        let actual = self.actual_summary(a, b);
        let actor = self.week_actor_name().zip(self.week_actor_hint());
        let tracked = if t.planned == 0 {
            0.
        } else {
            t.done as f32 / t.planned as f32
        };
        let detail = |label, m| {
            row().justify_between().child(caption(label)).child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(minutes(m)),
            )
        };
        column()
            .flex_none()
            .mx_3()
            .mt_2()
            .mb_2()
            .p_3()
            .rounded_xl()
            .bg(rgb(colors().bg))
            .gap_1p5()
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("本周计划"))
                    .child(
                        caption(format!("{}–{}", a.format("%m/%d"), b.format("%m/%d")))
                            .text_size(px(11.)),
                    ),
            )
            .children(actor.map(|(name, hint)| {
                control("week-actor-summary")
                    .w_full()
                    .h(px(25.))
                    .px_1()
                    .gap_1()
                    .bg(rgb(colors().blue_fill))
                    .text_color(rgb(colors().blue))
                    .child(div().flex_1().truncate().text_size(px(12.)).child(name))
                    .child(icon(Icon::Close, colors().blue))
                    .tooltip(move |w, cx| {
                        calendar::hover_note(&format!("{hint}\n点击取消执行者筛选")).build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, _, cx| app.clear_week_actor(cx)))
            }))
            .when(t.blocks == 0, |p| {
                p.child(caption("本周暂无排期"))
                    .when(actual.is_some() && height > 675., |p| {
                        p.child(self.week_bars(a, cx))
                    })
            })
            .when(t.blocks > 0, |p| {
                p.child(
                    row()
                        .gap_1()
                        .items_baseline()
                        .child(title(minutes(t.covered)).flex_none().text_size(px(
                            if minutes(t.covered).len() > 5 {
                                18.
                            } else {
                                22.
                            },
                        )))
                        .child(
                            caption(format!("已排 {} 项", t.blocks))
                                .truncate()
                                .text_size(px(12.)),
                        ),
                )
                .child(
                    row()
                        .h(px(5.))
                        .my_1()
                        .rounded_full()
                        .bg(rgb(colors().blue_fill))
                        .child(
                            div()
                                .w(relative(tracked))
                                .h_full()
                                .rounded_full()
                                .bg(rgb(colors().mint)),
                        ),
                )
                .when(height > 675., |p| p.child(self.week_bars(a, cx)))
                .when(t.parallel > 0, |p| {
                    p.child(detail("其中并行", t.parallel))
                        .child(detail("计划累计", t.planned))
                })
                .when(t.parallel == 0, |p| p.child(detail("剩余", t.remaining())))
                .child(detail("已完成", t.done))
            })
            .children(actual.map(|a| {
                row().justify_between().child(caption("实际累计")).child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(colors().mint))
                        .child(a.label()),
                )
            }))
    }

    pub(super) fn root_link(&self, id: Id, home: Id, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.shown;
        let root = desk.view.cursor.root;
        if home == root || !desk.is_owner() || desk.session_id().is_some() {
            return None;
        }
        let env = self.room.visible_env(desk)?;
        let linked = env.members.iter().any(|m| m.scope == root && m.item == id);
        let label = row()
            .flex_none()
            .min_h(px(34.))
            .child(caption("总览").w(px(48.)));
        if linked {
            let mut line = label
                .child(icon(Icon::Check, colors().mint))
                .child(caption("已收录到根范围").text_color(rgb(colors().mint)));
            if desk.scope != root && self.page == Page::Board {
                line = line.child(
                    control("overview-root")
                        .child("查看")
                        .text_color(rgb(colors().blue))
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.follow_work(root, id, w, cx)),
                        ),
                );
            }
            return Some(line);
        }
        if !env.editable || !self.can_write() || self.page != Page::Board || desk.confirm {
            return None;
        }
        let base = env.cursor.clone();
        Some(
            label.child(
                control("collect-into-root")
                    .text_color(rgb(colors().blue))
                    .child(icon(Icon::Plus, colors().blue))
                    .child("收录到根范围")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(
                            "根范围将显示此工作。原归属不变，两个视图共享进度与时段。",
                        )
                        .build(w, cx)
                    })
                    .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                        if e.click_count() > 1
                            || app.sending
                            || app.shown.focus != Some(id)
                            || app.offline.is_some()
                            || app.shown.confirm
                        {
                            return;
                        }
                        if app.shown.view.cursor != base {
                            app.error = Some("工作区已变化，请重新核对收录状态。".into());
                            cx.notify();
                            return;
                        }
                        app.submit(
                            Source::Resource(
                                base.clone(),
                                ResourceEdit::Collect {
                                    scope: root,
                                    item: id,
                                },
                            ),
                            w,
                            cx,
                        );
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parallel_time_counts_the_union_even_with_three_jobs_and_touching_edges() {
        use chrono::TimeDelta as D;
        let span = |a, b| [(D::minutes(a), 1), (D::minutes(b), -1)];
        let mut edges = [
            span(60, 120),
            span(0, 60),
            span(30, 90),
            span(45, 75),
            span(180, 195),
        ]
        .concat();
        assert_eq!(coverage(&mut edges), (135, 60));
        assert_eq!(coverage(&mut [span(0, 60), span(0, 60)].concat()), (60, 60));
        assert_eq!(coverage(&mut [span(0, 60), span(60, 90)].concat()), (90, 0));
        assert_eq!(coverage::<D>(&mut []), (0, 0));
    }

    #[test]
    fn completed_minutes_are_not_free_time() {
        let mut t = Totals::default();
        t.add(90, false);
        t.add(30, true);
        assert_eq!(
            (t.blocks, t.planned, t.done, t.remaining()),
            (2, 120, 90, 30)
        );
    }
    #[test]
    fn event_labels_are_legible_in_light_and_dark() {
        for dark in [false, true] {
            for i in 0..13 {
                let t = palette(i, dark);
                let a = crate::appearance::tests::luminance(t.fill);
                let b = crate::appearance::tests::luminance(t.ink);
                assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5);
            }
        }
    }
}
