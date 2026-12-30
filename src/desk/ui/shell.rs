//! The frame owns the layout. Opening a pane never issues a business command.
use super::*;
mod ranges;
use crate::desk::schedule::Choice;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use layout::DrawerTarget;
use scope_folds::Tree;

// The same command drives the painted row and keyboard activation. Keep the
// scroll position in the transient projection, never in the target identity.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::desk) enum DrawerLink {
    #[cfg(feature = "inbox")]
    Inbox,
    Schedule,
    Journal,
    Week,
    Graph,
    SwitchScope,
    OpenPeriod,
    Directory,
    Review,
    Chat,
    #[cfg(feature = "team")]
    Center,
    #[cfg(feature = "team")]
    MyReviews,
    #[cfg(all(feature = "team", target_os = "linux"))]
    Identity,
    Settings,
}

#[derive(Clone, Copy)]
enum Reveal {
    Navigation,
    Tree,
    Scope(usize),
    Branch(usize),
    Document(usize),
    Work(usize),
    Footer,
}

const NAVIGATION: &[DrawerLink] = &[
    #[cfg(feature = "inbox")]
    DrawerLink::Inbox,
    DrawerLink::Schedule,
    DrawerLink::Journal,
    DrawerLink::Graph,
    DrawerLink::Week,
];
const COLLABORATION: &[DrawerLink] = &[
    DrawerLink::Review,
    DrawerLink::Chat,
    #[cfg(feature = "team")]
    DrawerLink::Center,
];
const FOOTER: &[DrawerLink] = &[
    #[cfg(feature = "team")]
    DrawerLink::MyReviews,
    #[cfg(all(feature = "team", target_os = "linux"))]
    DrawerLink::Identity,
    DrawerLink::Settings,
];

fn drawer_index(key: &str, index: Option<usize>, len: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    match key {
        "home" => Some(0),
        "end" => Some(last),
        "tab" | "down" | "j" => Some(index.map_or(0, |i| (i + 1) % len)),
        "backtab" | "up" | "k" => Some(index.and_then(|i| i.checked_sub(1)).unwrap_or(last)),
        _ => None,
    }
}

impl Workbench {
    pub(super) fn viewport_width(&self) -> f32 {
        self.panels.viewport
    }

