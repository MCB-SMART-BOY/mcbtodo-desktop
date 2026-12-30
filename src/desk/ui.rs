//! Daily workbench and plan editor. Conversation has its own page and input.
#[cfg(feature = "team")]
mod background;
#[cfg(feature = "team")]
pub(super) use background::Background;
#[cfg(all(feature = "team", target_os = "linux"))]
pub(super) use background::BackgroundAction;
#[cfg(all(feature = "team", target_os = "linux"))]
mod account;
#[cfg(all(feature = "team", target_os = "linux"))]
pub(super) use account::{AccountMenu, Identities, Profile};
#[cfg(target_os = "linux")]
mod agents;
#[cfg(target_os = "linux")]
pub(super) use agents::AgentKit;
mod agenda;
#[cfg(feature = "inbox")]
pub(super) use agenda::{MailState, Origin};
mod calendar;
pub(super) mod canvas;
mod editor;
pub(super) use mcbtodo_client::desk::place_block;
pub(super) mod chat;
pub(super) use chat::composer::bind_keys as bind_chat_writing;
mod materials;
pub(super) use chat::LiveInput;
pub(super) use chat::{ChatPanels, ModelPicker};
#[cfg(target_os = "linux")]
pub(super) use materials::FileRecovery;
pub(super) use materials::Materials;
mod settings;
pub(super) use settings::Settings;
mod activity;
mod lookup;
pub(super) use lookup::{Lookup, LookupJump};
mod palette;
mod plans;
pub(super) use palette::Palette;
use palette::{Panel, Task};
mod chrome;
mod graph;
use crate::icons;
pub(super) mod inspect;
#[cfg(all(target_os = "linux", feature = "inbox"))]
pub(super) mod mail;
mod overview;
pub(super) mod reminders;
mod reschedule;
mod scope_folds;
pub(super) mod scopes;
mod shell;
pub(super) mod weekly;
use super::*;
use crate::components::*;
use chrono::Datelike;
use gpui_kit::{
    AnyElement, Div, ElementId, FontWeight, InteractiveElement, IntoElement, ParentElement as _,
    Render, Stateful, StatefulInteractiveElement, Styled as _, component::input::Input, div, px,
    rgb, uniform_list,
};
use icons::{Icon, icon};
pub(super) use shell::DrawerLink;

/// A run has the same meaning on the timeline, in the queue and in history.
#[cfg(feature = "team")]
pub(super) fn run_ink(state: mcbtodo_client::desk::RunStatus) -> u32 {
    use mcbtodo_client::desk::RunStatus::*;
    match state {
        Running => colors().info,
        PendingReview | Returned => colors().amber,
        Approved => colors().positive,
        Failed => colors().red,
        Stopped => colors().muted,
    }
}

#[cfg(feature = "team")]
pub(super) fn run_icon(state: mcbtodo_client::desk::RunStatus) -> Icon {
    use mcbtodo_client::desk::RunStatus::*;
    match state {
        Running => Icon::Progress,
        PendingReview => Icon::Clock,
        Returned => Icon::Undo,
        Approved => Icon::Check,
        Failed => Icon::Alert,
        Stopped => Icon::Stop,
    }
}

fn plan_status(status: PlanStatus, confirm: bool) -> &'static str {
    match (status, confirm) {
        (PlanStatus::Draft, true) => "待采纳",
        (PlanStatus::Applied, true) => "待撤回",
        (PlanStatus::Draft, false) => "草案",
        (PlanStatus::Applied, false) => "已采纳",
        (PlanStatus::Undone, _) => "已撤回",
    }
}

pub(super) fn scope_caption(desk: &Desk, id: Id) -> String {
    let path = desk.scope_path(id);
    let Some((i, scope)) = desk.scopes.iter().enumerate().find(|(_, s)| s.id == id) else {
        return path;
    };
    // A whole subtree may separate namesakes. Use the visible /scope number.
    if desk.scopes.iter().any(|s| {
        s.id != id
            && s.name == scope.name
            && (s.home == scope.home || desk.scope_path(s.id) == path)
    }) {
        format!("{path}  ·  #{}", i + 1)
    } else {
        path
    }
}

fn command(label: &str, action: DeskAction, cx: &mut Context<Workbench>) -> Stateful<Div> {
    button(action.label(), label).on_click(cx.listener(move |app, _, window, cx| {
        app.submit(Source::Button(action.clone()), window, cx);
    }))
}

impl Workbench {
    #[cfg(feature = "team")]
    pub(in crate::desk) fn known_program(&self, name: &str) -> bool {
        #[cfg(target_os = "linux")]
        {
            self.agents.recipients().any(|program| program.name == name)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = name;
            false
        }
    }
    fn choose_programs(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        self.open_programs(w, cx);
        #[cfg(not(target_os = "linux"))]
        self.open_agent_settings(w, cx);
    }

    // The directory belongs to the Scope. The active review and pending
    // confirmation belong only to the window that made that choice.
    fn has_pending_plan(&self) -> bool {
        self.shown
            .plan
            .as_ref()
            .is_some_and(|p| p.status == PlanStatus::Draft)
            || self
                .shown
                .plans
                .iter()
                .any(|p| p.status == PlanStatus::Draft)
    }

