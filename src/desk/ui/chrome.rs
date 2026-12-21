use super::*;
use chrono::{Days, Utc};
use gpui_kit::prelude::FluentBuilder as _;

pub(super) use crate::components::{control, outline};

pub(super) fn segments() -> Div {
    row()
        .flex_none()
        .rounded(px(10.))
        .p(px(3.))
        .gap_0()
        .bg(rgb(colors().card))
}
pub(super) fn segment(label: &'static str, active: bool, width: f32) -> Stateful<Div> {
    control(label)
        .h(px(28.))
        .w(px(width))
        .px_0()
        .rounded(px(7.))
        .text_size(px(14.))
        .text_color(rgb(colors().subtle))
        .when(active, |b| {
            b.bg(rgb(colors().bg))
                .shadow_sm()
                .text_color(rgb(colors().text))
                .font_weight(FontWeight::SEMIBOLD)
        })
        .child(label)
}

fn item_count(visible: usize, total: usize) -> String {
    if visible == total {
        format!("{total} 项")
    } else {
        format!("{visible} / {total} 项")
    }
}

// Prefer the object being visited over a long hierarchy of ancestors.
// The complete path is available as the location control's tooltip.
fn scope_tail(path: &str, leaf: &str, budget: f32) -> String {
    let units = |s: &str| {
        s.chars()
            .map(|c| if c.is_ascii() { 1. } else { 2. })
            .sum::<f32>()
    };
    let mut tail = path;
    if units(tail) <= budget {
        return path.to_owned();
    }
    // Scope names themselves can contain slashes. Never split the leaf.
    while tail.len() > leaf.len() {
        let Some((_, next)) = tail.split_once(" / ") else {
            break;
        };
        tail = next;
        if units(tail) + 5. <= budget {
            return format!("… / {tail}");
        }
    }
    leaf.to_owned()
}
pub(super) fn minutes(m: i64) -> String {
    match (m / 60, m % 60) {
        (0, m) => format!("{m}m"),
        (h, 0) => format!("{h}h"),
        (h, m) => format!("{h}h{m:02}m"),
    }
}
fn day_arrow(id: &'static str, n: i32, month: bool, cx: &mut Context<Workbench>) -> Stateful<Div> {
    control(id)
        .w(px(26.))
        .px_0()
        .child(icon(
            if n < 0 { Icon::Left } else { Icon::Right },
            colors().subtle,
        ))
        .on_click(cx.listener(move |app, _, w, cx| app.shift_day(n, month, w, cx)))
}

#[derive(Clone)]
struct Resize;
impl Render for Resize {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size(px(1.))
    }
}