    pub(super) fn toggle_list(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.nav.ranges.keys = false;
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
            return;
        }
        if self.separate_page() || self.activity_focus.is_some() {
            return;
        }
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        if self.private_mail.is_some() {
            return;
        }
        if self.page == Page::Chat {
            return self.toggle_chat_panel(true, w, cx);
        }
        let Some(key) = self.list_key() else {
            return;
        };
        #[cfg(feature = "inbox")]
        if key == layout::ListKey::Inbox && self.narrow_inbox() {
            return self.toggle_inbox_reader(w, cx);
        }
        if self.paper_space(self.viewport_width()) < pane::LIST_SPLIT {
            return self.show_drawer(true, w, cx);
        }
        pane::toggle_hidden(&mut self.panels.hidden_lists, key);
        cx.notify();
    }

    pub(super) fn list_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = self.list_key();
        pane::toggle("toggle-list", pane::Role::List, open, "列表").on_click(cx.listener(
            move |app, _, w, cx| {
                cx.stop_propagation();
                if key == app.list_key() {
                    app.toggle_list(w, cx)
                }
            },
        ))
    }

    pub(super) fn details_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle("toggle-details", pane::Role::Inspect, open, "详情").on_click(cx.listener(
            |app, _, w, cx| {
                cx.stop_propagation();
                app.details(w, cx)
            },
        ))
    }

    pub(super) fn toggle_rail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        } else if self.viewport_width() <= crate::components::SMALL_WINDOW {
            self.show_drawer(false, w, cx);
        } else {
            let visible = !self.panels.sidebar;
            if let Err(e) = self.panels.set_sidebar(visible, false) {
                self.error = Some(format!("未能记住侧栏偏好。{e}"));
            }
            cx.notify();
        }
    }

    pub(super) fn lost_access(&self) -> bool {
        self.read_denied
    }

    pub(super) fn connection_banner(&self, cx: &mut Context<Self>) -> Div {
        if self.lost_access() && self.shown.remote_address().is_some() {
            let (heading, hint, action) = if self.remote_unreachable {
                (
                    "远程连接中断",
                    "工作内容已隐藏，未发送的会话输入仍保留在此窗口。恢复连接后将核对原会话和回执。",
                    "重新连接  F5",
                )
            } else {
                (
                    "远程会话无访问权限",
                    "工作内容已隐藏。请联系管理者核对授权，或在新窗口中使用新的远程会话文件。",
                    "重新核对  F5",
                )
            };
            return column()
                .w_full()
                .max_w(px(480.))
                .rounded(px(12.))
                .border_1()
                .border_color(rgb(colors().rule))
                .bg(rgb(colors().panel))
                .gap_3()
                .p_6()
                .child(crate::components::brand(true))
                .child(title(heading).text_size(px(21.)))
                .child(caption(hint).whitespace_normal().line_height(px(21.)))
                .child(
                    primary_button("reconnect", action)
                        .h(px(36.))
                        .on_click(cx.listener(|app, _, w, cx| app.reconnect(w, cx))),
                )
                .child(
                    control("remote-login")
                        .child("在新窗口连接远程工作区…")
                        .text_color(rgb(colors().accent))
                        .on_click(cx.listener(|_, _, _, cx| Self::open_remote(cx))),
                );
        }
        let (hint, action) = if self.lost_access() {
            (
                "此会话已无权读取当前范围。请联系管理者核对授权或重新取得会话。",
                "重新核对  F5",
            )
        } else {
            ("连接已中断，保留上次内容和未发送的输入。", "重新连接  F5")
        };
        row()
            .px_4()
            .py_1()
            .flex_none()
            .flex_wrap()
            .child(caption(hint))
            .child(
                button("reconnect", action)
                    .on_click(cx.listener(|app, _, w, cx| app.reconnect(w, cx))),
            )
    }

    fn receipt_banner(&self, cx: &mut Context<Self>) -> Div {
        let hint = crate::workspace_client::pending_hint(self.shown.pending_reason());
        let panel = row().px_4().py_1().flex_wrap().flex_none();
        let Some(pending) = self
            .shown
            .pending_write()
            .filter(|_| !self.sending && self.offline.is_none())
        else {
            return panel.child(caption(hint));
        };
        let checking = self.checking == Some(pending);
        let mut panel = panel.child(caption(if checking {
            "原请求仍可能生效。请先核对工作状态，停止查询不会撤回操作。"
        } else {
            hint
        }));
        if checking {
            panel = panel.child(button("keep-checking", "继续查询").on_click(cx.listener(
                |app, _, _, cx| {
                    app.checking = None;
                    cx.notify();
                },
            )));
        }
        panel.child(
            button(
                "check-receipt",
                if checking {
                    "已核对，停止查询"
                } else {
                    "手动核对"
                },
            )
            .on_click(cx.listener(move |app, e: &gpui_kit::ClickEvent, w, cx| {
                if e.click_count() <= 1 && (app.checking == Some(pending)) == checking {
                    app.check_receipt(pending, w, cx);
                }
            })),
        )
    }

    pub(in crate::desk) fn task_center_active(&self) -> bool {
        #[cfg(feature = "team")]
        {
            self.background.viewing()
        }
        #[cfg(not(feature = "team"))]
        {
            false
        }
    }

    // Close the drawer before testing the review guard. A rejected navigation
    // must leave the feedback editor and its message visible, with focus back
    // in the center. Never send a second synthetic click to the old workspace.
    pub(super) fn begin_shell_navigation(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        if !self.leave_settings_for_navigation(w, cx) {
            return false;
        }
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        if !self.leave_private_mail(w, cx) {
            return false;
        }
        if self.weekly.is_open() {
            self.close_week(w, cx);
        }
        if self.activity_focus.is_some() {
            self.close_activity(w, cx);
        }
        #[cfg(feature = "team")]
        if self.background.viewing() {
            self.close_center(w, cx);
            return !self.background.viewing();
        }
        true
    }

    pub(super) fn surface(
        &mut self,
        width: f32,
        height: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let panes = self.panes(width);
        if !panes.drawer && self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        let height = (height - HEADER_HEIGHT).max(120.);
        let work_h = (height - GUTTER - 2.).max(120.);
        if self.weekly.is_open() || self.settings.is_some() {
            let page = if self.weekly.is_open() {
                self.week_paper(panes.paper_width(), work_h, cx)
            } else {
                self.settings_paper(panes.paper_width(), work_h, cx)
            };
            return self.work_paper(page, &panes, cx);
        }
        #[cfg(feature = "team")]
        if self.background.viewing() {
            return self.work_paper(self.center_paper(width, work_h, cx), &panes, cx);
        }
        let mut surface = column().flex_1().overflow_hidden();
        if self.offline.is_some() {
            surface = surface.child(self.connection_banner(cx));
        }
        if self.shown.write_needs_refresh() {
            let note = "写入已保存，等待刷新工作台。无需再次提交。";
            surface = surface.child(row().px_4().py_1().flex_none().child(caption(note)));
        } else if self.shown.pending_write().is_some() {
            surface = surface.child(self.receipt_banner(cx));
        } else if self.page == Page::Chat
            && let Some(note) = self.notice.as_deref()
        {
            surface = surface.child(row().px_4().py_1().flex_none().child(caption(note)));
        }
        if self.shown.write_cleanup_failed() {
            surface = surface.child(row().px_4().py_1().flex_none().child(caption(
                "本机核对记录未清理。下次打开会再次查询回执，不会重发请求。",
            )));
        }
        let mut work = row()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .flex_1()
            .overflow_hidden();
        if panes.list > 0. {
            work = work.child(self.local_list(panes.list, cx));
        }
        if self.page == Page::Chat {
            work = work.child(self.dialogue(width, work_h, w, cx));
        } else if panes.center > 0. {
            let list = match self.list_key() {
                #[cfg(feature = "inbox")]
                Some(layout::ListKey::Inbox) => !self.inbox_list_visible(panes.paper_width()),
                key => key.is_some() && panes.list == 0.,
            };
            let inspect = match self.page {
                Page::Review => self.panels.review_folded && self.review_can_fold(width),
                Page::Board => !panes.inspector && !self.first_work() && !self.panels.fold_form,
                Page::Scopes => self.prepare_reader(panes.paper_width()),
                _ => false,
            };
            let dock = pane::restore(
                (panes.list == 0.).then(|| self.reopen_rail(cx)).flatten(),
                list.then(|| self.list_toggle(false, cx)),
                inspect.then(|| self.details_toggle(false, cx)),
            );
            let body_h = pane::body_height(work_h, &dock);
            let body = if self.page == Page::Scopes {
                self.scopes(panes.paper_width(), body_h, cx)
            } else {
                self.board_content(
                    panes.paper_width().max(1.),
                    body_h,
                    panes.inspector && !panes.floating,
                    cx,
                )
            };
            work = work.child(
                column()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .child(body)
                    .children(dock),
            );
        }
        if self.page == Page::Review && panes.right > 0. {
            work = work.child(self.review_panel(panes.right, work_h, panes.center > 0., cx))
        } else if panes.inspector && !panes.floating {
            work = work.child(self.details_panel(panes.right, panes.center > 0., cx))
        }
        let content = self.work_paper(work, &panes, cx);
        surface = surface.child(content);
        #[cfg(feature = "team")]
        if let Some(recovery) = self.detached_editor_actions(cx) {
            surface = surface.child(recovery);
        }
        if !matches!(self.page, Page::Review | Page::Chat)
            && (self.error.is_some() || self.offline.is_some())
            && let Some(note) = self.feedback()
        {
            surface = surface.child(note.mx_12())
        }
        surface
    }

    pub(super) fn paper_space(&self, width: f32) -> f32 {
        (width - self.panels.rail(width) - pane::paper_inset(width)).max(1.)
    }

    pub(super) fn reopen_rail(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        (self.panels.rail(self.viewport_width()) == 0. && !self.panels.drawer)
            .then(|| self.rail_toggle(false, cx))
    }

    // The task center replaces the contents of this paper. There is no
    // underlying board or viewport-wide hit target to intercept navigation.
    fn work_paper(&self, work: Div, panes: &layout::Panes, cx: &mut Context<Self>) -> Div {
        let mut content = pane::work_area(self.viewport_width(), panes.rail);
        if panes.drawer {
            content = content.child(div().w(px(panes.rail)).flex_none());
        } else if panes.rail > 0. {
            // Only the rounded paper draws this edge. Keep the rail's content
            // width identical to the drawer, including its one-pixel inset.
            content = content.child(self.scope_rail(panes.rail, cx).border_r_0().pr(px(1.)))
        }
        content.child(pane::paper().child(work).child(paper_corners()))
    }

    fn drawer_rows(&self) -> Vec<(DrawerTarget, Reveal)> {
        use DrawerTarget::Link;
        if self.nav.ranges.keys {
            return self.range_rows();
        }
        if !self.panels.list_drawer {
            return NAVIGATION
                .iter()
                .chain(COLLABORATION)
                .chain(FOOTER)
                .map(|&link| {
                    (
                        Link(link),
                        match link {
                            DrawerLink::Settings => Reveal::Footer,
                            _ if NAVIGATION.contains(&link) => Reveal::Navigation,
                            _ => Reveal::Tree,
                        },
                    )
                })
                .collect();
        }
        if self.page == Page::Scopes && !self.room.is_journal() {
            return self
                .panels
                .directory_folds
                .rows(&self.shown.scopes)
                .into_iter()
                .enumerate()
                .map(|(i, source)| {
                    (
                        DrawerTarget::Scope(self.shown.scopes[source].id),
                        Reveal::Scope(i),
                    )
                })
                .collect();
        }
        let mut rows = vec![(Link(DrawerLink::Directory), Reveal::Navigation)];
        if self.page == Page::Scopes {
            rows.extend(
                self.document_targets()
                    .into_iter()
                    .map(|(i, t)| (t, Reveal::Document(i))),
            );
        } else {
            rows = self.range_rows();
            if self.nav.mode != Mode::Items {
                rows.extend(
                    self.schedule_indices()
                        .into_iter()
                        .enumerate()
                        .map(|(i, index)| {
                            (
                                DrawerTarget::Work(self.agenda_rows()[index].item.id),
                                Reveal::Work(i),
                            )
                        }),
                );
            }
        }
        rows
    }

    fn activate_drawer_target(
        &mut self,
        target: DrawerTarget,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use DrawerTarget::Link;
        if !matches!(
            target,
            DrawerTarget::Range(_) | DrawerTarget::Group(_) | Link(DrawerLink::Settings)
        ) && !self.begin_shell_navigation(w, cx)
        {
            return;
        }
        match target {
            DrawerTarget::Draft(..)
            | DrawerTarget::Pinned(_)
            | DrawerTarget::Resource(_)
            | DrawerTarget::Group(_)
            | Link(DrawerLink::OpenPeriod) => self.activate_document_target(target, true, w, cx),
            DrawerTarget::Range(c) => self.choose_range(c, cx),
            DrawerTarget::Work(id) => {
                if self.page == Page::Board
                    && self
                        .agenda_rows()
                        .iter()
                        .any(|r| r.item.id == id && !r.item.inbox && self.week_matches(r))
                    && !self.nav.multi
                {
                    self.pick_event(id, self.shown.view.date, w, cx);
                }
            }
            DrawerTarget::Scope(id) if !self.room.editing() => self.pick_scope(id, w, cx),
            DrawerTarget::Scope(_) => {
                self.error = Some("请先保存正文，或按 Esc 取消编辑。".into());
                cx.notify();
            }
            #[cfg(feature = "inbox")]
            Link(DrawerLink::Inbox) => self.open_inbox(None, w, cx),
            Link(DrawerLink::Schedule) => self.board_tab(self.nav.calendar.tab().0, w, cx),
            Link(DrawerLink::Week) => self.open_week(w, cx),
            Link(DrawerLink::Journal) => self.open_journal(w, cx),
            Link(DrawerLink::Graph) => self.board_tab(Mode::Graph, w, cx),
            Link(DrawerLink::SwitchScope) => self.open_scopes(w, cx),
            Link(DrawerLink::Directory) => self.manage_scopes(w, cx),
            Link(DrawerLink::Review) => self.perform(Task::Plans, w, cx),
            Link(DrawerLink::Chat) => self.perform(Task::Chat, w, cx),
            #[cfg(feature = "team")]
            Link(DrawerLink::Center) => self.open_center(w, cx),
            #[cfg(feature = "team")]
            Link(DrawerLink::MyReviews) => self.open_my_reviews(w, cx),
            #[cfg(all(feature = "team", target_os = "linux"))]
            Link(DrawerLink::Identity) => self.accounts(w, cx),
            Link(DrawerLink::Settings) => self.open_settings(w, cx),
        }
    }

    pub(super) fn drawer_keystroke(
        &mut self,
        event: &gpui_kit::KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut modifiers = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        let key = if key == "space" && modifiers.shift {
            modifiers.shift = false;
            "shift-space"
        } else {
            key
        };
        if !modifiers.modified() && key != "tab" {
            self.drawer_key(key, event.is_held, w, cx);
        }
    }

    pub(super) fn drawer_key(
        &mut self,
        key: &str,
        held: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let rows = self.drawer_rows();
        let index = rows
            .iter()
            .position(|(target, _)| Some(*target) == self.panels.drawer_target);
        if !held
            && index.is_some()
            && matches!(key, "left" | "right")
            && let Some(DrawerTarget::Scope(id)) = self.panels.drawer_target
        {
            Tree::Directory.key(self, id, key, cx);
            return;
        }
        if !held
            && index.is_some()
            && let Some(DrawerTarget::Range(Choice::Only(id))) = self.panels.drawer_target
        {
            let action = match key {
                "space" => Some(Choice::Toggle(id)),
                "shift-space" => Some(Choice::ToggleHome(id)),
                "left" | "right" => {
                    let expand = key == "right";
                    self.nav
                        .ranges
                        .folds
                        .branch_for_key(&self.shown.scopes, id, expand)
                        .map(|branch| Choice::Expand(Some(branch), expand))
                }
                _ => None,
            };
            if let Some(action) = action {
                self.choose_range(action, cx);
                return;
            }
        }
        if matches!(key, "enter" | "space") && !held {
            if let Some(i) = index {
                self.activate_drawer_target(rows[i].0, w, cx);
            }
            return;
        }
        let Some(next) = drawer_index(key, index, rows.len()) else {
            return;
        };
        let (target, reveal) = rows[next];
        self.panels.drawer_target = Some(target);
        match reveal {
            Reveal::Branch(i) => self.reveal_branch(i),
            Reveal::Scope(i) => self.panels.tree.scroll_to_item(i, ScrollStrategy::Nearest),
            Reveal::Document(i) => self.reveal_document_target(i),
            Reveal::Work(i) => {
                self.nav.ranges.viewport.scroll_to_bottom();
                self.panels
                    .work_scroll
                    .scroll_to_item(i, ScrollStrategy::Nearest);
            }
            _ => (),
        }
        self.panels.drawer_scroll.scroll_to_item(match reveal {
            Reveal::Navigation => 0,
            Reveal::Footer => 4,
            _ => 2,
        });
        cx.notify();
    }

    pub(super) fn drawer_mark(&self, target: DrawerTarget, button: Stateful<Div>) -> Stateful<Div> {
        button.when(
            (self.panels.drawer || self.nav.ranges.keys)
                && self.panels.drawer_target == Some(target),
            |b| {
                // Keep the measured hitbox and label origin identical on keyboard focus.
                b.child(
                    div()
                        .absolute()
                        .inset_0()
                        .border_1()
                        .border_color(rgb(colors().accent))
                        .rounded(px(6.)),
                )
            },
        )
    }

    pub(super) fn destination(&self) -> Option<DrawerLink> {
        use DrawerLink::*;
        if self.settings.is_some() {
            return Some(Settings);
        }
        #[cfg(feature = "team")]
        if self.task_center_active() {
            return Some(Center);
        }
        Some(match self.page {
            _ if self.weekly.is_open() => Week,
            Page::Chat => Chat,
            Page::Review => Review,
            #[cfg(feature = "inbox")]
            Page::Board if self.nav.in_inbox() => Inbox,
            Page::Board if self.nav.mode == Mode::Graph => Graph,
            Page::Board => Schedule,
            Page::Scopes if self.room.analysis() => Graph,
            Page::Scopes if self.room.is_journal() => Journal,
            Page::Scopes => Directory,
        })
    }

    fn nav_item(&self, target: DrawerLink, compact: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let (glyph, label) = match target {
            #[cfg(feature = "inbox")]
            DrawerLink::Inbox => (Icon::Inbox, "收件箱"),
            DrawerLink::Schedule => (Icon::Calendar, "日程"),
            DrawerLink::Journal => (Icon::Book, "手账"),
            DrawerLink::Graph => (Icon::Graph, "关系图"),
            DrawerLink::Week => (Icon::Calendar, "我的一周"),
            DrawerLink::Review => (Icon::Plan, "审阅"),
            DrawerLink::Chat => (Icon::Chat, "会话"),
            #[cfg(feature = "team")]
            DrawerLink::Center => (Icon::Run, "任务中心"),
            DrawerLink::Settings => (Icon::Settings, "设置"),
            DrawerLink::Directory => (Icon::Layers, "目录"),
            _ => unreachable!("commands are not page destinations"),
        };
        let active = self.destination() == Some(target);
        let link = DrawerTarget::Link(target);
        let line = if compact {
            control(label)
                .size(px(pane::ROW_HEIGHT))
                .px_0()
                .aria_label(label)
                .aria_selected(active)
                .when(active, |b| b.bg(rgb(colors().select)))
                .child(icon(
                    glyph,
                    if active {
                        colors().text
                    } else {
                        colors().muted
                    },
                ))
                .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
        } else {
            let line = pane::entry(label, glyph, label, None, active);
            match target {
                #[cfg(feature = "inbox")]
                DrawerLink::Inbox => line.child(rail_count(self.inbox_count())),
                DrawerLink::Review => line.child(rail_count(Some(
                    self.shown
                        .plans
                        .iter()
                        .filter(|p| p.status == PlanStatus::Draft)
                        .count(),
                ))),
                _ => line,
            }
        };
        self.drawer_mark(link, line)
            .on_click(cx.listener(move |app, _, w, cx| {
                cx.stop_propagation();
                app.activate_drawer_target(link, w, cx)
            }))
    }

    fn nav_group(
        &self,
        label: &'static str,
        links: &[DrawerLink],
        compact: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut group = column()
            .gap(px(1.))
            .flex_none()
            .when(compact, |g| g.items_center())
            .when(!compact, |g| g.child(pane::group(label)));
        for &target in links {
            let line = self.nav_item(target, compact, cx);
            #[cfg(feature = "team")]
            if !compact && target == DrawerLink::Center {
                // A separate target prevents a badge click from also opening
                // the unfiltered queue through the parent row.
                let mine = DrawerTarget::Link(DrawerLink::MyReviews);
                let count = self.review_count();
                let badge = self.drawer_mark(
                    mine,
                    control("nav-center-mine")
                        .h(px(32.))
                        .min_w(px(20.))
                        .px_0()
                        .text_size(px(12.))
                        .aria_label("本人待复核")
                        .text_color(rgb(if count.is_some_and(|n| n > 0) {
                            colors().amber
                        } else {
                            colors().muted
                        }))
                        .child(count.map_or_else(|| "—".into(), |n| n.to_string()))
                        .tooltip(|w, cx| {
                            Tooltip::new("查看本人待复核，横线表示尚未核对").build(w, cx)
                        })
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.activate_drawer_target(mine, w, cx)
                        })),
                );
                group = group.child(row().w_full().gap_0().child(line.flex_1()).child(badge));
                continue;
            }
            group = group.child(line);
        }
        group
    }

    fn rail_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle("toggle-rail", pane::Role::Global, open, "工作台").on_click(cx.listener(
            |app, _, w, cx| {
                cx.stop_propagation();
                app.toggle_rail(w, cx);
            },
        ))
    }

    fn scope_rail(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let compact = width < RAIL_LABELS;
        let content = pane::scroll("rail-scroll")
            .track_scroll(&self.panels.drawer_scroll)
            .min_h_0()
            .px(px(if compact { 4. } else { 9. }))
            .py(px(9.))
            .child(self.nav_group("工作", NAVIGATION, compact, cx))
            // Keep infrequent actions above the pinned identity. When the
            // window gets short, only this gap contracts before scrolling.
            .child(div().flex_1().min_h(px(20.)))
            .child(self.nav_group("协作", COLLABORATION, compact, cx))
            .child(div().h(px(8.)).flex_none())
            .child(self.nav_item(DrawerLink::Settings, compact, cx));
        let mut rail = pane::frame(pane::Role::Global, width).child(content);
        #[cfg(all(feature = "team", target_os = "linux"))]
        let (avatar, name) = self.rail_profile();
        #[cfg(not(all(feature = "team", target_os = "linux")))]
        let (avatar, name) = (
            icon(Icon::Scope, colors().accent),
            self.shown.user_name().to_owned(),
        );
        let role = identity_label(self.shown.is_owner(), self.shown.session_id().is_some());
        let who = format!("{} · {} · {}", name, role, self.shown.user_id());
        let identity = row()
            .id("rail-identity")
            .min_w_0()
            .gap_2()
            .child(avatar)
            .when(compact, |d| d.justify_center().h(px(36.)))
            .when(!compact, |d| {
                d.flex_1().child(
                    column()
                        .flex_1()
                        .min_w_0()
                        .gap_0()
                        .child(
                            caption(name)
                                .font_weight(FontWeight::MEDIUM)
                                .truncate()
                                .text_color(rgb(colors().text)),
                        )
                        .child(caption(role).truncate().text_size(px(10.))),
                )
            })
            .tooltip(move |w, cx| Tooltip::new(who.clone()).build(w, cx));
        #[cfg(all(feature = "team", target_os = "linux"))]
        let identity = {
            let target = DrawerTarget::Link(DrawerLink::Identity);
            self.drawer_mark(
                target,
                identity.cursor_pointer().on_click(
                    cx.listener(move |app, _, w, cx| app.activate_drawer_target(target, w, cx)),
                ),
            )
        };
        if compact {
            rail = rail.child(identity).child(
                pane::footer()
                    .px_0()
                    .justify_center()
                    .child(self.rail_toggle(true, cx)),
            );
        } else {
            let footer = pane::footer()
                .child(identity)
                .child(self.rail_toggle(true, cx));
            rail = rail.child(footer);
        }
        rail
    }

    // The service returns parents before children. Missing ancestors are
    // outside this user's visible tree and do not contribute indentation.
    pub(super) fn scope_depths(&self) -> Vec<usize> {
        let mut levels = std::collections::HashMap::with_capacity(self.shown.scopes.len());
        self.shown
            .scopes
            .iter()
            .map(|scope| {
                let depth = scope
                    .home
                    .and_then(|id| levels.get(&id))
                    .map_or(0, |n| n + 1);
                levels.insert(scope.id, depth);
                depth
            })
            .collect()
    }

    fn scope_rows(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let indices = self.panels.directory_folds.rows(&self.shown.scopes);
        let branches = Tree::Directory.branches(self, false);
        let counts = self
            .room
            .visible_env(&self.shown)
            .map(|env| {
                scope_tree::counts(
                    &self.shown.scopes,
                    env.items
                        .iter()
                        .filter(|item| !item.inbox)
                        .map(|item| (item.id, item.home)),
                    env.members.iter().map(|m| (m.scope, m.item)),
                )
            })
            .unwrap_or_default();
        uniform_list(
            "scope-tree",
            indices.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let i = *indices.get(i)?;
                        let scope = app.shown.scopes.get(i)?;
                        let id = scope.id;
                        let selected = id == app.shown.scope;
                        let mut entry = pane::entry(
                            ("tree-scope", i),
                            Icon::Folder,
                            scope.name.clone(),
                            None,
                            selected,
                        )
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.activate_drawer_target(DrawerTarget::Scope(id), w, cx)
                        }));
                        entry = app.drawer_mark(DrawerTarget::Scope(id), entry);
                        let count = counts.get(&id).copied();
                        if let Some(n) = count {
                            entry = entry
                                .child(caption(n.total.to_string()).text_size(px(11.)).flex_none());
                        }
                        if !selected && app.has_draft(id, cx) {
                            entry = entry.child(
                                caption("草稿")
                                    .text_size(px(11.))
                                    .flex_none()
                                    .text_color(rgb(colors().amber)),
                            );
                        }
                        Some(branches.line(app, i, entry, count, cx))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.panels.tree)
        .flex_1()
    }

    fn schedule_indices(&self) -> Vec<usize> {
        let desk = &self.shown;
        let mut indices = self
            .agenda_rows()
            .iter()
            .enumerate()
            .filter(|(_, r)| {
                !r.item.inbox
                    && self.week_matches(r)
                    && (r.item.status.is_active()
                        || self.panels.include_history
                        || desk.focus == Some(r.item.id))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        indices.sort_by_cached_key(|&i| {
            let row = &self.agenda_rows()[i];
            let block = navigation::day_block(row, desk).or(row.item.block);
            (
                !row.item.status.is_active(),
                block.is_none(),
                block.map(|b| b.start),
                row.item.id,
            )
        });
        indices
    }

    fn schedule_list(&self, indices: Vec<usize>, visible: usize, cx: &mut Context<Self>) -> Div {
        let count = indices.len();
        let list = uniform_list(
            "day-work",
            count,
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let r = app.agenda_rows().get(*indices.get(i)?)?;
                        let id = r.item.id;
                        let target = DrawerTarget::Work(id);
                        let selected = app.shown.focus == Some(id)
                            && app.nav.calendar_details == navigation::CalendarDetails::Work;
                        let slot = navigation::day_block(r, &app.shown).or(r.item.block);
                        let label = if !r.item.status.is_active() {
                            inspect::work_status(r.item.status).to_string()
                        } else if let Some(block) = slot {
                            let date = block.start.with_timezone(&app.shown.zone).date_naive();
                            let day = if date
                                == chrono::Utc::now()
                                    .with_timezone(&app.shown.zone)
                                    .date_naive()
                            {
                                "今天".to_owned()
                            } else {
                                date.format("%-m 月 %-d 日").to_string()
                            };
                            format!("{day} {}", agenda::time_label(&app.shown, block))
                        } else {
                            r.item.due.map_or_else(
                                || "待安排".into(),
                                |d| format!("{} 截止", d.format("%-m 月 %-d 日")),
                            )
                        };
                        let name = r.item.title.clone();
                        let hint = format!(
                            "{name}\n{}\n{label} · {id}",
                            scope_caption(&app.shown, r.item.home)
                        );
                        let line = pane::entry_mark_inline(
                            ("schedule-work", i),
                            div()
                                .size(px(8.))
                                .flex_none()
                                .rounded_full()
                                .bg(rgb(app.scope_tone(r.item.home).line)),
                            name,
                            Some(label),
                            selected,
                        )
                        .tooltip(move |w, cx| calendar::hover_note(&hint).build(w, cx))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            app.activate_drawer_target(target, w, cx)
                        }));
                        Some(app.drawer_mark(target, line))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.panels.work_scroll)
        .flex_1()
        .min_h_0();
        let heading = row()
            .px(px(9.))
            .h(px(ranges::WORK_HEADER))
            .flex_none()
            .child(if cfg!(feature = "team") && self.nav.mode == Mode::Week {
                self.schedule_actor(cx).w_full()
            } else {
                pane::group("工作").px_0()
            });
        column().flex_none().child(heading).when(visible > 0, |d| {
            d.child(ranges::list_frame(
                visible,
                pane::SUMMARY_HEIGHT,
                count,
                &self.panels.work_scroll,
                list,
            ))
        })
    }

    fn local_list(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let schedule = self.page == Page::Board;
        let directory = self.page == Page::Scopes && !self.room.is_journal();
        let name = if schedule {
            "日程"
        } else if directory {
            "目录"
        } else {
            "手账"
        };
        let mut list = pane::frame(pane::Role::List, width).child(pane::header(name));
        let mut content = column().flex_1().min_h_0().pt(px(8.)).px(px(9.));
        if directory {
            content = content
                .child(
                    row()
                        .flex_none()
                        .justify_between()
                        .child(pane::group("工作范围"))
                        .children(Tree::Directory.actions(self, cx)),
                )
                .child(self.scope_rows(cx));
        } else if schedule {
            content = content.child(self.range_filter(cx));
        } else {
            let target = DrawerTarget::Link(DrawerLink::Directory);
            let count = self
                .shown
                .view
                .rows
                .iter()
                .filter(|r| !r.item.inbox)
                .count();
            let dir = pane::entry(
                "schedule-directory",
                Icon::Folder,
                self.shown.scope_label().to_string(),
                Some(format!("{count} 项工作 · 浏览目录")),
                false,
            )
            .child(icon(Icon::Right, colors().muted))
            .on_click(cx.listener(move |app, _, w, cx| app.activate_drawer_target(target, w, cx)));
            content = content
                .child(pane::group("工作范围"))
                .child(self.drawer_mark(target, dir))
                .child(pane::rule());
            content = content.child(self.resource_tree(cx));
        }
        let mut footer = pane::footer()
            .children(self.reopen_rail(cx))
            .child(self.list_toggle(true, cx));
        if schedule && self.nav.mode != Mode::Items {
            let shown = self.panels.include_history;
            footer = footer.child(
                button(
                    "show-finished",
                    if shown {
                        "隐藏已结束"
                    } else {
                        "显示已结束"
                    },
                )
                .flex_1()
                .child(icon(Icon::Multi, colors().subtle))
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.panels.include_history = !shown;
                    cx.notify();
                })),
            );
        } else if directory {
            footer = footer.child(button("choose-scope", "切换范围").flex_1().on_click(
                cx.listener(|app, _, w, cx| {
                    app.activate_drawer_target(DrawerTarget::Link(DrawerLink::SwitchScope), w, cx)
                }),
            ));
        }
        list = list.child(content).child(footer);
        list
    }

    fn show_drawer(&mut self, list: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.completing = None;
        self.nav.ranges.keys = false;
        self.panels.drawer = true;
        self.panels.list_drawer = list;
        self.panels.drawer_focus = w.focused(cx);
        self.panels.drawer_scroll.set_offset(Default::default());
        self.panels.drawer_target = self.drawer_rows().first().map(|(t, _)| *t);
        match self.panels.drawer_target {
            Some(DrawerTarget::Range(_)) => self.reveal_branch(0),
            Some(DrawerTarget::Scope(_)) => {
                let anchor = self
                    .panels
                    .directory_folds
                    .anchor(&self.shown.scopes, self.shown.scope);
                self.panels.drawer_target = Some(DrawerTarget::Scope(anchor));
                self.scroll_directory(anchor);
            }
            _ => (),
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }
    pub(super) fn dismiss_drawer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.nav.ranges.keys = false;
        self.panels.drawer = false;
        self.panels.list_drawer = false;
        if let Some(focus) = self.panels.drawer_focus.take() {
            w.focus(&focus, cx);
        }
        cx.notify();
    }

    fn board_tab(&mut self, mode: Mode, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.room.editing()
            || self.sending
            || self.nav.shift.is_some()
            || self.shown.confirm
        {
            self.error = Some("请先完成当前编辑或退出确认。".into());
            cx.notify();
            return;
        }
        self.remember();
        self.notice = self.nav.switch_view(mode, Arc::make_mut(&mut self.shown));
        self.activate(Page::Board, w, cx);
    }

    pub(super) fn notice_bar(&self, width: f32, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if matches!(self.page, Page::Chat | Page::Review)
            || self.error.is_some()
            || self.offline.is_some()
        {
            return None;
        }
        let note = self.notice.as_ref().filter(|s| !s.is_empty()).or_else(|| {
            if self.page != Page::Board || !matches!(self.nav.mode, Mode::Week | Mode::Month) {
                return None;
            }
            self.segment_alert
                .as_ref()
                .filter(|a| !self.read_denied && a.current(&self.shown))
                .map(|a| &a.text)
        })?;
        let action = self.recent_edit.as_ref().and_then(|edit| {
            if &edit.text != note || edit.seq != self.shown.view.cursor.seq {
                return None;
            }
            [Task::Redo, Task::Undo]
                .into_iter()
                .find(|&task| self.enabled(task))
        });
        let resume = self.resume_created_id();
        let hidden = self
            .recent_edit
            .as_ref()
            .filter(|e| {
                e.text == *note
                    && e.seq == self.shown.view.cursor.seq
                    && self.page == Page::Board
                    && self.nav.filtering()
            })
            .and_then(|_| self.nav.ranges.hidden_creation(&self.shown));
        let space = if action.is_some() { 94. } else { 26. }
            + if resume.is_some() || hidden.is_some() {
                114.
            } else {
                0.
            };
        let full = note.clone();
        let mut feedback = row()
            .id("feedback")
            .occlude()
            .gap_2()
            .px_3()
            .py_1()
            .rounded_lg()
            .bg(rgb(colors().text))
            .text_size(px(13.))
            .text_color(rgb(colors().bg))
            .child(
                div()
                    .id("feedback-label")
                    .min_w_0()
                    .truncate()
                    .max_w(px((width - space).clamp(55., 580.)))
                    .child(note.clone())
                    .tooltip(move |w, cx| Tooltip::new(full.clone()).build(w, cx)),
            );
        if let Some(id) = resume {
            feedback = feedback.child(
                clickable("resume-created")
                    .text_color(rgb(colors().bg))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("继续排期")
                    .on_click(cx.listener(move |app, _, w, cx| app.resume_created(id, w, cx))),
            );
        } else if let Some(id) = hidden {
            feedback = feedback.child(
                clickable("show-created")
                    .text_color(rgb(colors().bg))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("显示这项工作")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.sending
                            || app.form.is_some()
                            || app.nav.ranges.hidden_creation(&app.shown) != Some(id)
                            || app.page != Page::Board
                            || !app.shell_ready(cx)
                        {
                            return;
                        }
                        app.nav.ranges.include_created_home(&app.shown);
                        #[cfg(feature = "team")]
                        {
                            app.nav.week_executor = None;
                        }
                        app.nav.query.clear();
                        app.nav.filter = Filter::All;
                        app.sync_schedule();
                        app.select(id, cx);
                        app.request_details(w);
                        app.nav.reveal_cursor(&app.shown);
                    })),
            );
        }
        if let Some(action) = action {
            let tip = action.label(&self.shown);
            let seq = self.shown.view.cursor.seq;
            feedback = feedback
                .on_hover(cx.listener(move |app, over: &bool, _, _| {
                    if let Some(edit) = app.recent_edit.as_mut()
                        && edit.seq == seq
                        && app.notice.as_ref() == Some(&edit.text)
                    {
                        edit.idle_since = (!*over).then(std::time::Instant::now);
                    }
                }))
                .child(
                    clickable("last-edit")
                        .px_2()
                        .text_color(rgb(colors().bg))
                        .font_weight(FontWeight::SEMIBOLD)
                        .hover(|s| s.bg(rgb(colors().subtle)).text_color(rgb(colors().bg)))
                        .child(action.info().0)
                        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                        .on_click(cx.listener(move |app, _, w, cx| app.perform(action, w, cx))),
                );
        }
        Some(feedback)
    }

    pub(super) fn decorate(
        &self,
        mut root: Div,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        // A floating inspector occludes the entire calendar, including
        // the scrim. Leave all grid hit targets exposed during a drag.
        // GPUI refreshes on drop and Escape, restoring the same inspector
        // without changing the user's pane size or navigation history.
        let calendar_drag = self.page == Page::Board
            && matches!(self.nav.mode, Mode::Week | Mode::Month)
            && self.form.is_none()
            && cx.has_active_drag();
        let panes = self.panes(width);
        if panes.floating && !calendar_drag {
            root = root.child(
                pane::overlay()
                    .top(px(HEADER_HEIGHT))
                    .child(
                        pane::scrim("dismiss-calendar-inspector").on_click(cx.listener(
                            |app, _, w, cx| {
                                cx.stop_propagation();
                                app.details(w, cx);
                            },
                        )),
                    )
                    .child(
                        self.details_panel(panes.right, false, cx)
                            .shadow(crate::components::flyout_shadow()),
                    ),
            );
        }
        if !panes.inspector
            && !calendar_drag
            && let Some(peek) = self.work_peek(width, height, cx)
        {
            return root.child(peek);
        }
        // A full sheet hosts its own receipt. On a split view keep Undo in
        // the center pane, clear of all editable inspector fields.
        let folded =
            self.panels.fold_form && self.form.as_ref().is_some_and(|f| f.page == self.page);
        if folded {
            // Keep a collapsed editor reachable. Board commands deliberately
            // stay disabled until this draft is saved or explicitly cancelled.
            root = root.child(
                row().absolute().bottom(px(10.)).right(px(10.)).child(
                    row()
                        .id("resume-editor")
                        .occlude()
                        .gap_1()
                        .px_2()
                        .py_1()
                        .rounded_lg()
                        .bg(rgb(colors().panel))
                        .border_1()
                        .border_color(rgb(colors().border))
                        .shadow(crate::components::paper_shadow())
                        .child(caption("编辑已收起"))
                        .child(
                            control("cancel-folded")
                                .text_color(rgb(colors().red))
                                .child("取消编辑")
                                .on_click(cx.listener(|app, _, w, cx| {
                                    if app.panels.fold_form {
                                        app.cancel_form(w, cx);
                                        cx.notify();
                                    }
                                })),
                        )
                        .child(self.details_toggle(false, cx)),
                ),
            );
        } else if !calendar_drag
            && !panes.floating
            && !(panes.inspector && panes.center == 0.)
            && let Some(feedback) = self.notice_bar(
                width - 102. - if panes.inspector { panes.right } else { 0. },
                cx,
            )
        {
            let reserved = if panes.inspector { panes.right } else { 0. };
            root = root.child(
                row()
                    .absolute()
                    .bottom(px(
                        if panes.rail == 0. || panes.list > 0. || self.nav.in_inbox() {
                            64.
                        } else {
                            9.
                        },
                    ))
                    .left(px(51.))
                    .right(px(51. + reserved))
                    .justify_center()
                    .child(pane::appear("receipt-entry", feedback)),
            );
        }
        root
    }

    // One focus context for both temporary drawers, irrespective of which
    // page is underneath. No page action is reachable through the scrim.
    pub(super) fn navigation_drawer(&self, body: Div, width: f32, cx: &mut Context<Self>) -> Div {
        let root = window_content()
            .relative()
            .key_context("DailyDrawer")
            .track_focus(&self.focus)
            .on_action(cx.listener(|app, _: &Back, w, cx| app.dismiss_drawer(w, cx)))
            .on_action(
                cx.listener(|app, _: &DrawerNext, w, cx| app.drawer_key("tab", false, w, cx)),
            )
            .on_action(
                cx.listener(|app, _: &DrawerPrev, w, cx| app.drawer_key("backtab", false, w, cx)),
            )
            .on_action(cx.listener(|app, _: &Exit, w, cx| {
                if app.can_close(w, cx) {
                    w.remove_window()
                }
            }))
            .on_action(
                cx.listener(|app, _: &OpenPanel, w, cx| app.open_panel(Panel::Actions, w, cx)),
            )
            .on_action(cx.listener(|app, _: &PickScope, w, cx| {
                if app.begin_shell_navigation(w, cx) {
                    app.open_scopes(w, cx);
                }
            }))
            .on_key_down(cx.listener(|app, event: &gpui_kit::KeyDownEvent, w, cx| {
                app.drawer_keystroke(event, w, cx);
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body);
        let panel = if self.panels.list_drawer {
            self.local_list(pane::list_width(width).min((width - 40.).max(160.)), cx)
        } else {
            self.scope_rail(RAIL_WIDTH, cx).pb(px(GUTTER))
        };
        root.child(
            pane::overlay()
                .top(px(HEADER_HEIGHT))
                .child(panel.shadow(flyout_shadow()))
                .child(
                    pane::scrim("close-tree").on_click(cx.listener(|a, _, w, cx| {
                        cx.stop_propagation();
                        a.dismiss_drawer(w, cx)
                    })),
                ),
        )
    }

    fn journal_target(&mut self, id: Id, cx: &mut Context<Self>) -> bool {
        if self.sending
            || self.form.is_some()
            || self.room.editing()
            || self.page != Page::Scopes
            || !self.room.is_journal()
        {
            return false;
        }
        if !self.shown.view.rows.iter().any(|r| r.item.id == id) {
            self.notice = Some("这项工作不在当前视图，重新打开所属范围后再操作。".into());
            cx.notify();
            return false;
        }
        self.nav.clear_marks();
        self.select(id, cx);
        true
    }
    pub(super) fn inspect_journal_work(&mut self, id: Id, _w: &mut Window, cx: &mut Context<Self>) {
        if self.journal_target(id, cx) {
            self.panels.journal_work = Some(id)
        }
    }
    pub(super) fn toggle_journal_work(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.journal_target(id, cx) {
            if self.enabled(Task::Done) {
                self.perform(Task::Done, w, cx)
            } else {
                self.panels.journal_work = Some(id)
            }
        }
    }
    pub(super) fn schedule_journal_work(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.journal_target(id, cx) {
            self.panels.journal_work = Some(id);
            self.perform(Task::Schedule, w, cx)
        }
    }
}

fn rail_count(n: Option<usize>) -> Div {
    div()
        .flex_none()
        .text_right()
        .text_size(px(11.))
        .text_color(rgb(colors().muted))
        .child(match n {
            None => "—".to_owned(),
            Some(0) => String::new(),
            Some(n) => n.to_string(),
        })
}
fn identity_label(owner: bool, session: bool) -> &'static str {
    match (owner, session) {
        (true, false) => "本机库主",
        (true, true) => "管理会话",
        (false, true) => "普通会话",
        (false, false) => "当前成员",
    }
}