    fn toggle_review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Review {
            self.close_review(w, cx);
        } else {
            self.navigate(Page::Review, w, cx);
        }
    }

    fn change_view_key(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let mode = match key {
            "f6" => Mode::Week,
            "f7" => Mode::Month,
            "f8" => Mode::Items,
            "f9" => Mode::Graph,
            _ => return false,
        };
        self.set_mode(mode, w, cx);
        true
    }
    // Keep the shield mounted from press through release. A menu closed
    // on mouse-down would let the same click reach the control beneath it.
    fn dismissible(
        panel: Stateful<Div>,
        cx: &mut Context<Self>,
        close: fn(&mut Self, &mut Window, &mut Context<Self>),
    ) -> Div {
        dialog_backdrop()
            .child(
                div()
                    .id("dialog-scrim")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        close(app, w, cx);
                    })),
            )
            .child(panel.occlude())
    }

    #[cfg(any(feature = "team", target_os = "linux"))]
    fn reading_overlay(
        &self,
        body: Div,
        width: f32,
        panel: impl IntoElement,
        cx: &mut Context<Self>,
        close: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Div {
        window_content()
            .relative()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |a, e: &gpui_kit::KeyDownEvent, w, cx| {
                // GPUI delivers printable keys to the focused input after
                // bubbling key-down. Consume only the modal dismissal here.
                if e.keystroke.key == "escape" {
                    close(a, w, cx);
                } else {
                    #[cfg(target_os = "linux")]
                    if a.agents.project_title().is_some() {
                        return;
                    }
                }
                cx.stop_propagation();
            }))
            .child(self.header(width, cx))
            .child(body)
            .children(crate::components::backdrop::layer(true))
            .child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui_kit::rgba(colors().scrim))
                    .justify_center()
                    .child(panel),
            )
    }

    fn feedback(&self) -> Option<Stateful<Div>> {
        let error = self
            .error
            .as_ref()
            .or_else(|| self.offline.as_ref().filter(|_| !self.lost_access()));
        let notice = error.or_else(|| {
            if self.page == Page::Chat {
                None
            } else {
                self.notice.as_ref()
            }
        })?;
        Some(
            div()
                .id("notice")
                .max_h(px(68.))
                .overflow_y_scroll()
                .flex_none()
                .px_3()
                .py_2()
                .text_color(rgb(if error.is_some() {
                    colors().red
                } else {
                    colors().positive
                }))
                .bg(rgb(colors().panel))
                .rounded_md()
                .child(notice.clone()),
        )
    }
}

impl Workbench {
    fn resume_after_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(focus) = self.close_focus.take() {
            use gpui_kit::Focusable as _;
            if self
                .form
                .as_ref()
                .is_some_and(|form| form.page == self.page)
                && !self.panels.fold_form
                && !self.panels.drawer
                && !self.scope_picker
                && self.settings.is_none()
                && self.activity_focus.is_none()
                && self.lookup.is_none()
                && focus != self.end.focus_handle(cx)
            {
                self.field.update(cx, |s, cx| s.focus(window, cx));
            } else {
                window.focus(&focus, cx);
            }
            cx.notify();
        }
    }

    fn abandon_window(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        if self.close_focus.is_none() {
            return;
        }
        if self.stop_background_replies(cx) {
            return;
        }
        if self.live.is_some() {
            // Keep the modal in front of the composer while the turn stops.
            // The user may still cancel the close without losing input.
            self.stop_reply(cx);
        } else if !self.sending {
            #[cfg(target_os = "android")]
            cx.emit(views::ViewEvent::Close);
            #[cfg(not(target_os = "android"))]
            _window.remove_window();
        }
    }

    fn close_sheet(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let stopping = self.live.as_ref().is_some_and(|reply| reply.stopping);
        let label = if stopping {
            "正在停止回复…"
        } else if self.live.is_some() || self.background_replies() {
            "先停止回复"
        } else {
            "放弃并关闭  Ctrl D"
        };
        window_content()
            .key_context("DailyClose")
            .track_focus(&self.focus)
            .capture_action(cx.listener(|app, _: &Back, w, cx| {
                cx.stop_propagation();
                app.resume_after_close(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                cx.stop_propagation();
                app.abandon_window(w, cx);
            }))
            .items_center()
            .justify_center()
            .child(
                dialog(width.min(535.))
                    .max_h_full()
                    .p_4()
                    .gap_3()
                    .child(title(if cfg!(target_os = "android") {
                        "关闭视图前，请核对未保存的输入"
                    } else {
                        "关闭窗口前，请核对未保存的输入"
                    }))
                    .child(
                        column()
                            .id("window-draft-summary")
                            .min_h_0()
                            .overflow_y_scroll()
                            .gap_1()
                            .line_height(px(22.))
                            .children(
                                self.unsaved_labels(cx)
                                    .into_iter()
                                    .map(|line| div().flex_none().whitespace_normal().child(line)),
                            ),
                    )
                    .child(
                        caption(if cfg!(target_os = "android") {
                            "关闭会丢失本视图中尚未保存的内容，不会提交或发送。"
                        } else {
                            "关闭会丢失本窗口中尚未保存的内容，不会提交或发送。"
                        })
                        .whitespace_normal(),
                    )
                    .child(
                        row()
                            .flex_wrap()
                            .justify_end()
                            .gap_2()
                            .child(
                                button("abandon-window", label)
                                    .text_color(rgb(colors().red))
                                    .on_click(
                                        cx.listener(|app, _, w, cx| app.abandon_window(w, cx)),
                                    ),
                            )
                            .child(primary_button("keep-window", "返回编辑  Esc").on_click(
                                cx.listener(|app, _, w, cx| app.resume_after_close(w, cx)),
                            )),
                    ),
            )
    }
}

impl Render for Workbench {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(target_os = "linux", feature = "vault-sources"))]
        self.guard_sources();
        self.guard_ai_search();
        self.sync_schedule();
        self.sync_scope_folds();
        self.sync_chat_signals(window, cx);
        if self.list_key() != Some(layout::ListKey::Schedule)
            || !self.focus.is_focused(window)
            || self.form.is_some()
        {
            self.nav.ranges.keys = false;
        }
        #[cfg(target_os = "android")]
        {
            // Views already applies the system-safe rectangle to the whole stack.
            let mut visible = window.fully_visible_bounds();
            if self.view.multiple {
                visible.size.height = (visible.size.height - px(views::STRIP)).max(px(0.));
            }
            self.render_workbench(window, cx, visible.size)
        }
        #[cfg(not(target_os = "android"))]
        self.render_workbench(window, cx, window.viewport_size())
    }
}