impl Workbench {
    fn divider(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        div()
            .absolute()
            .left(px(-3.))
            .h_full()
            .w(px(6.))
            .id("resize")
            .cursor_col_resize()
            .hover(|s| s.bg(rgb(colors().blue)))
            .on_drag(Resize, |_, _, _, cx| cx.new(|_| Resize))
            .on_drag_move(
                cx.listener(|app, e: &gpui_kit::DragMoveEvent<Resize>, w, cx| {
                    app.nav.detail_width =
                        Some((w.viewport_size().width - e.event.position.x).to_f64() as f32);
                    cx.notify();
                }),
            )
            .on_click(cx.listener(|app, e: &gpui_kit::ClickEvent, _, cx| {
                if e.click_count() == 2 {
                    app.nav.detail_width = None;
                    cx.notify()
                }
            }))
    }
    pub(super) fn header(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let compact = width < 950.;
        let tiny = width < 720.;
        let mut leading = row().flex_1().min_w_0().gap_0p5().child(
            control("home")
                .px_1()
                .child(brand(!compact))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("主页 · 根范围今日手账").build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| app.open_home(w, cx))),
        );
        if !tiny {
            leading = leading
                .child(div().w(px(1.)).h(px(16.)).mx_1().bg(rgb(colors().border)))
                .child(self.tool(Task::Back, cx).px_1())
                .child(self.tool(Task::Forward, cx).px_1());
        }
        let path = scope_caption(&self.shown, self.shown.scope);
        let leaf = self
            .shown
            .scopes
            .iter()
            .find(|s| s.id == self.shown.scope)
            .map_or(path.as_str(), |s| s.name.as_str());
        let label = scope_tail(&path, leaf, if width >= 1440. { 22. } else { 10. });
        leading = leading.child(
            control("where")
                .flex_shrink(1.)
                .min_w_0()
                .px_1()
                .gap_1()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(label),
                )
                .child(icon(Icon::Down, colors().muted))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(format!(
                        "{path}   ·   切换范围   Ctrl Shift S"
                    ))
                    .build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| app.open_scopes(w, cx))),
        );
        let line = row()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .px(px(if tiny { 6. } else { 13. }))
            .gap_1()
            .bg(rgb(colors().panel))
            .border_b_1()
            .border_color(rgb(colors().border));
        if self.nav.finding {
            return line
                .child(leading)
                .child(
                    div().w(px((width * 0.5).min(470.))).child(
                        Input::new(&self.search)
                            .aria_label("搜索工作项")
                            .w_full()
                            .bg(rgb(colors().bg)),
                    ),
                )
                .child(
                    control("exit-search")
                        .child("取消")
                        .on_click(cx.listener(|app, _, w, cx| app.clear_search(w, cx))),
                )
                .child(div().flex_1());
        }
        let mut views = row()
            .flex_none()
            .gap_0p5()
            .rounded_lg()
            .bg(rgb(colors().hover))
            .p(px(2.));
        let (calendar, _) = self.nav.calendar.tab();
        let choices = [
            (Some(calendar), "日程", Icon::Calendar),
            (None, "手账", Icon::Book),
            (Some(Mode::Graph), "关系图", Icon::Graph),
        ];
        for (mode, label, kind) in choices {
            let active = match mode {
                None => self.page == Page::Scopes && self.room.is_journal(),
                Some(Mode::Graph) => {
                    matches!(self.page, Page::Board | Page::Review) && self.nav.mode == Mode::Graph
                }
                Some(_) => {
                    matches!(self.page, Page::Board | Page::Review) && self.nav.mode != Mode::Graph
                }
            };
            let ink = if active {
                colors().blue
            } else {
                colors().subtle
            };
            views = views.child(
                control(label)
                    .h(px(29.))
                    .gap_1()
                    .px(px(if width >= 1180. {
                        12.
                    } else if tiny {
                        7.
                    } else {
                        8.
                    }))
                    .text_color(rgb(ink))
                    .when(active, |v| {
                        v.bg(rgb(colors().bg))
                            .shadow_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(width >= 870. || width < 490., |v| v.child(icon(kind, ink)))
                    .when(width >= 490., |v| v.child(label))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| match mode {
                        None => app.open_room_tab(scopes::Tab::Journal, w, cx),
                        Some(m) => app.set_mode(m, w, cx),
                    })),
            );
        }

        let mut right = row().flex_1().min_w_0().justify_end().gap_1();
        if !tiny {
            right = right.child(self.tool(Task::Preferences, cx).px_1());
        }
        if !tiny && self.page != Page::Review {
            right = right.child(self.tool(Task::Find, cx).px_1());
        }
        for (task, label, selected) in [
            (Task::Plans, "审阅", self.page == Page::Review),
            (Task::Chat, "会话", self.page == Page::Chat),
        ] {
            let pending = task == Task::Plans && self.has_pending_plan();
            let ink = if selected {
                colors().blue
            } else if pending {
                colors().amber
            } else {
                colors().subtle
            };
            let (_, _, _, glyph) = task.info();
            let tip = task.hint(&self.shown);
            right = right.child(
                control(label)
                    .px(px(if tiny { 4. } else { 7. }))
                    .gap_1()
                    .text_color(rgb(ink))
                    .child(icon(glyph, ink))
                    .when(!compact, |b| {
                        b.child(if pending { "待审阅" } else { label })
                    })
                    .when(selected, |b| b.bg(rgb(colors().select)))
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, w, cx| app.perform(task, w, cx))),
            );
        }
        let right = right.child(self.more_views(tiny, cx));
        #[cfg(all(feature = "team", target_os = "linux"))]
        let right = right
            .child(self.center_button(cx))
            .child(self.account_button(cx));
        line.child(leading).child(views).child(right)
    }

    pub(super) fn week_zoom(&self, cx: &mut Context<Self>) -> Div {
        use crate::appearance::{Preferences, preferences, save_preferences};
        use gpui_kit::component::{
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let owner = cx.weak_entity();
        let hours = preferences().week_hours();
        div().flex_none().child(
            Button::new("calendar-zoom")
                .ghost()
                .tab_stop(false)
                .child(caption(format!("{hours} 小时")).text_size(px(14.)))
                .child(icon(Icon::Down, colors().muted))
                .tooltip("周历一次显示的小时数")
                .dropdown_menu(move |mut menu, _, _| {
                    for choice in Preferences::WEEK_HOURS {
                        let owner = owner.clone();
                        menu = menu.item(
                            PopupMenuItem::new(format!("{} 小时", choice))
                                .checked(choice == hours)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |app, cx| {
                                        if choice == preferences().week_hours() {
                                            return;
                                        }
                                        if let Err(error) =
                                            save_preferences(preferences().with_week_hours(choice))
                                        {
                                            app.error = Some(error);
                                        }
                                        cx.refresh_windows();
                                        cx.notify();
                                    });
                                }),
                        );
                    }
                    menu
                }),
        )
    }
    fn more_views(&self, tiny: bool, cx: &mut Context<Self>) -> Div {
        use gpui_kit::component::{
            IconName, Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let owner = cx.weak_entity();
        let selected = (self.page == Page::Scopes).then(|| self.room.tab());
        let mut more = div().flex_none().rounded_md();
        if selected.is_some_and(|s| s != scopes::Tab::Journal) {
            more = more.bg(rgb(colors().bg))
        }
        more.child(
            Button::new("more-views")
                .small()
                .ghost()
                .tab_stop(false)
                .icon(IconName::Ellipsis)
                .tooltip("更多视图、命令与外观")
                .dropdown_menu(move |mut menu, window, cx| {
                    menu = menu
                        .scrollable(true)
                        .max_h(window.viewport_size().height - px(66.));
                    let view = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new("目录与集合")
                            .checked(selected.is_some_and(|tab| tab != scopes::Tab::Journal))
                            .on_click(move |_, w, cx| {
                                let _ = view.update(cx, |app, cx| {
                                    app.open_room_tab(scopes::Tab::Directory, w, cx)
                                });
                            }),
                    );
                    let mut extra = vec![];
                    if tiny {
                        extra.extend([Task::Find, Task::Back, Task::Forward]);
                    }
                    extra.extend([
                        Task::Preferences,
                        Task::Log,
                        Task::Undo,
                        Task::Redo,
                        Task::NewWindow,
                    ]);
                    menu = menu.separator();
                    for task in extra {
                        let view = owner.clone();
                        let Some(entity) = owner.upgrade() else {
                            return menu;
                        };
                        let app = entity.read(cx);
                        menu = menu.item(
                            PopupMenuItem::new(task.info().0)
                                .disabled(!app.enabled(task))
                                .on_click(move |_, w, cx| {
                                    let _ = view.update(cx, |app, cx| app.perform(task, w, cx));
                                }),
                        );
                    }
                    let view = owner.clone();
                    menu = menu.item(PopupMenuItem::new("命令面板    Ctrl Shift P").on_click(
                        move |_, w, cx| {
                            let _ =
                                view.update(cx, |app, cx| app.open_panel(Panel::Actions, w, cx));
                        },
                    ));
                    crate::Appearance::menu(menu.separator())
                }),
        )
    }

    pub(super) fn clear_search(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.nav.finding = false;
        self.nav.query.clear();
        self.search.update(cx, |s, cx| s.set_value("", w, cx));
        self.nav.reset_focus(Arc::make_mut(&mut self.shown));
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn toolbar(
        &self,
        width: f32,
        camera: Option<canvas::camera::Frame>,
        cx: &mut Context<Self>,
    ) -> Div {
        self.board_toolbar(width, camera, None, cx)
    }
    fn board_toolbar(
        &self,
        width: f32,
        camera: Option<canvas::camera::Frame>,
        visible: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Div {
        let date = self.shown.view.date;
        let compact = width < 766.;
        let mut bar = row()
            .flex_none()
            .px(px(if compact { 16. } else { 26. }))
            .h(px(if compact { 62. } else { 76. }))
            .gap_1();
        let label = match self.nav.mode {
            Mode::Items => "日程".to_string(),
            Mode::Graph => "关系图".to_string(),
            Mode::Week => {
                let first = date - Days::new(date.weekday().num_days_from_monday().into());
                let last = first + Days::new(6);
                if compact {
                    format!("{}–{}", first.format("%m/%d"), last.format("%m/%d"))
                } else if first.month() == last.month() {
                    format!("{}月{}日 – {}日", first.month(), first.day(), last.day())
                } else {
                    format!(
                        "{}月{}日 – {}月{}日",
                        first.month(),
                        first.day(),
                        last.month(),
                        last.day()
                    )
                }
            }
            Mode::Month => format!("{} 年 {} 月", date.year(), date.month()),
        };
        if width >= 410. || self.nav.mode != Mode::Items {
            bar = bar.child(
                title(label)
                    .min_w_0()
                    .text_size(px(if compact { 19. } else { 25. })),
            );
        }
        if width >= 930. && self.nav.mode == Mode::Week {
            bar = bar.child(caption(format!(" {} 年 ", date.year())));
        }
        if !compact && self.nav.mode == Mode::Graph {
            bar = bar.child(caption(date.format("%m 月 %d 日").to_string()).ml_2());
        }
        if self.nav.mode == Mode::Items {
            if !self.nav.multi && self.page == Page::Board {
                bar = bar.child(self.work_filter(cx))
            }
            if !compact && let Some(visible) = visible {
                let (visible, total) = self.item_counts(visible);
                bar = bar.child(caption(item_count(visible, total)));
            }
            if !self.nav.multi && self.page == Page::Board && width >= 560. {
                bar = bar.child(caption(format!("排期参考日 {}", date.format("%m/%d"))).ml_2());
            }
        } else if self.nav.mode != Mode::Graph && self.page == Page::Board {
            bar = bar
                .child(day_arrow("prev", -1, false, cx))
                .child(day_arrow("next", 1, false, cx));
            if width > 525. {
                bar = bar.child(
                    control("go-today")
                        .child(caption("今天"))
                        .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Today, w, cx))),
                );
            }
        }
        bar = bar.child(div().flex_1());
        if let Some(frame) = camera {
            bar = bar.child(frame.controls(cx));
        }
        if self.nav.mode != Mode::Graph {
            if self.nav.mode == Mode::Week && width > 720. {
                bar = bar.child(self.week_zoom(cx));
            }
            let mut switch = segments();
            for (mode, label, hint) in [
                (Mode::Week, "周", "周历    F6"),
                (Mode::Month, "月", "月历    F7"),
                (Mode::Items, "工作项", "全部工作、收件与批量排期    F8"),
            ] {
                let wide = mode == Mode::Items;
                let b = segment(
                    label,
                    mode == self.nav.mode,
                    match (compact, wide) {
                        (true, true) => 57.,
                        (true, false) => 32.,
                        (false, true) => 76.,
                        (false, false) => 46.,
                    },
                )
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.nav.mode != mode {
                        app.set_mode(mode, w, cx);
                    }
                }));
                switch = switch.child(b);
            }
            bar = bar.child(switch);
        }
        if self.page == Page::Review {
            return bar;
        }
        if self.nav.multi && self.nav.mode != Mode::Items {
            return bar.child(
                control("end-multi")
                    .child(format!("取消多选 · {}", self.nav.marked.len()))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.nav.clear_marks();
                        cx.notify();
                    })),
            );
        }
        if self.shown.can_write_work() && !self.first_work() {
            if !self.shown.view.rows.is_empty() && self.nav.mode == Mode::Items && width >= 475. {
                let mut multi = control("multi")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("选择多项工作").build(w, cx)
                    })
                    .ml_2()
                    .child(icon(
                        Icon::Multi,
                        if self.nav.multi {
                            colors().blue
                        } else {
                            colors().text
                        },
                    ))
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.toggle_selection(cx);
                    }));
                if !compact {
                    multi = multi.child(if self.nav.multi { "取消" } else { "多选" });
                }
                bar = bar.child(multi);
            }
            if self.nav.multi {
                return bar.child(
                    control("mark-all")
                        .ml_1()
                        .child("全选")
                        .on_click(cx.listener(|app, _, _, cx| app.mark_all(cx))),
                );
            }
            let mut new = clickable("create")
                .px_2()
                .gap_1p5()
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("新建工作    A").build(w, cx)
                })
                .ml_2()
                .bg(rgb(colors().blue))
                .text_color(rgb(colors().bg))
                .hover(|s| s.bg(rgb(colors().sky)).text_color(rgb(colors().bg)))
                .child(icon(Icon::Plus, colors().bg))
                .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Add, w, cx)));
            if !compact {
                new = new
                    .child("新建工作")
                    .font_weight(FontWeight::SEMIBOLD)
                    .px_3();
            }
            bar = bar.child(new);
        }
        bar
    }

    pub(super) fn board_content(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let body = (height - if width < 766. { 62. } else { 76. }).max(120.);
        let mut visible = None;
        let content = match self.nav.mode {
            Mode::Items => {
                let indices = self.nav.indices(&self.shown);
                visible = Some(indices.len());
                self.agenda(indices, width, body, cx)
            }
            Mode::Graph => return self.graph(width, cx),
            Mode::Week if self.first_work() => self.start_here(width, cx),
            Mode::Week | Mode::Month => {
                self.calendar_grid(self.nav.mode == Mode::Month, width, body, cx)
            }
        };
        column()
            .flex_1()
            .overflow_hidden()
            .child(self.board_toolbar(width, None, visible, cx))
            .child(content)
    }

    pub(super) fn details_panel(&self, width: f32, resizable: bool, cx: &mut Context<Self>) -> Div {
        row()
            .relative()
            .flex_none()
            .items_stretch()
            .w(px(width))
            .child(self.inspector(width, cx))
            .when(resizable, |b| b.child(self.divider(cx)))
    }
    pub(in crate::desk) fn first_work(&self) -> bool {
        self.page == Page::Board
            && self.nav.mode == Mode::Week
            && self.shown.view.rows.is_empty()
            && self.shown.can_write_work()
            && !self.nav.multi
            && self.nav.calendar_details == navigation::CalendarDetails::Work
    }

    pub(super) fn start_here(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let mut prompt = column()
            .w_full()
            .max_w(px(390.))
            .gap_3()
            .child(
                row().child(icon(Icon::Calendar, colors().blue)).child(
                    caption(self.shown.scope_label())
                        .text_color(rgb(colors().sky))
                        .truncate(),
                ),
            )
            .child(
                title(
                    if self.shown.view.date
                        == Utc::now().with_timezone(&self.shown.zone).date_naive()
                    {
                        "今天想完成什么？"
                    } else {
                        "想安排什么工作？"
                    },
                )
                .text_size(px(24.)),
            );
        if let Some(form) = &self.form {
            prompt = prompt.child(self.edit_form(form, width.min(390.), cx));
        } else {
            prompt = prompt
                .child(
                    div()
                        .text_color(rgb(colors().subtle))
                        .child("先写下工作名称。可以稍后再安排时间。"),
                )
                .child(
                    primary(button(
                        "first",
                        if self.shown.scopes.len() > 1 {
                            "在此范围新建工作"
                        } else {
                            "新建第一项工作"
                        },
                    ))
                    .mt_1()
                    .h(px(40.))
                    .on_click(cx.listener(|app, _, w, cx| app.new_work(w, cx))),
                )
                .child(div().mt_3().h(px(1.)).bg(rgb(colors().border)))
                .child(
                    control("agents")
                        .h(px(38.))
                        .child(icon(Icon::Chat, colors().blue))
                        .child("连接 OpenCode 或 Codex")
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| app.open_agent_settings(w, cx))),
                );
        }
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .p_4()
            .child(prompt)
    }
}
pub(super) fn key(text: &str) -> Div {
    mono(text)
        .text_size(px(12.))
        .text_color(rgb(colors().subtle))
        .px_1()
        .rounded_sm()
        .bg(rgb(colors().card))
        .border_1()
        .border_color(rgb(colors().rule))
}

#[cfg(test)]
mod tests {
    use super::{item_count, scope_tail};
    #[test]
    fn work_count_distinguishes_no_matches_from_an_empty_workspace() {
        assert_eq!(item_count(0, 0), "0 项");
        assert_eq!(item_count(0, 562), "0 / 562 项");
        assert_eq!(item_count(2, 562), "2 / 562 项");
        assert_eq!(item_count(562, 562), "562 项");
    }

    #[test]
    fn location_keeps_the_leaf_when_shortening_its_ancestry() {
        assert_eq!(scope_tail("工作室 / 交付", "交付", 16.), "工作室 / 交付");
        assert_eq!(
            scope_tail("工作室 / 设计 / 甲 / 乙", "甲 / 乙", 6.),
            "甲 / 乙"
        );
        assert_eq!(scope_tail("工作室 / 设计 / 交付", "交付", 10.), "… / 交付");
    }
}