#[cfg(test)]
mod tests {
    use super::{COLLABORATION, FOOTER, NAVIGATION, drawer_index, identity_label};

    #[test]
    fn drawer_navigation_wraps_and_recovers_after_a_target_disappears() {
        assert_eq!(drawer_index("backtab", Some(0), 4), Some(3));
        assert_eq!(drawer_index("tab", Some(3), 4), Some(0));
        assert_eq!(drawer_index("down", None, 4), Some(0));
        assert_eq!(drawer_index("up", None, 4), Some(3));
        assert_eq!(drawer_index("end", Some(1), 4), Some(3));
        assert_eq!(drawer_index("home", Some(1), 4), Some(0));
        assert_eq!(drawer_index("down", None, 0), None);
        assert_eq!(drawer_index("enter", None, 4), None);
    }

    #[test]
    fn drawer_navigation_and_footer_have_unique_targets() {
        let links = [NAVIGATION, COLLABORATION, FOOTER].concat();
        for (i, link) in links.iter().enumerate() {
            assert!(!links[..i].contains(link), "duplicate {link:?}");
        }
    }

    #[test]
    fn local_owner_requires_both_owner_and_no_session() {
        assert_eq!(identity_label(true, false), "本机库主");
        assert_eq!(identity_label(true, true), "管理会话");
        assert_eq!(identity_label(false, true), "普通会话");
        for (owner, session) in [(true, true), (false, true), (false, false)] {
            assert_ne!(identity_label(owner, session), "本机库主");
        }
    }
}