impl Workbench {
    fn render_workbench(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        viewport: gpui_kit::Size<gpui_kit::Pixels>,
    ) -> Div {
        if self.panels.viewport != f32::from(viewport.width) {
            self.panels.peek = None;
        }
        self.panels.viewport = viewport.width.into();
        if self.list_key() != Some(layout::ListKey::Schedule) {
            self.panels.schedule_detail.clear_temporary();
            self.panels.peek = None;
        } else if self
            .panels
            .peek
            .is_some_and(|(id, _)| Some(id) != self.shown.focus)
            || self.form.is_some()
            || self.nav.multi
            || self.nav.finding
            || self.lookup.is_some()
            || self.reminders_open()
            || self.nav.calendar_details != navigation::CalendarDetails::Work
            || self.read_denied
            || self.panels.drawer
            || self.nav.shift.is_some()
            || self.palette.is_some()
            || self.offline.is_some()
            || self.workspace_open
        {
            self.panels.peek = None;
        }
        if self.list_key() == Some(layout::ListKey::Schedule) {
            let can_dock = !self.needs_detail_sheet(window);
            self.panels.schedule_detail.fit(can_dock);
        }
        let content = self.render_page(window, cx, viewport);
        // Only the active work surface receives global shortcuts. In particular
        // neither a credential dialog nor a pending approval can be bypassed.
        if !self.workspace_available() {
            return content;
        }
        if let Some(lookup) = &self.lookup {
            return self.lookup_view(
                lookup,
                content,
                viewport.width.into(),
                viewport.height.into(),
                cx,
            );
        }
        window_content()
            .key_context("Workspace")
            .capture_action(cx.listener(|app, _: &OpenSettings, w, cx| {
                cx.stop_propagation();
                if app.shell_ready(cx) {
                    app.open_settings(w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &Guide, w, cx| {
                cx.stop_propagation();
                if app.shell_ready(cx) {
                    app.select_settings(settings::Tab::Keys, w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &GlobalLookup, w, cx| {
                cx.stop_propagation();
                app.global_lookup(w, cx);
            }))
            .on_action(cx.listener(|app, _: &SwitchRail, w, cx| {
                cx.stop_propagation();
                if app.shell_ready(cx) {
                    app.toggle_rail(w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &ToggleList, w, cx| {
                cx.stop_propagation();
                if app.shell_ready(cx) {
                    app.toggle_list(w, cx);
                }
            }))
            .child(content)
    }

    fn workspace_available(&self) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.identities.starting() || self.account.is_some() || self.background.reviewing() {
            return false;
        }
        #[cfg(target_os = "linux")]
        if self.agents.showing() {
            return false;
        }
        #[cfg(feature = "team")]
        if self.team_panel.reading.is_some() {
            return false;
        }
        #[cfg(feature = "inbox")]
        if self.mail.open() {
            return false;
        }
        self.close_focus.is_none()
            && !self.reminders_open()
            && !self.lost_access()
            && !self.workspace_open
            && !self.materials.open
            && !self.room_modal_open()
            && !self.scope_picker
            && !self.review_picker
            && self.model_picker.is_none()
            && self.palette.is_none()
            && self.nav.shift.is_none()
            && self
                .live
                .as_ref()
                .is_none_or(|live| live.approval.is_none())
    }

    fn shell_ready(&self, cx: &App) -> bool {
        #[cfg(feature = "team")]
        if self.center_input_busy(cx) {
            return false;
        }
        #[cfg(all(feature = "inbox", target_os = "linux"))]
        if self
            .private_mail
            .as_ref()
            .is_some_and(|m| m.blocks_lookup(cx))
        {
            return false;
        }
        #[cfg(feature = "inbox")]
        if self
            .inbox_drafts
            .get(&self.shown.scope)
            .is_some_and(|d| d.read(cx).is_composing())
        {
            return false;
        }
        !self.settings_blocked(cx)
            && !self.shown.confirm
            && self.form.is_none()
            && !self.room.composing(cx)
            && !self.chat_input_composing(cx)
            && !self.session_composing(cx)
            && ![&self.field, &self.end, &self.search]
                .iter()
                .any(|field| field.read(cx).is_composing())
    }

    pub(super) fn global_lookup(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.workspace_available() && self.shell_ready(cx) {
            self.open_lookup(w, cx)
        }
    }

    fn render_page(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        viewport: gpui_kit::Size<gpui_kit::Pixels>,
    ) -> Div {
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.identities.starting() {
            return self.startup_account(window, cx);
        }
        self.sync_chat_options(cx);
        self.finish_jump();
        self.tick_transcript(window, cx);
        #[cfg(all(feature = "team", target_os = "linux"))]
        self.invalidate_stale_recovery(viewport.width.to_f64() as f32);
        // The native window switcher should reflect the active page and any
        // pending decision, without exposing message content or work titles.
        let page = match self.page {
            _ if self.task_center_active() => "任务中心",
            _ if self.weekly.is_open() => "我的一周",
            Page::Chat => "会话",
            Page::Scopes if self.room.analysis() => "关系图",
            Page::Scopes if self.room.is_journal() => "手账",
            #[cfg(all(target_os = "linux", feature = "vault-sources"))]
            Page::Scopes if self.room.tab() == scopes::Tab::Sources => self.room.source_title(),
            Page::Scopes => "目录",
            Page::Board => "工作台",
            Page::Review => "共享计划",
        };
        let state = if self.close_focus.is_some() {
            Some("未保存输入")
        } else if self.sending || self.room.source_loading() {
            Some("处理中")
        } else if self.remote_unreachable {
            Some("连接中断")
        } else if self.lost_access() {
            Some("无访问权限")
        } else if self.offline.is_some() {
            Some("重连中")
        } else if self.shown.pending_write().is_some() {
            Some("待核对")
        } else if self.shown.write_needs_refresh() {
            Some("刷新中")
        } else if self.error.is_some()
            // An unconfirmed reply is shown on the receipt instead of a
            // duplicate alert. Keep it visible in the window switcher too.
            || (self.page == Page::Chat
                && self.last_turn.as_ref().is_some_and(|receipt| {
                    receipt.state.progress == QuestionProgress::Unknown
                }))
        {
            Some("需处理")
        } else if let Some(redo) = self.shown.pending_redo()
            && self
                .shown
                .plan
                .as_ref()
                .is_some_and(|p| p.status == PlanStatus::Draft)
        {
            Some(if redo { "待重做" } else { "待撤销" })
        } else {
            self.shown
                .plan
                .as_ref()
                .map(|plan| plan_status(plan.status, self.shown.confirm))
                .or_else(|| self.has_pending_plan().then_some("草案"))
        };
        let page = if self.settings.is_some() {
            "设置"
        } else {
            page
        };
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        let page = if self.private_mail.is_some() && !self.lost_access() {
            "私人摘录"
        } else {
            page
        };
        #[cfg(target_os = "linux")]
        let page = self.agents.project_title().unwrap_or(page);
        let page = if self.lookup.is_some() && self.workspace_available() {
            "全局搜索"
        } else {
            page
        };
        let mut title = if self.shown.remote_address().is_some() {
            format!("mcbtodo · 远程 · {page}")
        } else {
            format!("mcbtodo · {page}")
        };
        if let Some(state) = state {
            title.push_str(" · ");
            title.push_str(state);
        }
        if !self.lost_access() {
            title.push_str(" — ");
            title.push_str(&scope_caption(&self.shown, self.shown.scope));
        }
        if self.window_title != title {
            window.set_window_title(&title);
            self.window_title = title;
        }
        if self.close_focus.is_some() {
            return self.close_sheet(viewport.width.to_f64() as f32, cx);
        }
        if self.lost_access() {
            // Keep drafts in this window while the reader reauthenticates,
            // without showing work, settings, the scope name or cached chat.
            let mut cover = window_content()
                .key_context(CONTEXT)
                .track_focus(&self.focus)
                .on_action(cx.listener(|app, _: &Reconnect, w, cx| app.reconnect(w, cx)))
                .on_action(cx.listener(|app, _: &Exit, w, cx| {
                    if app.can_close(w, cx) {
                        w.remove_window();
                    }
                }))
                .child(self.connection_banner(cx));
            if self.shown.remote_address().is_some() {
                cover = cover.p_4().gap_3().items_center().justify_center();
            }
            if !self.unsaved_labels(cx).is_empty() && !self.sending {
                cover = cover.child(
                    button("discard-and-quit", "核对未保存的输入并退出").on_click(cx.listener(
                        |app, _, w, cx| {
                            app.can_close(w, cx);
                        },
                    )),
                );
            }
            #[cfg(all(feature = "team", target_os = "linux"))]
            if self.identities.can_return() {
                cover = cover.child(
                    button("return-after-revoke", "返回本机库主")
                        .on_click(cx.listener(|app, _, w, cx| app.return_owner(w, cx))),
                );
            }
            return cover;
        }
        let width = viewport.width.to_f64() as f32;
        let height = viewport.height.to_f64() as f32;
        if let Some(discard) = self.settings_discard(width, cx) {
            return discard;
        }
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        if let Some(m) = &self.private_mail
            && m.seen.same_scope(&self.shown)
        {
            return self.mail_view(m, width, cx);
        }
        self.fit_week(height);
        let body = self.surface(width, height, window, cx);
        #[cfg(feature = "inbox")]
        if self.mail.open() {
            return self.mail_overlay(body, width, height, cx);
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if let Some(menu) = &self.account {
            return self.account_menu(menu, body, width, height, cx);
        }
        #[cfg(target_os = "linux")]
        if self.agents.showing() {
            return self.agent_sheet(body, width, height, cx);
        }
        if self.panels.drawer && !cx.has_active_drag() {
            return self.navigation_drawer(body, width, cx);
        }
        if self.settings.is_some() {
            return self
                .settings_root(cx)
                .child(self.header(width, cx))
                .child(body);
        }
        #[cfg(feature = "team")]
        if let Some((item, id)) = self.team_panel.reading {
            if let Some((work, run)) = self
                .shown
                .view
                .rows
                .iter()
                .find(|r| r.item.id == item && Some(item) == self.shown.focus)
                .and_then(|r| {
                    r.item
                        .execution
                        .runs
                        .iter()
                        .find(|run| run.id == id)
                        .map(|run| (&r.item, run))
                })
            {
                let who = team::actor(&run.executor, Some(run.assigned_by), self.shown.user_id());
                let panel =
                    dialog(width)
                        .w(px((width - 60.).min(740.)))
                        .p_5()
                        .gap_3()
                        .child(
                            row()
                                .child(
                                    caption(self.members.label(&self.shown, &who))
                                        .text_color(rgb(colors().accent)),
                                )
                                .child(caption(format!("共享记录 · {}", team::status(run.status))))
                                .child(div().flex_1())
                                .child(button("close-reading", "关闭").on_click(cx.listener(
                                    |app, _, _, cx| {
                                        app.team_panel.reading = None;
                                        cx.notify();
                                    },
                                ))),
                        )
                        .child(
                            div()
                                .text_size(px(20.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(crate::reading::inline(&work.title)),
                        )
                        .child(
                            column()
                                .id("result-scroll")
                                .overflow_y_scroll()
                                .max_h(px((height - 260.).max(100.)))
                                .child(div().text_size(px(16.)).line_height(px(28.)).child(
                                    crate::reading::body("execution-record-full", &run.result),
                                )),
                        )
                        .child(caption(
                            "共享记录可能只有收件说明或节选。请核对实际交付内容。",
                        ));
                return self.reading_overlay(body, width, panel, cx, |a, _, cx| {
                    a.team_panel.reading = None;
                    cx.notify();
                });
            }
            self.team_panel.reading = None;
        }
        #[cfg(feature = "team")]
        if self.background.viewing() {
            return self.center_view(body, width, cx);
        }
        #[cfg(all(feature = "team", target_os = "linux"))]
        if self.background.reviewing() {
            return self.background_sheet(body, width, height, cx);
        }
        if self.activity_focus.is_some() {
            return self.activity_view(body, width, cx);
        }
        if self.weekly.is_open() {
            return self.week_layer(body, width, cx);
        }
        if self.workspace_open || self.materials.open {
            return self.context_sheet(body, width, height, window, cx);
        }
        if let Some(layer) = self.reminder_layer(width, height, cx) {
            return window_content()
                .relative()
                .track_focus(&self.focus)
                .key_context("DailyDrawer")
                .on_action(cx.listener(|app, _: &Back, w, cx| {
                    cx.stop_propagation();
                    app.close_reminders(cx);
                    w.focus(&app.focus, cx);
                }))
                .on_action(cx.listener(|app, _: &Exit, w, cx| {
                    if app.can_close(w, cx) {
                        w.remove_window()
                    }
                }))
                .on_key_down(cx.listener(|app, k: &gpui_kit::KeyDownEvent, w, cx| {
                    if k.keystroke.key == "escape" && !k.is_held {
                        app.close_reminders(cx);
                        w.focus(&app.focus, cx);
                    }
                    cx.stop_propagation();
                }))
                .child(self.header(width, cx))
                .child(body)
                .child(pane::appear("reminder-entry", layer));
        }
        let sessions = self.page == Page::Chat && self.chat_drawer(window) == Some(true);
        let mut root = window_content()
            .relative()
            .key_context(if sessions {
                "DailySessions"
            } else if self.scope_picker {
                "DailyScopePicker"
            } else if self.room_modal_open() && !self.room.editing() {
                "DailyRoomMenu"
            } else if self.palette.is_some() || self.model_picker.is_some() {
                "DailyPalette"
            } else if self.nav.shift.is_some() {
                "DailyReschedule"
            } else if self.page == Page::Scopes
                && self.form.as_ref().is_none_or(|f| f.page != self.page)
            {
                if self.room.editing() {
                    "DailyScopeEditor"
                } else if self.in_document_find(window, cx) {
                    // The input owns Enter, arrows and undo during a find.
                    // DailyScopes would open the document editor on Enter.
                    CONTEXT
                } else if self.room.tab() == scopes::Tab::References {
                    "DailyDesk DailyScopes DailyReferences"
                } else {
                    "DailyDesk DailyScopes"
                }
            } else if self.page == Page::Chat {
                "DailyDesk DailyChat"
            } else if self.page == Page::Review && self.form.is_none() {
                "DailyDesk DailyPlan"
            } else if self.page == Page::Board
                && self.form.is_none()
                && !self.nav.finding
                && self.focus.is_focused(window)
            {
                // Bindings dispatch before on_key_down. Never put single-letter
                // navigation or work undo above a focused text input.
                if self.nav.ranges.keys {
                    "DailyDrawer"
                } else {
                    "DailyDesk DailyBoard"
                }
            } else {
                CONTEXT
            })
            .track_focus(&self.focus)
            .on_mouse_down(
                gpui_kit::MouseButton::Left,
                cx.listener(|a, _, _, cx| {
                    if std::mem::take(&mut a.nav.ranges.keys) {
                        cx.notify();
                    }
                }),
            )
            .capture_key_down(cx.listener(|_, event: &gpui_kit::KeyDownEvent, _, cx| {
                if event.is_held && event.keystroke.key == "escape" {
                    cx.stop_propagation();
                }
            }))
            .capture_key_up(cx.listener(|app, event: &gpui_kit::KeyUpEvent, _, _| {
                app.release_input_key(&event.keystroke.key);
            }))
            .on_action(cx.listener(|app, _: &RangeFilter, w, cx| app.focus_ranges(w, cx)))
            .on_action(
                cx.listener(|app, _: &DrawerNext, w, cx| app.drawer_key("tab", false, w, cx)),
            )
            .on_action(
                cx.listener(|app, _: &DrawerPrev, w, cx| app.drawer_key("backtab", false, w, cx)),
            )
            .capture_action(cx.listener(|app, _: &AppendSegment, w, cx| {
                cx.stop_propagation();
                app.edit_segment(None, w, cx);
            }))
            .capture_action(cx.listener(|app, _: &DayParallel, w, cx| {
                cx.stop_propagation();
                if matches!(app.nav.mode, Mode::Week | Mode::Month)
                    && !app.sending
                    && !app.nav.multi
                {
                    app.open_day_parallel(w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &MarkAll, _, cx| {
                cx.stop_propagation();
                app.mark_all(cx)
            }))
            .capture_action(cx.listener(|app, _: &Today, w, cx| {
                cx.stop_propagation();
                app.perform(Task::Today, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &FollowUp, w, cx| {
                cx.stop_propagation();
                app.jump_related(true, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &FollowDown, w, cx| {
                cx.stop_propagation();
                app.jump_related(false, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &OpenPanel, w, cx| {
                cx.stop_propagation();
                app.open_panel(Panel::Actions, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &MyWeek, w, cx| {
                cx.stop_propagation();
                app.open_week(w, cx)
            }))
            .capture_action(cx.listener(|app, _: &EditLog, w, cx| {
                cx.stop_propagation();
                app.open_panel(Panel::Log, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &Previous, w, cx| {
                cx.stop_propagation();
                app.travel(true, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &NextPage, w, cx| {
                cx.stop_propagation();
                app.travel(false, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &Dismiss, w, cx| {
                cx.stop_propagation();
                if app.model_picker.is_some() {
                    app.dismiss_chat_controls(w, cx);
                } else {
                    app.dismiss_palette(w, cx)
                }
            }))
            .capture_action(cx.listener(move |app, _: &PickPrev, _, cx| {
                if sessions && app.session_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                if sessions {
                    app.step_session(-1, cx)
                } else if app.model_picker.is_some() {
                    app.step_model(-1, cx)
                } else {
                    app.step_command(-1, cx)
                }
            }))
            .capture_action(cx.listener(move |app, _: &PickNext, _, cx| {
                if sessions && app.session_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                if sessions {
                    app.step_session(1, cx)
                } else if app.model_picker.is_some() {
                    app.step_model(1, cx)
                } else {
                    app.step_command(1, cx)
                }
            }))
            .capture_action(cx.listener(|app, _: &RepeatEdit, w, cx| {
                cx.stop_propagation();
                app.perform(Task::Redo, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &RevertEdit, w, cx| {
                cx.stop_propagation();
                app.perform(Task::Undo, w, cx)
            }))
            .capture_action(cx.listener(|app, _: &AcceptMenu, w, cx| {
                cx.stop_propagation();
                if app.model_picker.is_some() {
                    app.accept_model(w, cx)
                } else {
                    app.apply_command(w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &SpawnView, w, cx| app.perform(Task::NewWindow, w, cx)))
            .on_action(
                cx.listener(|app, _: &ChangeAppearance, w, cx| app.perform(Task::Theme, w, cx)),
            )
            .on_action(cx.listener(|app, _: &Exit, w, cx| {
                if app.can_close(w, cx) {
                    w.remove_window();
                }
            }))
            .capture_action(cx.listener(|app, _: &Reconnect, w, cx| {
                if app.offline.is_some() {
                    app.reconnect(w, cx)
                }
            }))
            .capture_action(cx.listener(|app, _: &Find, w, cx| {
                if app.scope_picker {
                    cx.stop_propagation();
                    app.scope_filter.update(cx, |s, cx| s.focus(w, cx));
                } else if app.page == Page::Chat && app.shell_ready(cx) {
                    cx.stop_propagation();
                    app.search_conversations(w, cx);
                } else if app.page == Page::Scopes
                    && !app.nav.finding
                    && app.form.is_none()
                    && !app.sending
                    && app.find_open_document(w, cx)
                {
                    cx.stop_propagation();
                }
            }))
            .on_key_down(cx.listener(|app, event: &gpui_kit::KeyDownEvent, w, cx| {
                if app.scope_picker {
                    if app.scope_filter.read(cx).is_composing() {
                        return;
                    }
                    if event.keystroke.modifiers.modified() {
                        return;
                    }
                    let key = event.keystroke.key.as_str();
                    match key {
                        "left" | "right"
                            if !event.is_held
                                && app.focus.is_focused(w)
                                && app.scope_filter.read(cx).value().trim().is_empty() =>
                        {
                            scope_folds::Tree::Picker.key(app, app.picker_scope, key, cx);
                        }
                        "home" => app.move_scope(isize::MIN, cx),
                        "end" => app.move_scope(isize::MAX, cx),
                        "up" | "k" => app.move_scope(-1, cx),
                        "down" | "j" => app.move_scope(1, cx),
                        "escape" => app.dismiss_scopes(w, cx),
                        "enter" if !event.is_held => app.accept_scope(w, cx),
                        _ => {}
                    }
                    return;
                }
                if app.room_modal_open() && !app.room.editing() {
                    if event.keystroke.key == "escape" {
                        app.dismiss_room(w, cx);
                    }
                    return;
                }
                if app.palette.is_some()
                    || app.model_picker.is_some()
                    || app.page == Page::Chat && app.chat_drawer(w) == Some(true)
                {
                    return;
                }
                // Leave character input to GPUI. Stopping KeyDown propagation
                // also prevents the platform from committing text to Input.
                if app.page == Page::Scopes && app.in_document_find(w, cx) {
                    return;
                }
                // A row menu owns keyboard input until it returns focus to the board.
                if app.page == Page::Board && !app.focus.is_focused(w) {
                    return;
                }
                if app.nav.ranges.keys {
                    app.drawer_keystroke(event, w, cx);
                    cx.stop_propagation();
                    return;
                }
                if !event.keystroke.modifiers.modified()
                    && !event.is_held
                    && !(app.page == Page::Scopes && app.room.editing())
                    && (!app.sending
                        || (app.page == Page::Chat
                            && event.keystroke.key == "f4"
                            && app.running_turn().is_some()))
                    && app.form.is_none()
                    && !app.nav.finding
                {
                    let key = event.keystroke.key.as_str();
                    if key == "f4" && app.page == Page::Chat && app.shell_ready(cx) {
                        app.toggle_chat_panel(false, w, cx);
                        return;
                    }
                    if key == "f2" {
                        app.toggle_sets(w, cx);
                        return;
                    }
                    if app.page == Page::Scopes {
                        if !app.change_view_key(key, w, cx) {
                            app.scope_key(key, w, cx);
                        }
                        return;
                    }
                }
                if app.page == Page::Review
                    && !app.review_picker
                    && app.form.is_none()
                    && !app.sending
                    && app.offline.is_none()
                    && !event.is_held
                    && !event.keystroke.modifiers.modified()
                {
                    if event.keystroke.key == "f4" && app.review_can_fold(app.viewport_width()) {
                        app.details(w, cx);
                    } else if !app.change_view_key(&event.keystroke.key, w, cx) {
                        app.plan_key(&event.keystroke.key, w, cx);
                    }
                    return;
                }
                if event.is_held
                    || event.keystroke.modifiers.modified()
                    || app.nav.finding
                    || app.form.is_some()
                    || app.page != Page::Board
                    || app.sending
                    || app.offline.is_some()
                {
                    return;
                }
                if app.nav.shift.is_some() {
                    if event.keystroke.key == "escape" {
                        app.nav.shift = None;
                        cx.notify();
                    } else {
                        app.shift_key(&event.keystroke.key, w, cx);
                    }
                    return;
                }
                if app.change_view_key(&event.keystroke.key, w, cx) {
                    return;
                }
                #[cfg(feature = "inbox")]
                if app.nav.in_inbox() {
                    let key = event.keystroke.key.as_str();
                    app.inbox_key(key, w, cx);
                    return;
                }
                if app.graph_key(&event.keystroke.key, w, cx) {
                    return;
                }
                if app.nav.multi
                    && app.nav.mode != Mode::Items
                    && matches!(
                        event.keystroke.key.as_str(),
                        "j" | "k" | "enter" | "m" | "space"
                    )
                {
                    return;
                }
                if event.keystroke.key == "v" && app.nav.mode != Mode::Items {
                    return;
                }
                let key = event.keystroke.key.as_str();
                if !app.nav.multi && app.parallel_key(key, w, cx) {
                    return;
                }
                if app.nav.multi {
                    if let Ok(digit @ 0..=9) = key.parse::<usize>() {
                        app.nav.repeat = (app.nav.repeat * 10 + digit).min(999);
                        cx.notify();
                        return;
                    }
                    if key == "m" {
                        app.shift_selection(w, cx);
                        return;
                    }
                    if key != "j" && key != "k" {
                        app.nav.repeat = 0;
                    }
                }
                if (app.nav.multi
                    || !matches!(app.nav.calendar_details, navigation::CalendarDetails::Work))
                    && matches!(
                        event.keystroke.key.as_str(),
                        "t" | "m" | "x" | "d" | "n" | "e"
                    )
                {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "space" if !app.nav.multi => app.open_panel(Panel::Actions, w, cx),
                    "o" | "a" => app.perform(Task::Add, w, cx),
                    "e" => app.perform(Task::Rename, w, cx),
                    "m" if app.enabled(Task::Schedule) => app.schedule_editor(true, w, cx),
                    "t" => app.perform(Task::Schedule, w, cx),
                    "d" => app.perform(Task::Due, w, cx),
                    "n" => app.perform(Task::Unschedule, w, cx),
                    "u" => app.perform(Task::Undo, w, cx),

                    "enter" if app.nav.multi => app.schedule_selection(w, cx),
                    "enter" => app.perform(Task::Details, w, cx),
                    "f4" => app.details(w, cx),
                    "/" => app.find(w, cx),
                    "j" | "k" if app.nav.multi => {
                        app.extend_selection(if key == "j" { 1 } else { -1 }, cx)
                    }
                    "up" | "k" if app.nav.mode == Mode::Items => app.move_selection(-1, cx),
                    "down" | "j" if app.nav.mode == Mode::Items => app.move_selection(1, cx),
                    "v" if app.shown.can_write_work() => {
                        app.toggle_selection(cx);
                    }
                    "space" if app.nav.multi => {
                        if let Some(id) = app.shown.focus {
                            app.mark(id, cx);
                        }
                    }
                    "h" | "left" => app.shift_day(-1, false, w, cx),
                    "l" | "right" => app.shift_day(1, false, w, cx),
                    "x" if app.shown.can_write_work()
                        && app.selected().is_some_and(|r| r.ready) =>
                    {
                        app.completing
                            .get_or_insert_with(|| DraftContext::new(&app.shown));
                    }
                    _ => {}
                }
            }))
            // Act on release so holding X cannot complete the next focused row.
            .on_key_up(cx.listener(|app, event: &gpui_kit::KeyUpEvent, w, cx| {
                if event.keystroke.key == "x"
                    && let Some(target) = app.completing.take()
                    && !app.panels.drawer
                    && !app.nav.in_inbox()
                    && target == DraftContext::new(&app.shown)
                    && !app.nav.multi
                    && !app.nav.finding
                    && matches!(app.nav.calendar_details, navigation::CalendarDetails::Work)
                    && !event.keystroke.modifiers.modified()
                    && app.page == Page::Board
                    && app.form.is_none()
                    && app.offline.is_none()
                    && app.shown.can_write_work()
                    && app.selected().is_some_and(|r| r.ready)
                {
                    app.perform(Task::Done, w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &ReviewPlan, w, cx| {
                if !app.review_picker
                    && !app.shown.confirm
                    && app.shown.can_decide()
                    && app.shown.plan.as_ref().is_some_and(|p| {
                        !app.shown.plan_needs_recheck(p.id)
                            && p.issues.is_empty()
                            && p.status != PlanStatus::Undone
                    })
                {
                    app.submit(Source::Button(DeskAction::Review), w, cx);
                }
            }))
            .on_action(cx.listener(|app, _: &ConfirmPlan, w, cx| {
                if !app.review_picker
                    && app.page == Page::Review
                    && app.shown.can_confirm()
                    && app.shown.can_decide()
                {
                    app.submit(Source::Button(DeskAction::Confirm), w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &FindInChat, w, cx| {
                cx.stop_propagation();
                if app.page == Page::Chat && !app.parked() && app.chat_drawer(w).is_none() {
                    app.find_in_chat(w, cx)
                }
            }))
            .capture_action(cx.listener(|app, _: &NextChat, w, cx| {
                cx.stop_propagation();
                app.cycle_chat(false, false, w, cx);
            }))
            .capture_action(cx.listener(|app, _: &PreviousChat, w, cx| {
                cx.stop_propagation();
                app.cycle_chat(true, false, w, cx);
            }))
            .capture_action(cx.listener(|app, _: &CloseChatTab, w, cx| {
                cx.stop_propagation();
                app.close_current_tab(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &RecentChat, w, cx| {
                cx.stop_propagation();
                app.cycle_chat(false, true, w, cx);
            }))
            .capture_action(cx.listener(|app, _: &NewConversation, w, cx| {
                cx.stop_propagation();
                app.new_conversation(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &ScopeSave, w, cx| {
                if app.room.composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                #[cfg(all(target_os = "linux", feature = "vault-sources"))]
                if app.preview_source_question(w, cx) {
                    return;
                }
                app.save_room(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &ChooseProject, w, cx| {
                cx.stop_propagation();
                #[cfg(target_os = "linux")]
                app.open_active_project(w, cx);
                #[cfg(not(target_os = "linux"))]
                let _ = (app, w);
            }))
            .capture_action(cx.listener(|app, _: &ChooseModel, w, cx| {
                cx.stop_propagation();
                app.open_model_picker(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &Compose, w, cx| {
                if app.page == Page::Chat && app.chat_input_composing(cx) {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                app.navigate(Page::Chat, w, cx);
            }))
            .capture_action(cx.listener(|app, _: &Plans, w, cx| {
                cx.stop_propagation();
                app.toggle_review(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &PickScope, w, cx| {
                cx.stop_propagation();
                app.open_scopes(w, cx);
            }))
            .capture_action(cx.listener(|app, _: &Scopes, w, cx| {
                cx.stop_propagation();
                if app.scope_picker {
                    app.dismiss_scopes(w, cx);
                }
                app.manage_scopes(w, cx);
            }))
            .on_action(cx.listener(|app, _: &ScopePrev, w, cx| {
                if app.scope_picker {
                    app.move_scope(-1, cx)
                } else {
                    app.room_step(-1, w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &ScopeNext, w, cx| {
                if app.scope_picker {
                    app.move_scope(1, cx)
                } else {
                    app.room_step(1, w, cx)
                }
            }))
            .on_action(cx.listener(|app, _: &ScopeEnter, w, cx| app.enter_room(w, cx)))
            .capture_action(cx.listener(move |app, _: &Back, w, cx| {
                if app.nav.ranges.keys {
                    app.nav.ranges.keys = false;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if (sessions && app.session_composing(cx))
                    || (app.page == Page::Scopes && app.room.composing(cx))
                {
                    cx.propagate();
                    return;
                }
                cx.stop_propagation();
                if cx.stop_active_drag(w) {
                    return;
                }
                #[cfg(feature = "inbox")]
                if app.page == Page::Board
                    && app.nav.in_inbox()
                    && !app.focus.is_focused(w)
                    && app
                        .inbox_drafts
                        .get(&app.shown.scope)
                        .is_some_and(|draft| draft.read(cx).is_composing())
                {
                    cx.propagate();
                    return;
                }
                if app.form.as_ref().is_some_and(|form| form.page == app.page) {
                    app.cancel_form(w, cx);
                } else if app.page == Page::Board && app.nav.in_inbox() && !app.nav.finding {
                    #[cfg(feature = "inbox")]
                    app.back_inbox(w, cx);
                } else if app.page == Page::Chat
                    && let Some(left) = app.chat_drawer(w)
                {
                    app.toggle_chat_panel(left, w, cx);
                } else if app.page == Page::Chat && app.chat_input_composing(cx) {
                    cx.propagate();
                } else if app.page == Page::Chat && app.dismiss_chat_controls(w, cx) {
                } else if app.page == Page::Chat && app.live.is_some() {
                    app.stop_reply(cx);
                } else if app.page == Page::Scopes
                    && !app.room.editing()
                    && app.panels.journal_work.take().is_some()
                {
                    cx.notify();
                } else if app.page == Page::Scopes && app.dismiss_room(w, cx) {
                } else if app.page == Page::Review && app.review_picker {
                    app.review_picker = false;
                    cx.notify();
                } else if app.shown.confirm && matches!(app.page, Page::Review | Page::Chat) {
                    app.submit(Source::Button(DeskAction::Cancel), w, cx);
                } else if app.page == Page::Board && app.nav.finding {
                    if app.search.read(cx).is_composing() {
                        cx.propagate();
                    } else {
                        app.clear_search(w, cx);
                    }
                } else if app.page == Page::Review {
                    app.close_review(w, cx);
                } else if app.page == Page::Board
                    && app.nav.mode == Mode::Graph
                    && app.nav.canvas.clear()
                {
                    cx.notify();
                } else if app.page == Page::Board && app.nav.multi {
                    app.nav.clear_marks();
                    app.nav.reveal_cursor(&app.shown);
                    cx.notify();
                } else if app.page == Page::Board
                    && app.panes(w.viewport_size().width.to_f64() as f32).floating
                {
                    app.details(w, cx);
                } else if app.panels.peek.take().is_some() {
                    w.focus(&app.focus, cx);
                    cx.notify();
                } else if app.list_key() == Some(layout::ListKey::Schedule)
                    && !app.panels.schedule_detail.pinned()
                    && app.panels.schedule_detail.visible(true)
                {
                    app.panels.schedule_detail.clear_temporary();
                    w.focus(&app.focus, cx);
                    cx.notify();
                } else if app.page == Page::Board && app.nav.compact_details {
                    app.nav.compact_details = false;
                    cx.notify();
                } else if app.page == Page::Board && app.nav.review_board {
                    app.navigate(Page::Review, w, cx);
                } else {
                    app.error = None;
                    app.notice = None;
                    app.navigate(Page::Board, w, cx);
                }
            }))
            .capture_action(cx.listener(|app, _: &HistoryUp, w, cx| {
                if app.page == Page::Board {
                    app.shift_day(-1, false, w, cx)
                } else if app.page == Page::Chat {
                    app.scroll_history(1., cx)
                }
            }))
            .capture_action(cx.listener(|app, _: &HistoryDown, w, cx| {
                if app.page == Page::Board {
                    app.shift_day(1, false, w, cx)
                } else if app.page == Page::Chat {
                    app.scroll_history(-1., cx)
                }
            }))
            .child(self.header(width, cx))
            .child(body);
        #[cfg(all(target_os = "linux", feature = "inbox"))]
        {
            root = root.capture_action(cx.listener(|app, _: &PrivateMail, w, cx| {
                cx.stop_propagation();
                app.open_mail(w, cx)
            }));
        }
        let create = self
            .form
            .as_ref()
            .filter(|form| form.page == self.page && form.kind.adding() && !self.panels.fold_form);
        let modal = sessions
            || self.room_modal_open()
            || self.scope_picker
            || self.palette.is_some()
            || self.nav.shift.is_some()
            || create.is_some();
        root = self
            .decorate(root, width, height, cx)
            .children(crate::components::backdrop::layer(
                modal && !self.panels.drawer,
            ));
        if let Some(form) = create {
            root = root.child(self.create_dialog(form, cx));
        }
        if sessions {
            return root.child(self.session_overlay(cx));
        }
        root = root.children(self.room_overlay(cx));
        if self.scope_picker {
            root = root.child(self.scope_menu(width, height, cx));
        }
        if let Some((from, to)) = self.nav.shift {
            root = root.child(self.date_picker(from, to, width, height, cx));
        }
        if self.palette.is_some() {
            root = root.child(self.command_panel(width, height, cx));
        }
        if let Some(picker) = &self.model_picker {
            root = root.child(self.model_overlay(picker, width, height, cx));
        }
        #[cfg(target_os = "android")]
        {
            let focused = root
                .id("android-workbench-root")
                .role(gpui_kit::accesskit::Role::Group)
                .aria_label("工作区");
            div().size_full().child(focused)
        }
        #[cfg(not(target_os = "android"))]
        root
    }
}

#[cfg(target_os = "android")]
impl Workbench {
    pub(super) fn new_view(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.perform(Task::NewWindow, w, cx);
    }
}
