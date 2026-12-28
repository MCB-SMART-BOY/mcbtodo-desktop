//! The frame owns the layout. Opening a pane never issues a business command.
use super::*;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::FluentBuilder;
use layout::DrawerTarget;

pub(super) const CORNER_INSET: f32 = 48.;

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
    BrowseDocuments,
    Sessions,
    FoldScopes,
    OpenPeriod,
    FoldQuick,
    Directory,
    Items,
    FoldRecent,
    NewChat,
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
    Document(usize),
    Recent(usize),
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
const FOOTER: &[DrawerLink] = &[
    DrawerLink::Review,
    DrawerLink::Chat,
    #[cfg(feature = "team")]
    DrawerLink::Center,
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
    fn list_key(&self) -> layout::ListKey {
        use layout::ListKey;
        match self.page {
            Page::Scopes if self.room.is_journal() => ListKey::Journal,
            Page::Scopes => ListKey::Directory,
            Page::Board if self.nav.in_inbox() => ListKey::Inbox,
            Page::Board if self.nav.mode == Mode::Graph => ListKey::Graph,
            _ => ListKey::Schedule,
        }
    }

    pub(super) fn list_visible(&self, width: f32) -> bool {
        width >= 640. && !self.panels.hidden_lists.contains(&self.list_key())
    }

    pub(super) fn viewport_width(&self) -> f32 {
        self.panels.viewport
    }

    pub(super) fn toggle_list(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Chat {
            self.toggle_chat_panel(true, w, cx);
        } else if matches!(self.page, Page::Board | Page::Scopes) {
            let key = self.list_key();
            if !self.panels.hidden_lists.remove(&key) {
                self.panels.hidden_lists.insert(key);
            }
            cx.notify()
        }
    }

    pub(super) fn list_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let key = self.list_key();
        pane::toggle(
            "toggle-list",
            pane::Role::List,
            open,
            if open { "收起列表" } else { "展开列表" },
        )
        .on_click(cx.listener(move |app, _, w, cx| {
            cx.stop_propagation();
            if key == app.list_key() {
                app.toggle_list(w, cx)
            }
        }))
    }

    pub(super) fn details_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle(
            "toggle-details",
            pane::Role::Inspect,
            open,
            if open { "收起详情" } else { "展开详情" },
        )
        .on_click(cx.listener(|app, _, w, cx| {
            cx.stop_propagation();
            app.details(w, cx)
        }))
    }

    pub(super) fn toggle_rail(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        } else if self.viewport_width() < layout::SIDEBAR {
            self.show_drawer(false, w, cx);
        } else {
            let compact = self.panels.sidebar && !self.panels.compact;
            if let Err(e) = self.panels.set_sidebar(true, compact) {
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

    pub(in crate::desk) fn full_settings(&self) -> bool {
        self.settings
            .as_ref()
            .is_some_and(|s| !s.desktop_controls())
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
        #[cfg(feature = "team")]
        if self.background.viewing() {
            let work = self.center_paper(width, height, cx);
            return self.work_paper(work, &panes, height - HEADER_HEIGHT, cx);
        }
        let height = (height - HEADER_HEIGHT).max(120.);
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
        // The prototype floats the work surface (main + inspector) as a rounded,
        // bordered paper card on the app background with an independent gutter.
        let work_h = (height - GUTTER).max(120.);
        let mut work = row()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .flex_1()
            .overflow_hidden();
        if self.page == Page::Chat {
            work = work.child(self.dialogue(width, work_h, w, cx));
        } else if panes.center > 0. {
            if self.page == Page::Scopes {
                // Keep the bottom corners outside the hit area of scrolling text,
                // including checkboxes in a short window.
                let inset = if panes.paper_width() < 890. { 42. } else { 0. };
                work = work.child(column().flex_1().pb(px(inset)).child(self.scopes(
                    panes.paper_width(),
                    work_h - inset,
                    width,
                    cx,
                )));
            } else {
                work = work.child(self.board_content(
                    panes.paper_width().max(1.),
                    work_h,
                    panes.inspector && !panes.floating,
                    cx,
                ));
            }
        }
        if self.page == Page::Review {
            work = work.child(self.review_panel(panes.right, work_h, w, cx))
        } else if panes.inspector && !panes.floating {
            work = work.child(self.details_panel(panes.right, panes.center > 0., cx))
        }
        let content = self.work_paper(work, &panes, height, cx);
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

    // The task center replaces the contents of this paper. There is no
    // underlying board or viewport-wide hit target to intercept navigation.
    fn work_paper(
        &self,
        work: Div,
        panes: &layout::Panes,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let card = div()
            .flex()
            .items_stretch()
            .flex_1()
            .min_w_0()
            .mr(px(panes.trailing))
            .mb(px(GUTTER))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(colors().border))
            .bg(rgb(colors().panel))
            .overflow_hidden()
            .relative()
            .child(work)
            .child(crate::components::paper_corners());
        let mut content = row()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .flex_1()
            .overflow_hidden();
        if panes.drawer {
            content = content.child(div().w(px(panes.rail)).flex_none());
        } else if panes.rail > 0. {
            content = content.child(self.scope_rail(panes.rail, height, cx))
        }
        content.child(card)
    }

    fn drawer_rows(&self) -> Vec<(DrawerTarget, Reveal)> {
        use DrawerTarget::Link;
        let mut rows: Vec<_> = NAVIGATION
            .iter()
            .map(|&link| (Link(link), Reveal::Navigation))
            .collect();
        rows.push((Link(DrawerLink::FoldScopes), Reveal::Tree));
        if !self.panels.scopes_folded {
            rows.extend(
                self.shown
                    .scopes
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (DrawerTarget::Scope(s.id), Reveal::Scope(i))),
            );
        }
        if self.show_documents() {
            rows.extend(
                self.document_targets()
                    .into_iter()
                    .map(|(i, target)| (target, Reveal::Document(i))),
            );
        } else if self.has_quick_group() {
            rows.push((Link(DrawerLink::FoldQuick), Reveal::Tree));
            if !self.panels.quick_folded {
                rows.push((Link(DrawerLink::Directory), Reveal::Tree));
                rows.push((Link(DrawerLink::Items), Reveal::Tree));
            }
        }
        if !self.task_center_active() && self.has_recent_group() {
            rows.push((Link(DrawerLink::FoldRecent), Reveal::Tree));
            rows.push((Link(DrawerLink::NewChat), Reveal::Tree));
            rows.extend(
                self.recent_targets()
                    .into_iter()
                    .enumerate()
                    .map(|(i, id)| {
                        (
                            DrawerTarget::Conversation(self.shown.scope, id),
                            Reveal::Recent(i),
                        )
                    }),
            );
        }
        rows.extend(FOOTER.iter().map(|&link| (Link(link), Reveal::Footer)));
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
            DrawerTarget::Group(_)
                | Link(DrawerLink::FoldScopes | DrawerLink::FoldQuick | DrawerLink::FoldRecent)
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
            DrawerTarget::Conversation(scope, id) => self.select_conversation(scope, id, w, cx),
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
            Link(DrawerLink::BrowseDocuments) => self.show_drawer(true, w, cx),
            Link(DrawerLink::Sessions) => self.toggle_chat_panel(true, w, cx),
            Link(DrawerLink::Directory) => self.manage_scopes(w, cx),
            Link(DrawerLink::FoldRecent) => self.fold_recent(cx),
            Link(DrawerLink::NewChat) => self.new_conversation(w, cx),
            Link(DrawerLink::Items) => self.board_tab(Mode::Items, w, cx),
            Link(DrawerLink::FoldScopes) => {
                self.panels.scopes_folded = !self.panels.scopes_folded;
                cx.notify();
            }
            Link(DrawerLink::FoldQuick) => {
                self.panels.quick_folded = !self.panels.quick_folded;
                cx.notify();
            }
            Link(DrawerLink::Review) => self.perform(Task::Plans, w, cx),
            Link(DrawerLink::Chat) => self.perform(Task::Chat, w, cx),
            #[cfg(feature = "team")]
            Link(DrawerLink::Center) => self.open_center(w, cx),
            #[cfg(feature = "team")]
            Link(DrawerLink::MyReviews) => self.open_my_reviews(w, cx),
            #[cfg(all(feature = "team", target_os = "linux"))]
            Link(DrawerLink::Identity) => self.accounts(w, cx),
            Link(DrawerLink::Settings) => self.open_preferences(w, cx),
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
        if key == "enter" && !held {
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
            Reveal::Scope(i) => self.panels.tree.scroll_to_item(i, ScrollStrategy::Nearest),
            Reveal::Document(i) => self.reveal_document_target(i),
            Reveal::Recent(i) => self.reveal_recent(i),
            _ => (),
        }
        self.panels.drawer_scroll.scroll_to_item(match reveal {
            Reveal::Navigation => 0,
            Reveal::Footer => 2,
            _ => 1,
        });
        cx.notify();
    }

    pub(super) fn drawer_mark(&self, target: DrawerTarget, button: Stateful<Div>) -> Stateful<Div> {
        button.when(
            self.panels.drawer && self.panels.drawer_target == Some(target),
            |b| {
                b.border_1()
                    .border_color(rgb(colors().accent))
                    .rounded(px(6.))
            },
        )
    }

    fn side_nav_item(
        &self,
        compact: bool,
        target: DrawerLink,
        kind: Icon,
        label: &'static str,
        active: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = if active {
            colors().text
        } else {
            colors().subtle
        };
        self.drawer_mark(DrawerTarget::Link(target), control(label))
            .on_click(cx.listener(move |app, _, w, cx| {
                app.activate_drawer_target(DrawerTarget::Link(target), w, cx)
            }))
            .when(!compact, |c| c.justify_start().w_full())
            .when(compact, |c| c.w(px(35.)))
            .h(px(if compact { 26. } else { 34. }))
            .flex_none()
            .px(px(if compact { 0. } else { 10. }))
            .gap(px(10.))
            .rounded(px(6.))
            .text_size(px(13.))
            .text_color(rgb(ink))
            .when(active, |b| {
                b.bg(rgb(colors().select)).font_weight(FontWeight::MEDIUM)
            })
            .child(icon(kind, ink))
            .aria_label(label)
            .when(!compact, |c| c.child(label))
            .when(compact, |c| {
                c.tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
            })
    }

    fn show_documents(&self) -> bool {
        !self.task_center_active()
            && self.page == Page::Scopes
            && self.room.is_journal()
            && !self.room.is_resource_map()
    }

    fn has_quick_group(&self) -> bool {
        self.task_center_active()
            || (self.page != Page::Chat
                && !self.show_documents()
                && !(self.page == Page::Board && self.nav.in_inbox()))
    }

    fn rail_group(
        &self,
        target: DrawerLink,
        label: &'static str,
        folded: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.drawer_mark(DrawerTarget::Link(target), control(label))
            .h(px(29.))
            .justify_start()
            .gap(px(5.))
            .px(px(6.))
            .flex_1()
            .child(icons::icon_at(
                if folded { Icon::Right } else { Icon::Down },
                colors().muted,
                13.,
            ))
            .child(caption(label).text_size(px(11.)))
            .on_click(cx.listener(move |app, _, w, cx| {
                app.activate_drawer_target(DrawerTarget::Link(target), w, cx)
            }))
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
        let depths = self.scope_depths();
        // The resident already returns visible scopes in tree order. The
        // menu's pending keyboard cursor must never select a row in this tree.
        // Count work, not resource links or unfiled captures. Ownership and
        // collection membership may point to the same item in a scope.
        let mut counts = std::collections::HashMap::<Id, usize>::new();
        if let Some(env) = self.room.visible_env(&self.shown) {
            let work = env
                .items
                .iter()
                .filter(|item| !item.inbox)
                .map(|item| (item.id, item.home))
                .collect::<std::collections::HashMap<_, _>>();
            for &home in work.values() {
                *counts.entry(home).or_default() += 1;
            }
            for member in &env.members {
                if work
                    .get(&member.item)
                    .is_some_and(|&home| home != member.scope)
                {
                    *counts.entry(member.scope).or_default() += 1;
                }
            }
        }
        uniform_list(
            "scope-tree",
            self.shown.scopes.len(),
            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                range
                    .filter_map(|i| {
                        let scope = app.shown.scopes.get(i)?;
                        let id = scope.id;
                        let selected = id == app.shown.scope;
                        let ink = if selected {
                            colors().text
                        } else {
                            colors().subtle
                        };
                        let indent = depths.get(i).copied().unwrap_or_default().min(4) as f32 * 18.;
                        let mut entry = row()
                            .id(("tree-scope", i))
                            .cursor_pointer()
                            .items_center()
                            .w_full()
                            .min_h(px(29.))
                            .pl(px(9. + indent))
                            .pr(px(9.))
                            .rounded(px(6.))
                            .gap_2()
                            .text_size(px(12.))
                            .hover(|s| s.bg(rgb(colors().hover)))
                            .text_color(rgb(ink))
                            .when(selected, |s| {
                                s.bg(rgb(colors().select)).font_weight(FontWeight::MEDIUM)
                            })
                            .child(if scope.home.is_none() {
                                icons::icon_at(Icon::Folder, ink, 14.)
                            } else {
                                div()
                                    .size(px(10.))
                                    .flex_none()
                                    .rounded(px(3.))
                                    .border_1()
                                    .border_color(rgb(colors().muted))
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(scope.name.clone()),
                            )
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.activate_drawer_target(DrawerTarget::Scope(id), w, cx)
                            }));
                        entry = app.drawer_mark(DrawerTarget::Scope(id), entry);
                        if let Some(n) = counts.get(&id) {
                            entry =
                                entry.child(caption(n.to_string()).text_size(px(11.)).flex_none());
                        }
                        if !selected && app.has_draft(id, cx) {
                            entry = entry.child(
                                caption("草稿")
                                    .text_size(px(11.))
                                    .flex_none()
                                    .text_color(rgb(colors().amber)),
                            );
                        }
                        Some(div().h(px(31.)).child(entry))
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.panels.tree)
        .flex_1()
    }

    fn scope_rail(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let compact = width < crate::components::RAIL_LABELS;
        let center_active = self.task_center_active();
        let board = self.page == Page::Board && !center_active;
        let inbox = self.nav.in_inbox();
        let top_nav = column()
            .flex_none()
            .gap(px(1.))
            .px(px(if compact { 4. } else { 10. }))
            .pt(px(if compact { 4. } else { 8. }));
        #[cfg(feature = "inbox")]
        let top_nav = top_nav.child(
            self.side_nav_item(
                compact,
                DrawerLink::Inbox,
                Icon::Inbox,
                "收件箱",
                board && inbox,
                cx,
            )
            .when(!compact, |b| b.child(rail_count(self.inbox_count()))),
        );
        let top_nav = top_nav
            .child(self.side_nav_item(
                compact,
                DrawerLink::Schedule,
                Icon::Calendar,
                "日程",
                board && self.nav.mode != Mode::Graph && !inbox,
                cx,
            ))
            .child(self.side_nav_item(
                compact,
                DrawerLink::Journal,
                Icon::Book,
                "手账",
                !center_active && self.show_documents(),
                cx,
            ))
            .child(self.side_nav_item(
                compact,
                DrawerLink::Graph,
                Icon::Graph,
                "关系图",
                (board && self.nav.mode == Mode::Graph)
                    || (!center_active && self.page == Page::Scopes && self.room.analysis()),
                cx,
            ))
            .child(self.side_nav_item(
                compact,
                DrawerLink::Week,
                Icon::Calendar,
                "我的一周",
                self.weekly.is_open(),
                cx,
            ));
        let drafts = self
            .shown
            .plans
            .iter()
            .filter(|p| p.status == PlanStatus::Draft)
            .count();
        let bottom_nav = column()
            .flex_none()
            .gap(px(1.))
            .mx(px(if compact { 4. } else { 10. }))
            .pt(px(if compact { 4. } else { 9. }))
            .mt(px(if compact { 3. } else { 7. }))
            .border_t_1()
            .border_color(rgb(colors().border))
            .child(
                self.side_nav_item(
                    compact,
                    DrawerLink::Review,
                    Icon::Plan,
                    "审阅",
                    !center_active && self.page == Page::Review,
                    cx,
                )
                .when(!compact, |b| b.child(rail_count(Some(drafts)))),
            )
            .child(self.side_nav_item(
                compact,
                DrawerLink::Chat,
                Icon::Chat,
                "会话",
                !center_active && self.page == Page::Chat,
                cx,
            ));
        #[cfg(feature = "team")]
        let bottom_nav = {
            // Separate hit areas: a bubbling click on the count must never
            // reopen the all-items queue via the parent navigation action.
            let center = self.side_nav_item(
                compact,
                DrawerLink::Center,
                Icon::Run,
                "任务中心",
                center_active,
                cx,
            );
            if compact {
                bottom_nav.child(center)
            } else {
                let count = self.review_count();
                let mine = self.drawer_mark(
                    DrawerTarget::Link(DrawerLink::MyReviews),
                    control("nav-center-mine")
                        .size(px(32.))
                        .px_0()
                        .text_size(px(12.))
                        .text_color(rgb(if count.is_some_and(|n| n > 0) {
                            colors().amber
                        } else {
                            colors().muted
                        }))
                        .child(count.map_or_else(|| "—".into(), |n| n.to_string()))
                        .aria_label("本人待复核")
                        .tooltip(|w, cx| {
                            Tooltip::new("查看本人待复核，横线表示尚未核对").build(w, cx)
                        })
                        .on_click(cx.listener(|app, _, w, cx| {
                            app.activate_drawer_target(
                                DrawerTarget::Link(DrawerLink::MyReviews),
                                w,
                                cx,
                            )
                        })),
                );
                bottom_nav.child(
                    row()
                        .gap_0()
                        .w_full()
                        .rounded(px(6.))
                        .when(center_active, |s| s.bg(rgb(colors().select)))
                        .child(center.flex_1().min_w_0())
                        .child(mine.flex_none()),
                )
            }
        };
        #[cfg(all(feature = "team", target_os = "linux"))]
        let (avatar, name) = self.rail_profile();
        #[cfg(not(all(feature = "team", target_os = "linux")))]
        let (avatar, name) = (
            icon(Icon::Scope, colors().accent),
            self.shown.user_name().to_owned(),
        );
        if compact {
            let profile = control("mini-profile")
                .h(px(28.))
                .px_0()
                .child(avatar)
                .tooltip(move |w, cx| Tooltip::new(name.clone()).build(w, cx));
            #[cfg(all(feature = "team", target_os = "linux"))]
            let profile = profile.on_click(cx.listener(|app, _, w, cx| {
                app.activate_drawer_target(DrawerTarget::Link(DrawerLink::Identity), w, cx)
            }));
            #[cfg(not(all(feature = "team", target_os = "linux")))]
            let profile = profile.on_click(cx.listener(|app, _, w, cx| {
                app.activate_drawer_target(DrawerTarget::Link(DrawerLink::Settings), w, cx)
            }));
            let icons = column()
                .id("icon-navigation")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .gap(px(1.))
                .items_center()
                .child(top_nav)
                .mt(px(4.))
                .child(self.side_nav_item(
                    true,
                    DrawerLink::SwitchScope,
                    Icon::Folder,
                    "工作范围",
                    false,
                    cx,
                ))
                .when(self.show_documents(), |rail| {
                    rail.child(self.side_nav_item(
                        true,
                        DrawerLink::BrowseDocuments,
                        Icon::File,
                        "浏览文档",
                        false,
                        cx,
                    ))
                })
                .when(!center_active && self.page == Page::Chat, |rail| {
                    rail.child(self.side_nav_item(
                        true,
                        DrawerLink::Sessions,
                        Icon::Chat,
                        "会话列表",
                        false,
                        cx,
                    ))
                })
                .child(div().flex_1())
                .child(bottom_nav)
                .child(profile.flex_none());
            return column()
                .flex_none()
                .w(px(width))
                .pb(px(CORNER_INSET))
                .child(icons);
        }
        let fold = control("rail-shrink")
            .px_1()
            .child(icon(Icon::Sidebar, colors().subtle))
            .tooltip(|w, cx| Tooltip::new("只显示图标").build(w, cx))
            .on_click(cx.listener(|app, _, _, cx| {
                if let Err(e) = app.panels.compact_sidebar() {
                    app.error = Some(format!("未能记住侧栏偏好。{e}"));
                }
                cx.notify();
            }));
        let role = identity_label(self.shown.is_owner(), self.shown.session_id().is_some());
        let who = format!("{} · {} · {}", name, role, self.shown.user_id());
        let identity = row()
            .id("rail-identity")
            .flex_1()
            .min_w_0()
            .gap_2()
            .child(avatar)
            .child(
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
            .tooltip(move |w, cx| Tooltip::new(who.clone()).build(w, cx));
        #[cfg(all(feature = "team", target_os = "linux"))]
        let identity = identity
            .cursor_pointer()
            .on_click(cx.listener(|app, _, w, cx| {
                app.activate_drawer_target(DrawerTarget::Link(DrawerLink::Identity), w, cx)
            }));
        #[cfg(all(feature = "team", target_os = "linux"))]
        let identity = self.drawer_mark(DrawerTarget::Link(DrawerLink::Identity), identity);
        let profile = row()
            .flex_none()
            .gap_1()
            .h(px(54.))
            .mx(px(10.))
            .px(px(7.))
            .mt(px(7.))
            .border_t_1()
            .border_color(rgb(colors().border))
            .child(identity)
            .when(!self.panels.drawer, |p| p.child(fold))
            .child(
                self.drawer_mark(
                    DrawerTarget::Link(DrawerLink::Settings),
                    control("rail-settings"),
                )
                .px_1()
                .child(icon(Icon::Settings, colors().subtle))
                .tooltip(|w, cx| Tooltip::new("设置    Ctrl ,").build(w, cx))
                .on_click(cx.listener(|app, _, w, cx| {
                    app.activate_drawer_target(DrawerTarget::Link(DrawerLink::Settings), w, cx)
                })),
            );
        let documents = self.show_documents();
        let mut tree = column().flex_1().min_h_0();
        let head = row()
            .flex_none()
            .mx(px(10.))
            .mt(px(21.))
            .mb(px(3.))
            .child(self.rail_group(
                DrawerLink::FoldScopes,
                "工作范围",
                self.panels.scopes_folded,
                cx,
            ));
        tree = tree.child(head);
        if !self.panels.scopes_folded {
            tree = tree.child(
                column()
                    .mx(px(10.))
                    .min_h_0()
                    .h(px(self.shown.scopes.len() as f32 * 31.))
                    .when(
                        documents || (!center_active && self.page == Page::Chat),
                        |tree| tree.max_h(px(3. * 31.)),
                    )
                    .child(self.scope_rows(cx)),
            );
        }
        if documents {
            tree = tree.child(self.resource_tree(cx));
        } else if self.has_quick_group() {
            let mut quick = column()
                .flex_none()
                .gap(px(1.))
                .px(px(10.))
                .mt(px(8.))
                .child(row().h(px(29.)).mb(px(3.)).child(self.rail_group(
                    DrawerLink::FoldQuick,
                    "常用",
                    self.panels.quick_folded,
                    cx,
                )));
            if !self.panels.quick_folded {
                quick = quick
                    .child(self.side_nav_item(
                        false,
                        DrawerLink::Directory,
                        Icon::Layers,
                        "目录",
                        !center_active
                            && self.page == Page::Scopes
                            && self.room.tab() == scopes::Tab::Directory,
                        cx,
                    ))
                    .child(
                        self.side_nav_item(
                            false,
                            DrawerLink::Items,
                            Icon::List,
                            "工作项",
                            false,
                            cx,
                        )
                        .tooltip(|w, cx| Tooltip::new("日程 · 工作项    F8").build(w, cx)),
                    );
            }
            tree = tree.child(quick);
        }
        if !self.task_center_active() && self.has_recent_group() {
            tree = tree.child(self.recent_chats(cx));
        }
        // Account and settings stay attached to the window. Only the
        // navigation scrolls if a short window cannot fit all three groups.
        let tree_min: f32 = if documents {
            238.
        } else if !center_active && self.page == Page::Chat {
            216.
        } else {
            184.
        };
        let content = column()
            .id("rail-scroll")
            .track_scroll(&self.panels.drawer_scroll)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(top_nav)
            .child(tree.min_h(px(tree_min.min(height))))
            .child(bottom_nav);
        column()
            .w(px(width))
            .flex_none()
            .overflow_hidden()
            .pb(px(GUTTER))
            .child(content)
            .child(profile)
    }

    // A temporary document browser reuses the exact same tree, scroll handle
    // and keyboard targets. Do not change the user's icon-only preference.
    fn show_drawer(&mut self, documents: bool, w: &mut Window, cx: &mut Context<Self>) {
        self.completing = None;
        self.panels.drawer = true;
        self.panels.drawer_focus = w.focused(cx);
        self.panels.drawer_scroll.set_offset(Default::default());
        self.panels.drawer_target = if documents {
            self.panels.drawer_scroll.scroll_to_item(1);
            self.document_targets()
                .into_iter()
                .next()
                .map(|(row, target)| {
                    self.reveal_document_target(row);
                    target
                })
                .or(Some(DrawerTarget::Link(DrawerLink::FoldScopes)))
        } else {
            NAVIGATION.first().copied().map(DrawerTarget::Link)
        };
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn dismiss_drawer(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.panels.drawer = false;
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

    fn corner(&self, left: bool, width: f32, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (active, name) = if self.page == Page::Chat && !left {
            (self.chat_panel(false, width), "会话上下文")
        } else if left {
            (self.panels.drawer, "侧栏")
        } else if self.page == Page::Scopes
            && self.room.is_journal()
            && self.panels.journal_work.is_none()
            && self.form.is_none()
            && !self.room.editing()
        {
            (self.resource_details_open(), "文档资料")
        } else {
            if self.first_work()
                || (self.page == Page::Scopes
                    && (!self.room.is_journal()
                        || self.room.editing()
                        || self.selected().is_none() && self.form.is_none()))
            {
                return None;
            }
            (
                self.panes(width).inspector,
                if self.form.is_some() {
                    "编辑面板"
                } else {
                    "工作详情"
                },
            )
        };
        let tip = format!("{}{}", if active { "收起" } else { "展开" }, name);
        let ink = if active {
            colors().accent
        } else {
            colors().muted
        };
        let glyph = if left { Icon::Sidebar } else { Icon::Pane };
        Some(
            control(if left { "toggle-left" } else { "toggle-right" })
                .absolute()
                .bottom(px(11.))
                .occlude()
                .h(px(28.))
                .w(px(28.))
                .rounded(px(6.))
                .bg(rgb(if left { colors().bg } else { colors().panel }))
                .when(!active && !left, |b| {
                    b.border_1()
                        .border_color(rgb(colors().border))
                        .shadow(paper_shadow())
                })
                .px_0()
                .when(left, |b| {
                    b.left(px((crate::components::rail_width(width, true) - 28.) / 2.))
                })
                .when(!left, |b| b.right(px(11.)))
                .child(icon(glyph, ink))
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .on_click(cx.listener(move |app, _, w, cx| {
                    cx.stop_propagation();
                    if app.page == Page::Chat && !left {
                        app.toggle_chat_panel(left, w, cx)
                    } else if left {
                        let width = w.viewport_size().width.to_f64() as f32;
                        if app.panels.drawer {
                            app.dismiss_drawer(w, cx);
                            return;
                        }
                        if width < layout::SIDEBAR {
                            app.show_drawer(false, w, cx);
                            return;
                        }
                        let result = app.panels.set_sidebar(true, false);
                        if let Err(e) = result {
                            app.error = Some(format!("未能记住侧栏偏好。{e}"));
                        }
                        cx.notify()
                    } else {
                        app.panels.drawer = false;
                        app.details(w, cx);
                    }
                })),
        )
    }

    pub(super) fn notice_bar(&self, width: f32, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if matches!(self.page, Page::Chat | Page::Review)
            || self.error.is_some()
            || self.offline.is_some()
        {
            return None;
        }
        let note = self.notice.as_ref().filter(|s| !s.is_empty()).or_else(|| {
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
        let space = if action.is_some() { 94. } else { 26. };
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
                row()
                    .absolute()
                    .inset_0()
                    .top(px(HEADER_HEIGHT))
                    .items_stretch()
                    .gap_0()
                    .occlude()
                    .child(
                        div()
                            .id("dismiss-calendar-inspector")
                            .flex_1()
                            .bg(gpui_kit::rgba(colors().scrim))
                            .on_click(cx.listener(|app, _, w, cx| {
                                cx.stop_propagation();
                                app.details(w, cx);
                            })),
                    )
                    .child(
                        self.details_panel(panes.right, false, cx)
                            .shadow(crate::components::flyout_shadow()),
                    ),
            );
        }
        // A full sheet hosts its own receipt. On a split view keep Undo in
        // the center pane, clear of all editable inspector fields.
        let folded =
            self.panels.fold_form && self.form.as_ref().is_some_and(|f| f.page == self.page);
        if folded {
            // Keep a collapsed editor reachable. Board commands deliberately
            // stay disabled until this draft is saved or explicitly cancelled.
            root = root.child(
                row()
                    .absolute()
                    .bottom(px(10.))
                    .left(px(48.))
                    .right(px(48.))
                    .justify_center()
                    .child(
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
                                control("continue-editor")
                                    .text_color(rgb(colors().accent))
                                    .child("继续编辑")
                                    .on_click(cx.listener(|app, _, w, cx| {
                                        if app.panels.fold_form {
                                            app.details(w, cx);
                                        }
                                    })),
                            )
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
                            ),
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
                    .bottom(px(9.))
                    .left(px(51.))
                    .right(px(51. + reserved))
                    .justify_center()
                    .child(feedback),
            );
        }
        self.decorate_navigation(root, width, height, calendar_drag, cx)
    }

    pub(super) fn decorate_navigation(
        &self,
        mut root: Div,
        width: f32,
        height: f32,
        calendar_drag: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let panes = self.panes(width);
        if panes.drawer {
            root = root.child(
                div()
                    .absolute()
                    .top(px(HEADER_HEIGHT))
                    .occlude()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .flex()
                    .child(
                        column()
                            .w(px(RAIL_WIDTH))
                            .h_full()
                            .flex_none()
                            .gap_0()
                            .bg(popup_surface())
                            .shadow(flyout_shadow())
                            .child(div().flex_1().min_h_0().flex().overflow_hidden().child(
                                self.scope_rail(RAIL_WIDTH, height - HEADER_HEIGHT - 46., cx),
                            ))
                            .child(
                                row()
                                    .flex_none()
                                    .h(px(46.))
                                    .pl(px(49.))
                                    .border_t_1()
                                    .border_color(rgb(colors().border))
                                    .child(caption(if height - HEADER_HEIGHT - 46. < 480. {
                                        "↑ ↓ 移动   End 到底部"
                                    } else {
                                        "↑ ↓ 选择   Esc 收起"
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .id("close-tree")
                            .flex_1()
                            .bg(gpui_kit::rgba(colors().scrim))
                            .on_click(cx.listener(|app, _, w, cx| app.dismiss_drawer(w, cx))),
                    ),
            );
        }
        if calendar_drag {
            return root;
        }
        for left in [true, false] {
            // A sheet owns its footer, including its leftmost action. Keep the
            // drawer toggle available inside an already-open drawer.
            let covered = !self.task_center_active()
                && panes.inspector
                && (panes.center == 0. || panes.floating);
            if (!left
                && (panes.drawer
                    || self.task_center_active()
                    || self.page == Page::Review
                    || panes.inspector
                    || self.page == Page::Scopes
                        && self.room.is_journal()
                        && self.resource_details_open()
                    || self.page == Page::Chat && self.chat_panel(true, width)))
                || (left && !panes.drawer && (covered || panes.rail > layout::ICON_RAIL))
            {
                continue;
            }
            if let Some(b) = self.corner(left, width, cx) {
                root = root.child(b)
            }
        }
        root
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
        .flex_1()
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
    use super::{FOOTER, NAVIGATION, drawer_index, identity_label};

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
        let links = [NAVIGATION, FOOTER].concat();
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
