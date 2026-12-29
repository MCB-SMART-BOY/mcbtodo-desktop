use super::*;
use chrono::{Days, Utc};
use gpui_kit::prelude::FluentBuilder as _;

pub(super) use crate::components::{control, outline};

pub(super) use crate::components::{segment, segments};

// The same measured left slot drives both visible buttons and their overflow
// actions, including the widths between the compact and regular headers.
struct HeaderSlots {
    inset: f32,
    leading: f32,
    brand: f32,
    history: bool,
    scope_label: bool,
}

impl HeaderSlots {
    fn new(width: f32, search_x: f32) -> Self {
        let inset = if width <= 620. { 6. } else { 13. };
        let leading = search_x - inset - 5.;
        let slot = (leading - 166.).clamp(34., 204.);
        let brand = if slot >= 114. { slot } else { 34. };
        let history = leading >= brand + 54. + 28.;
        let scope_label = leading - brand - if history { 54. } else { 2. } >= 76.;
        Self {
            inset,
            leading,
            brand,
            history,
            scope_label,
        }
    }
}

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
        let slots = HeaderSlots::new(width, search_x);
        let brand_width = slots.brand;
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
        let mut leading = row().w(px(slots.leading)).flex_none().gap_0p5().child(
            control("home")
                .w(px(brand_width))
                .px(px(5.))
                .justify_start()
                .child(label)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| {
                    if app.begin_shell_navigation(w, cx) {
                        app.open_home(w, cx);
                    }
                })),
        );
        if slots.history {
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
                .aria_label(format!("工作区 · {path}"))
                .when(slots.scope_label, |b| {
                    b.child(div().min_w_0().text_size(px(12.)).truncate().child(label))
                        .child(icon(Icon::Down, colors().muted))
                })
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(format!(
                        "{path}   ·   工作区    /    切换范围 Ctrl Shift S"
                    ))
                    .build(w, cx)
                })
                .on_click(cx.listener(|app, _, w, cx| {
                    if app.begin_shell_navigation(w, cx) {
                        app.workspace_open = true;
                        w.focus(&app.focus, cx);
                        cx.notify();
                    }
                })),
        );
        let line = row()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .px(px(slots.inset))
            .gap_1();
        if !self.task_center_active()
            && self.nav.finding
            && self.page == Page::Board
            && self.lookup.is_none()
        {
            return line
                .child(leading)
                .child(
                    div().w(px(search_width)).flex_none().child(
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
            if tiny { "搜索" } else { "全局搜索" },
            search_width,
            width,
        )
        .on_click(cx.listener(|app, _, w, cx| app.global_lookup(w, cx)));
        let return_to_review =
            !self.task_center_active() && self.page == Page::Board && self.nav.review_board;
        let search = if return_to_review {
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
        let right = row().flex_none().justify_end().gap_1().when(
            self.destination() == Some(shell::DrawerLink::Review),
            |r| {
                r.child(
                    control("close-review")
                        .aria_label("退出计划审阅")
                        .px_1()
                        .child(icon(Icon::Left, colors().muted))
                        .when(!tiny, |b| b.child("退出审阅"))
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new("退出审阅，保留已保存的草案")
                                .build(w, cx)
                        })
                        .on_click(cx.listener(|app, _, w, cx| app.close_review(w, cx))),
                )
            },
        );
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
            .child(self.more_views(!slots.history, return_to_review, cx));
        line.relative()
            .child(leading)
            .child(div().flex_1())
            .child(right)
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
        !cfg!(target_os = "android") && self.can_manage_workspace(cx)
    }

    #[cfg(target_os = "android")]
    pub(super) fn can_backup_workspace(&self, cx: &App) -> bool {
        self.shown.remote_address().is_none() && self.can_manage_workspace(cx)
    }

    fn can_manage_workspace(&self, cx: &App) -> bool {
        #[cfg(feature = "team")]
        if self.team_panel.editing() || self.background.has_review_draft(cx) {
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

    fn more_views(
        &self,
        include_history: bool,
        include_search: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        use gpui_kit::component::{
            Sizable as _,
            button::{Button, ButtonVariants as _},
            menu::{DropdownMenu as _, PopupMenuItem},
        };
        let owner = cx.weak_entity();
        div().flex_none().rounded_md().child(
            Button::new("more-views")
                .small()
                .ghost()
                .tab_stop(false)
                .child(crate::icons::icon_at(
                    crate::icons::Icon::More,
                    colors().subtle,
                    18.,
                ))
                .tooltip("更多视图与命令")
                .dropdown_menu(move |mut menu, window, cx| {
                    menu = menu
                        .scrollable(true)
                        .max_h(window.viewport_size().height - px(66.));
                    if let Some(entity) = owner.upgrade()
                        && entity.read(cx).shown.is_owner()
                        && entity.read(cx).shown.session_id().is_none()
                    {
                        let view = owner.clone();
                        menu = menu
                            .item(
                                PopupMenuItem::new("打开其他工作区…")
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
                            )
                            .separator();
                    }
                    let view = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(if cfg!(target_os = "android") {
                            "Android 当前仅支持本机工作区"
                        } else {
                            "在新窗口连接远程工作区…"
                        })
                        .disabled(cfg!(target_os = "android"))
                        .on_click(move |_, _, cx| {
                            let _ = view.update(cx, |_, cx| Self::open_remote(cx));
                        }),
                    );
                    #[cfg(target_os = "android")]
                    {
                        let view = owner.clone();
                        let allowed = owner
                            .upgrade()
                            .is_some_and(|e| e.read(cx).can_backup_workspace(cx));
                        menu = menu.item(
                            PopupMenuItem::new("备份本机工作区…")
                                .disabled(!allowed)
                                .on_click(move |_, _, cx| {
                                    if view
                                        .upgrade()
                                        .is_some_and(|e| e.read(cx).can_backup_workspace(cx))
                                    {
                                        (cx.global::<crate::AndroidHost>().backup)();
                                    }
                                }),
                        );
                        menu =
                            menu.item(PopupMenuItem::new("后台操作通知…").on_click(|_, _, cx| {
                                (cx.global::<crate::AndroidHost>().request_notifications)()
                            }));
                    }
                    let mut extra = vec![];
                    if include_search {
                        extra.push(Task::Find);
                    }
                    if include_history {
                        extra.extend([Task::Back, Task::Forward]);
                    }
                    if owner
                        .upgrade()
                        .is_some_and(|v| v.read(cx).settings.is_none())
                    {
                        extra.push(Task::Preferences);
                    }
                    extra.extend([Task::Log, Task::Undo, Task::Redo, Task::NewWindow]);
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
                    menu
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
        let compact = width < 546.;
        let mut bar = pane::bar();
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
            Mode::Week if width < 475. => format!("{} 月", date.month()),
            Mode::Week => crate::components::time_grid::week_label(date),
            Mode::Month => format!("{} 月", date.month()),
        };
        let small_label = width < 550. && label.len() > 18;
        let label = title(label)
            .min_w_0()
            .text_size(px(if small_label { 11. } else { 15. }))
            .id("board-page-name");
        let today_button = self.page == Page::Board && width >= 564.;
        bar = bar.child(match self.nav.mode {
            Mode::Month | Mode::Week => {
                let mut hint = if self.nav.mode == Mode::Month {
                    format!("{} 年 {} 月", date.year(), date.month())
                } else {
                    let monday = date - Days::new(date.weekday().num_days_from_monday().into());
                    format!("{} – {}", monday, monday + Days::new(6))
                };
                if !today_button {
                    hint.push_str(" · 点击回到今天");
                }
                label
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint.clone()).build(w, cx)
                    })
                    .when(!today_button, |b| {
                        b.cursor_pointer()
                            .on_click(cx.listener(|app, _, w, cx| app.perform(Task::Today, w, cx)))
                    })
            }
            Mode::Items if !self.nav.in_inbox() => label.tooltip(move |w, cx| {
                gpui_kit::component::tooltip::Tooltip::new(format!("排期参考日 {}", date))
                    .build(w, cx)
            }),
            _ => label,
        });
        if self.nav.mode == Mode::Items {
            if !self.nav.multi && !self.nav.in_inbox() {
                bar = bar.child(self.work_filter(cx));
            }
        } else if self.nav.mode != Mode::Graph && self.page == Page::Board {
            bar =
                bar.child(day_arrow("prev", -1, false, cx))
                    .child(day_arrow("next", 1, false, cx))
                    .when(today_button, |bar| {
                        bar.child(
                            control("calendar-today").px_1().child("今天").on_click(
                                cx.listener(|app, _, w, cx| app.perform(Task::Today, w, cx)),
                            ),
                        )
                    });
        }
        bar = bar.child(graph_controls.unwrap_or_else(|| div().flex_1()));
        if self.list_key() == Some(layout::ListKey::Schedule) && !self.nav.multi {
            bar = bar.child(self.reminder_button(cx));
        }
        if self.nav.mode == Mode::Week && width >= 652. {
            bar = bar.child(self.week_zoom(cx));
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
                    mode == self.nav.mode,
                    if mode == Mode::Items { 54. } else { 30. },
                );
                #[cfg(target_os = "android")]
                let b = if mode == Mode::Month {
                    b.accessibility_id("android-calendar-month")
                } else {
                    b
                };
                let b = b
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(hint).build(w, cx)
                    })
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
                    .w(px(99.))
                    .font_weight(FontWeight::MEDIUM);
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
        #[cfg(feature = "inbox")]
        if self.has_inbox_panel() {
            return self.inbox_panel(width, cx);
        }
        let body = (height - PAGE_BAR - 2.).max(120.);
        if self.page == Page::Review && !self.nav.review_board {
            return self.plan_comparison(width, height, cx);
        }
        let content = match self.nav.mode {
            Mode::Items => self.agenda(width, inspector_visible, cx),
            Mode::Graph => return self.graph(width, height, cx),
            Mode::Week if self.first_work() => self.start_here(cx),
            Mode::Week | Mode::Month => {
                self.calendar_grid(self.nav.mode == Mode::Month, width, body, cx)
            }
        };
        column()
            .flex_1()
            .overflow_hidden()
            .when(
                !(self.page == Page::Board
                    && self.nav.mode == Mode::Items
                    && self.nav.multi
                    && !self.nav.in_inbox()),
                |view| view.child(self.toolbar(width, None, cx)),
            )
            .child(content)
    }

    pub(super) fn pin_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let pinned = self.panels.schedule_detail.pinned();
        let label = if pinned {
            "取消固定详情栏"
        } else {
            "固定详情栏，随所选工作更新"
        };
        control("pin-calendar-panel")
            .size(px(32.))
            .px_0()
            .aria_label(label)
            .aria_selected(pinned)
            .when(pinned, |b| b.bg(rgb(colors().selected_tint)))
            .child(icon(
                Icon::Pin,
                if pinned {
                    colors().accent
                } else {
                    colors().muted
                },
            ))
            .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx))
            .on_click(cx.listener(|app, _, _, cx| {
                cx.stop_propagation();
                app.toggle_schedule_pin(cx)
            }))
    }

    pub(super) fn details_panel(&self, width: f32, resizable: bool, cx: &mut Context<Self>) -> Div {
        let mut pane = self.inspector(width, cx);
        if !resizable && let Some(feedback) = self.notice_bar(width - 24., cx) {
            pane = pane.child(row().flex_none().justify_center().py_2().child(feedback));
        }
        row()
            .relative()
            .flex_none()
            .items_stretch()
            .w(px(width))
            .child(pane)
            .when(resizable, |b| b.child(self.divider(cx)))
            .when(
                resizable
                    && self.form.is_none()
                    && self.list_key() == Some(layout::ListKey::Schedule),
                |b| {
                    b.child(
                        self.pin_button(cx)
                            .absolute()
                            .top(px((PAGE_BAR - 32.) / 2.))
                            .right(px(9.)),
                    )
                },
            )
    }
    pub(in crate::desk) fn first_work(&self) -> bool {
        self.page == Page::Board
            && self.nav.mode == Mode::Week
            && !self.nav.filtering()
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
            );
        #[cfg(target_os = "linux")]
        let prompt = prompt
            .child(div().mt_3().h(px(1.)).bg(rgb(colors().border)))
            .child(
                control("agents")
                    .h(px(38.))
                    .child(icon(Icon::Chat, colors().accent))
                    .child("Agent 程序与模型")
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
    use super::{HeaderSlots, item_count, scope_tail, search_bounds};
    #[test]
    fn narrow_headers_keep_search_clear_of_both_action_groups() {
        for width in 480..=2048 {
            let w = width as f32;
            let (x, field) = search_bounds(w);
            let slots = HeaderSlots::new(w, x);
            let scope = if slots.scope_label { 76. } else { 24. };
            let history = if slots.history { 54. } else { 2. };
            assert!(
                slots.brand + history + scope <= slots.leading,
                "left at {width}"
            );
            assert!(x + field + slots.inset + 68. <= w, "right at {width}");
        }
        assert!(HeaderSlots::new(680., search_bounds(680.).0).history);
    }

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
