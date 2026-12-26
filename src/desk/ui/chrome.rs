use super::*;
use chrono::{Days, Utc};
use gpui_kit::prelude::FluentBuilder as _;

pub(super) use crate::components::{control, outline};

pub(super) use crate::components::{segment, segments};

pub(super) fn item_count(visible: usize, total: usize) -> String {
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
            .hover(|s| s.bg(rgb(colors().accent)))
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
        let (search_x, search_width) = search_bounds(width);
        let slot = (search_x - 184.).clamp(34., 204.);
        let brand_width = if slot >= 114. { slot } else { 34. };
        let tiny = width < 720.;
        let (label, hint) = if let Some(address) = self.shown.remote_address() {
            let user = self.shown.user_name();
            let marker = if brand_width >= 114. {
                format!("远程 · {user}")
            } else {
                "远".into()
            };
            let cursor = &self.shown.view.cursor;
            (
                title(marker).text_color(rgb(colors().accent)).truncate(),
                format!(
                    "TLS {address}  ·  {user}  ·  {}\n工作区 {}\n数据世代 {}\n范围 {}\n共享工作写入远端，私人会话保存在本机。点击打开今日手账。",
                    self.shown.user_id(),
                    cursor.root,
                    cursor.epoch,
                    self.shown.scope
                ),
            )
        } else {
            (
                brand(brand_width >= 114.),
                "主页 · 当前身份的今日手账".to_owned(),
            )
        };
        let mut leading = row().flex_1().min_w_0().gap_0p5().child(
            control("home")
                .w(px(brand_width))
                .px(px(5.))
                .justify_start()
                .child(label)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| app.open_home(w, cx))),
        );
        if width >= 600. {
            leading = leading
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
                .gap_1p5()
                .child(icon(Icon::Scope, colors().subtle))
                .child(div().min_w_0().text_size(px(12.)).truncate().child(label))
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
            .gap_1();
        if self.nav.finding && self.page == Page::Board && self.lookup.is_none() {
            return line
                .child(leading)
                .child(
                    div().w(px((width * 0.5).min(470.))).child(
                        Input::new(&self.search)
                            .aria_label("搜索工作项")
                            .w_full()
                            .bg(rgb(colors().field)),
                    ),
                )
                .child(
                    control("exit-search")
                        .child("取消")
                        .on_click(cx.listener(|app, _, w, cx| app.clear_search(w, cx))),
                )
                .child(div().flex_1());
        }
        let search = search_button(
            "header-search",
            if tiny {
                "查找"
            } else {
                "在当前范围查找"
            },
            search_width,
        )
        .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Find, w, cx)));
        let search = if self.page == Page::Board && self.nav.review_board {
            control("return-to-review")
                .flex_none()
                .px_2()
                .child(icon(Icon::Left, colors().accent))
                .child("返回核对")
                .when(!tiny, |b| b.child(caption("Ctrl P")))
                .on_click(cx.listener(|app, _, w, cx| app.navigate(Page::Review, w, cx)))
        } else {
            search
        };
        let right = row().flex_1().min_w_0().justify_end().gap_1();
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        let right = right.when(width >= 885., |r| {
            r.child(
                control("open-private-mail")
                    .child("私人摘录")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("来源与私人摘录    Ctrl Shift I")
                            .build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.open_mail(w, cx))),
            )
        });
        let right = right
            .child(self.activity_button(tiny, cx))
            .child(self.more_views(tiny, cx));
        #[cfg(all(feature = "team", target_os = "linux"))]
        let right = right.when(self.panes(width).rail == 0., |r| {
            r.child(self.account_button(cx))
        });
        let inset = if tiny { 6. } else { 13. };
        line.relative()
            .child(leading.max_w(px(search_x - inset - 5.)))
            .child(div().flex_1())
            .child(right.max_w(px(width - search_x - search_width - inset)))
            .when(self.lookup.is_none(), |r| {
                r.child(search.absolute().left(px(search_x)).top(px(7.)))
            })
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
                .child(caption(Preferences::week_label(hours)))
                .child(icon(Icon::Down, colors().muted))
                .tooltip("周历比例 · 标准为每小时 56 像素，或按窗口高度调整")
                .dropdown_menu(move |mut menu, _, _| {
                    for choice in Preferences::WEEK_HOURS {
                        let owner = owner.clone();
                        menu = menu.item(
                            PopupMenuItem::new(Preferences::week_label(choice))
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
    pub(super) fn open_remote(cx: &mut Context<Self>) {
        let origin = cx.weak_entity();
        crate::setup::remote::choose(cx, move |err, cx| {
            let _ = origin.update(cx, |app, cx| {
                app.error = Some(format!("无法打开远程窗口 · {err}"));
                cx.notify();
            });
        });
    }

    fn can_open_workspace(&self, cx: &App) -> bool {
        #[cfg(feature = "team")]
        if self.team_panel.editing() {
            return false;
        }
        #[cfg(feature = "inbox")]
        if self
            .inbox_drafts
            .values()
            .any(|v| !v.read(cx).value().trim().is_empty())
        {
            return false;
        }
        self.shown.is_owner()
            && self.shown.session_id().is_none()
            && self.offline.is_none()
            && !self.read_denied
            && !self.sending
            && self.queued.is_none()
            && self.form.is_none()
            && !self.shown.confirm
            && self.nav.shift.is_none()
            && self.shown.write_status() == WriteStatus::Ready
            && self.chat_rename.is_none()
            && self.unsent.is_empty()
            && !self.room.unsaved(cx)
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
                    if let Some(entity) = owner.upgrade()
                        && entity.read(cx).shown.is_owner()
                        && entity.read(cx).shown.session_id().is_none()
                    {
                        let view = owner.clone();
                        menu = menu.item(
                            PopupMenuItem::new("在新窗口打开其他工作区…")
                                .disabled(!entity.read(cx).can_open_workspace(cx))
                                .on_click(move |_, _, cx| {
                                    if !view
                                        .upgrade()
                                        .is_some_and(|e| e.read(cx).can_open_workspace(cx))
                                    {
                                        return;
                                    }
                                    let origin = view.clone();
                                    crate::setup::choose_window(cx, move |err, cx| {
                                        let _ = origin.update(cx, |app, cx| {
                                            app.error =
                                                Some(format!("无法打开工作区选择窗口 · {err}"));
                                            cx.notify();
                                        });
                                    });
                                }),
                        );
                    }
                    let view = owner.clone();
                    menu = menu.item(PopupMenuItem::new("在新窗口连接远程工作区…").on_click(
                        move |_, _, cx| {
                            let _ = view.update(cx, |_, cx| Self::open_remote(cx));
                        },
                    ));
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
        self.nav.cancel_search(Arc::make_mut(&mut self.shown));
        self.search
            .update(cx, |s, cx| s.set_value(self.nav.query.clone(), w, cx));
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn toolbar(
        &self,
        width: f32,
        graph_controls: Option<Div>,
        cx: &mut Context<Self>,
    ) -> Div {
        let date = self.shown.view.date;
        let compact = width < 766.;
        let mut bar = row()
            .flex_none()
            .px(px(16.))
            .h(px(PAGE_BAR))
            .gap_2()
            .border_b_1()
            .border_color(rgb(colors().border));
        if self.page == Page::Review && self.nav.review_board {
            bar = bar.child(
                control("show-comparison")
                    .px_1()
                    .child(icon(Icon::Left, colors().muted))
                    .child("计划对照")
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.nav.review_board = false;
                        cx.notify();
                    })),
            );
        }
        let label = match self.nav.mode {
            Mode::Items if self.nav.in_inbox() => "收件箱".to_string(),
            Mode::Items => "工作项".to_string(),
            Mode::Graph => "关系图".to_string(),
            Mode::Week | Mode::Month => format!("{} 月", date.month()),
        };
        if width >= 410. || self.nav.mode != Mode::Items {
            let label = title(label)
                .min_w_0()
                .text_size(px(15.))
                .id("board-page-name");
            bar = bar.child(match self.nav.mode {
                Mode::Month => label
                    .cursor_pointer()
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(format!(
                            "{} 年 {} 月 · 点击回到今天",
                            date.year(),
                            date.month()
                        ))
                        .build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Today, w, cx))),
                Mode::Week => label
                    .cursor_pointer()
                    .tooltip(move |w, cx| {
                        let monday = date - Days::new(date.weekday().num_days_from_monday().into());
                        gpui_kit::component::tooltip::Tooltip::new(format!(
                            "{} – {} · 点击回到今天",
                            monday,
                            monday + Days::new(6)
                        ))
                        .build(w, cx)
                    })
                    .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Today, w, cx))),
                Mode::Items if !self.nav.in_inbox() => label.tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(format!("排期参考日 {}", date))
                        .build(w, cx)
                }),
                _ => label,
            });
        }
        if self.nav.mode == Mode::Items {
            if !self.nav.multi && !self.nav.in_inbox() {
                bar = bar.child(self.work_filter(cx));
            }
        } else if self.nav.mode != Mode::Graph && self.page == Page::Board {
            bar = bar
                .child(day_arrow("prev", -1, false, cx))
                .child(day_arrow("next", 1, false, cx));
        }
        bar = bar.child(graph_controls.unwrap_or_else(|| div().flex_1()));
        #[cfg(feature = "inbox")]
        if self.nav.in_inbox() {
            if width >= 460.
                && let Some(n) = self.inbox_count()
            {
                bar = bar.child(caption(format!("{n} 项待整理")));
            }
            if self.shown.can_write_work() && self.can_write() {
                bar = bar.child(
                    primary_button("inbox-add-top", "＋ 记收件")
                        .h(px(30.))
                        .on_click(cx.listener(|a, _, w, cx| a.new_capture(w, cx))),
                );
            }
            return bar;
        }
        if self.nav.mode != Mode::Graph {
            let mut switch = segments();
            for (mode, label, hint) in [
                (Mode::Week, "周", "周历    F6"),
                (Mode::Month, "月", "月历    F7"),
                (Mode::Items, "工作项", "全部工作、收件与批量排期    F8"),
            ] {
                let b = segment(
                    label,
                    mode == self.nav.mode && !self.nav.in_inbox(),
                    if mode == Mode::Items { 54. } else { 30. },
                )
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.nav.mode != mode || app.nav.in_inbox() {
                        app.set_mode(mode, w, cx);
                    }
                }));
                switch = switch.child(b);
            }
            bar = bar.child(switch);
        }
        if self.page == Page::Review || self.nav.in_inbox() {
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
            if self.nav.multi {
                bar = bar.child(
                    control("multi")
                        .child("取消多选")
                        .on_click(cx.listener(|app, _, _, cx| app.toggle_selection(cx))),
                );
                return bar.child(
                    control("mark-all")
                        .ml_1()
                        .child("全选")
                        .on_click(cx.listener(|app, _, _, cx| app.mark_all(cx))),
                );
            }
            let mut new = clickable("create")
                .h(px(34.))
                .px_2()
                .gap_1p5()
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("新建工作    A").build(w, cx)
                })
                .ml_2()
                .bg(primary_surface())
                .text_color(rgb(colors().inverse))
                .hover(|s| s.bg(rgb(colors().ink_hover)))
                .child(icon(Icon::Plus, colors().inverse))
                .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Add, w, cx)));
            if !compact && self.nav.mode != Mode::Graph {
                new = new
                    .child("新建工作")
                    .font_weight(FontWeight::SEMIBOLD)
                    .px_3();
            }
            bar = bar.child(new);
        }
        bar
    }

    pub(super) fn board_content(
        &self,
        width: f32,
        height: f32,
        inspector_visible: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let body = (height - PAGE_BAR - 2.).max(120.);
        if self.page == Page::Review && !self.nav.review_board {
            return self.plan_comparison(width, height, cx);
        }
        let content = match self.nav.mode {
            Mode::Items => {
                let indices = self.nav.indices(&self.shown);
                self.agenda(indices, width, body, inspector_visible, cx)
            }
            Mode::Graph => return self.graph(width, height, inspector_visible, cx),
            Mode::Week if self.first_work() => self.start_here(cx),
            Mode::Week | Mode::Month => {
                self.calendar_grid(self.nav.mode == Mode::Month, width, body, cx)
            }
        };
        column()
            .flex_1()
            .overflow_hidden()
            .child(self.toolbar(width, None, cx))
            .child(content)
    }

    pub(super) fn details_panel(&self, width: f32, resizable: bool, cx: &mut Context<Self>) -> Div {
        row()
            .relative()
            .flex_none()
            .items_stretch()
            .w(px(width))
            .border_l_1()
            .border_color(rgb(colors().border))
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

    pub(super) fn start_here(&self, cx: &mut Context<Self>) -> Div {
        let prompt = column()
            .w_full()
            .max_w(px(390.))
            .gap_3()
            .child(
                row().child(icon(Icon::Calendar, colors().accent)).child(
                    caption(self.shown.scope_label())
                        .text_color(rgb(colors().info))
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
        let prompt = prompt
            .child(
                div()
                    .text_color(rgb(colors().subtle))
                    .child("先写下工作名称。可以稍后再安排时间。"),
            )
            .child(
                primary_button(
                    "first",
                    if self.shown.scopes.len() > 1 {
                        "在此范围新建工作"
                    } else {
                        "新建第一项工作"
                    },
                )
                .mt_1()
                .h(px(40.))
                .on_click(cx.listener(|app, _, w, cx| app.new_work(w, cx))),
            )
            .child(div().mt_3().h(px(1.)).bg(rgb(colors().border)))
            .child(
                control("agents")
                    .h(px(38.))
                    .child(icon(Icon::Chat, colors().accent))
                    .child("连接 OpenCode 或 Codex")
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| app.open_agent_settings(w, cx))),
            );
        column()
            .flex_1()
            .items_center()
            .justify_center()
            .p_4()
            .child(prompt)
    }
}
pub(super) fn key(text: &str) -> Div {
    // Prototype `kbd`: 11px faint on a hairline cap, no fill.
    mono(text)
        .text_size(px(11.))
        .text_color(rgb(colors().muted))
        .px(px(5.))
        .py(px(1.))
        .rounded(px(4.))
        .border_1()
        .border_color(rgb(colors().border))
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
