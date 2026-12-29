//! This is a second control for the board date, never a second date cursor.
use super::*;
use chrono::{NaiveDate, TimeDelta, Utc};

const DAY: f32 = if cfg!(target_os = "android") {
    36.
} else {
    27.
};
const WEEKDAYS: f32 = 24.;
const MONTH_GAP: f32 = 10.;

pub(super) fn height(weeks: usize) -> f32 {
    if weeks == 0 {
        0.
    } else {
        HEADER + WEEKDAYS + MONTH_GAP + weeks as f32 * DAY
    }
}

pub(super) fn weeks(date: NaiveDate) -> usize {
    let first = calendar::month_start(date);
    (4..6)
        .find(|&i| (first + TimeDelta::weeks(i)).month() != date.month())
        .unwrap_or(6) as usize
}

impl Workbench {
    fn can_pick_day(&self, cx: &App) -> bool {
        self.page == Page::Board
            && self.shell_ready(cx)
            && !self.sending
            && !self.nav.multi
            && !self.nav.finding
            && !self.room.editing()
            && self.nav.shift.is_none()
    }

    pub(super) fn mini_month(&self, weeks: usize, cx: &mut Context<Self>) -> Div {
        let date = self.shown.view.date;
        let mut title = row().h(px(HEADER)).gap_0().child(
            control("toggle-mini-month")
                .flex_1()
                .min_w_0()
                .justify_start()
                .child(date.format("%Y 年 %-m 月").to_string())
                .child(icon(Icon::Down, colors().muted))
                .aria_label("收起小月历")
                .tooltip(|w, cx| Tooltip::new("收起小月历").build(w, cx))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.nav.ranges.show_month = false;
                    cx.notify();
                })),
        );
        for (id, name, icon, delta) in [
            ("mini-prev", "上个月", Icon::Left, -1),
            ("mini-next", "下个月", Icon::Right, 1),
        ] {
            title = title.child(
                control(id)
                    .px_0()
                    .w(px(HEADER - 4.))
                    .h(px(HEADER))
                    .child(icons::icon_at(icon, colors().muted, 14.))
                    .aria_label(name)
                    .tooltip(move |w, cx| Tooltip::new(name).build(w, cx))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.can_pick_day(cx) {
                            app.shift_day(delta, true, w, cx);
                        }
                    })),
            );
        }
        let mut month = column().gap_0().flex_none().child(title);
        let today = Utc::now().with_timezone(&self.shown.zone).date_naive();
        let first = calendar::month_start(date);
        let color = colors();
        month = month.child(
            row()
                .gap_0()
                .h(px(WEEKDAYS))
                .children(WEEK.map(|day| caption(day).text_size(px(11.)).text_center().flex_1())),
        );
        for i in 0..weeks {
            let monday = first + TimeDelta::weeks(i as i64);
            let mut week = row()
                .gap_0()
                .h(px(DAY))
                .rounded(px(6.))
                .when(monday == calendar::monday(date), |d| d.bg(rgb(color.soft)));
            for j in 0..7 {
                let day = monday + TimeDelta::days(j);
                let active = day == date;
                let label = div()
                    .size(px(24.))
                    .line_height(px(24.))
                    .text_center()
                    .text_size(px(12.))
                    .text_color(rgb(if day == today {
                        color.accent
                    } else if day.month() == date.month() {
                        color.text
                    } else {
                        color.muted
                    }))
                    .when(active || day == today, |d| {
                        d.font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(active, |d| {
                        d.rounded_full()
                            .bg(rgb(color.accent))
                            .text_color(rgb(color.inverse))
                    })
                    .child(day.day().to_string());
                week = week.child(
                    control(("mini-day", day.num_days_from_ce() as usize))
                        .px_0()
                        .flex_1()
                        .min_w_0()
                        .h(px(DAY))
                        .aria_label(day.to_string())
                        .aria_selected(active)
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !app.can_pick_day(cx) {
                                return;
                            }
                            if app.panels.drawer {
                                app.dismiss_drawer(w, cx);
                            }
                            if app.shown.view.date != day {
                                app.nav.retain_selection = app.nav.mode == Mode::Items;
                                app.set_date(day, w, cx);
                            }
                        })),
                );
            }
            month = month.child(week);
        }
        month.pb(px(MONTH_GAP))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn month_matches_board_mondays_without_a_spare_week() {
        let dec = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        let jan = NaiveDate::from_ymd_opt(2027, 1, 3).unwrap();
        assert_eq!(calendar::month_start(dec) + TimeDelta::days(34), jan);
        assert_eq!(calendar::monday(dec), calendar::month_start(jan));
        assert_eq!(weeks(dec), 5);
        assert_eq!(weeks(jan), 5);
        assert_eq!(weeks(NaiveDate::from_ymd_opt(2021, 2, 1).unwrap()), 4);
        assert_eq!(weeks(NaiveDate::from_ymd_opt(2020, 8, 31).unwrap()), 6);
        assert_eq!(weeks(NaiveDate::from_ymd_opt(2024, 2, 29).unwrap()), 5);
    }
}
