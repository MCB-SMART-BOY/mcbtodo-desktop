//! Each Scope owns several device-local conversations. The
//! shared Desk handles authorization, agent disclosure, and plan decisions.
use super::*;
use chrome::{control, outline};
use gpui_kit::{
    ClipboardItem,
    component::input::{IndentInline, Textarea},
};
use gpui_kit::{Focusable as _, prelude::FluentBuilder as _};
use layout::DrawerTarget;

use mcbtodo_client::desk::{Conversation, Tool};
mod answers;
mod approval;
use crate::components::pane::{self, Role};
pub(super) mod composer;
mod picker;
mod rich_text;
mod turn;
mod vault;
pub(in crate::desk::ui) use composer::agent_label;
use composer::prompt_text;
pub(in crate::desk) use picker::ModelPicker;

const FLOATING_CONTEXT_MAX: f32 = 850.;

fn context_width(viewport: f32, paper: f32) -> f32 {
    if viewport <= 620. {
        paper
    } else if viewport <= FLOATING_CONTEXT_MAX {
        paper.min(330.)
    } else {
        crate::components::detail_width(viewport)
    }
}

// A narrow paper uses the same list in a keyboard picker. Opening that
// picker must never change the user's docked layout or its scroll position.
fn list_fits(paper: f32, context: f32) -> bool {
    paper - context >= 640.
}

#[derive(Default)]
pub(in crate::desk) struct ChatPanels {
    answer: Option<Box<answers::Search>>,
    question: Option<answers::Running>,
    search: Option<Entity<InputState>>,
    session_cursor: Option<Id>,
    session_scroll: UniformListScrollHandle,
    dock_scroll: UniformListScrollHandle,
    list_hidden: bool,
    recent_folded: bool,
    recent_scroll: gpui_kit::ScrollHandle,
    context: bool,
    drawer: Option<bool>,
    permission: Option<vault::Panel>,
    expanded_write: Option<u64>,
    pinned: std::collections::HashSet<(Id, Id)>,
    #[cfg(all(feature = "team", target_os = "linux"))]
    confirm_time: Option<Box<turn::Confirmation>>,
}

impl ChatPanels {
    pub(in crate::desk) fn cancel_timing(&mut self) -> bool {
        #[cfg(all(feature = "team", target_os = "linux"))]
        {
            self.confirm_time.take().is_some()
        }
        #[cfg(not(all(feature = "team", target_os = "linux")))]
        {
            false
        }
    }

    pub(in crate::desk) fn with_context(context: bool) -> Self {
        Self {
            context,
            ..Self::default()
        }
    }
    fn visible(&self, left: bool, width: f32) -> bool {
        if left || width <= FLOATING_CONTEXT_MAX {
            self.drawer == Some(left)
        } else {
            self.context
        }
    }

    fn toggle(&mut self, left: bool, width: f32) {
        let show = !self.visible(left, width);
        self.search = None;
        self.session_cursor = None;
        self.drawer = if left || width <= FLOATING_CONTEXT_MAX {
            show.then_some(left)
        } else {
            self.context = show;
            None
        };
    }
}

const PROMPTS: &[(&str, &str)] = &[
    ("/today", "当日安排与截止"),
    ("/attach", "引用本轮材料"),
    ("/next", "接下来能做什么"),
    ("/why", "查看前置条件"),
    ("/focus ", "选择工作项"),
    #[cfg(target_os = "linux")]
    ("/agent ", "查看或选择输入程序"),
    #[cfg(target_os = "linux")]
    ("/agent-tui ", "以系统账号打开独立终端，不传入工作内容"),
    #[cfg(target_os = "linux")]
    ("/agent-root", "核对 Vault 根目录访问"),
    #[cfg(target_os = "linux")]
    ("/agent-cli", "核对原生 CLI 权限"),
    #[cfg(target_os = "linux")]
    ("/ask ", "不附上当前工作"),
    #[cfg(target_os = "linux")]
    ("/ask --focus ", "附上工作和日期，CLI 仅可查询"),
    ("/chat-new ", "另开会话，可指定标题"),
    ("/chat-title ", "修改会话标题"),
    ("/switch ", "切换到其他会话"),
    ("/sessions", "列出当前范围的会话"),
    ("/notes", "阅读范围说明"),
    ("/whoami", "核对身份与权限"),
    ("/add ", "新建工作"),
    ("/edit ", "更改当前工作标题"),
    ("/time ", "安排时间"),
    ("/due ", "设定截止日期"),
    ("/done", "完成当前工作"),
    ("/undo", "撤销上次操作"),
    ("/redo", "重做已撤销的操作"),
    ("/new", "开始草拟共享计划"),
    ("/cancel", "退出起草或取消确认"),
    ("/plan", "取回最新计划"),
    ("/review", "预览计划"),
    ("/help", "查看完整命令"),
];

fn tool_status(name: &str, status: &str) -> (&'static str, u32, Icon) {
    match status {
        "completed" => match name {
            "shell" | "commandExecution" | "bash" | "mcbtodo · 原生 CLI" => {
                ("命令结束", colors().muted, Icon::Command)
            }
            "mcbtodo · 日历统计" => ("查询结果", colors().muted, Icon::Calendar),
            "mcbtodo · 预览" => ("未提交", colors().muted, Icon::Command),
            "mcbtodo · 无变更" => ("无变更", colors().muted, Icon::Command),
            "mcbtodo · 写入回执" => ("已提交", colors().positive, Icon::Check),
            "mcbtodo · 计划回执" => ("已确认", colors().positive, Icon::Check),
            _ => ("已完成", colors().positive, Icon::Check),
        },
        "running" => ("运行中", colors().amber, Icon::Clock),
        "pending" => ("待审批", colors().amber, Icon::Lock),
        "denied" | "rejected" if name == "mcbtodo · 变更确认" => {
            ("已拒绝写入", colors().subtle, Icon::Lock)
        }
        "denied" | "rejected" => ("已拒绝", colors().muted, Icon::Lock),
        "cancelled" | "canceled" => ("已停止", colors().muted, Icon::Close),
        "failed" => ("失败", colors().red, Icon::Close),
        "unknown" if matches!(name, "shell" | "commandExecution" | "bash") => {
            ("无退出状态", colors().muted, Icon::Command)
        }
        "unknown" => ("未收到结果", colors().muted, Icon::Command),
        _ => ("未知", colors().muted, Icon::Command),
    }
}

fn reply_text<'a>(actor: Option<&str>, text: &'a str) -> &'a str {
    actor
        .and_then(|name| text.strip_prefix(name)?.strip_prefix(" · "))
        .unwrap_or(text)
}

pub(super) fn plan_source(source: &str) -> String {
    source.strip_prefix("agent:").map_or_else(
        || source.to_owned(),
        |name| format!("来自 {}", agent_label(name)),
    )
}

fn request_text(line: &str) -> &str {
    match line.trim() {
        "/today" => "查看当日安排",
        "/next" => "查看下一步",
        "/why" => "查看当前工作的前置条件",
        "/notes" => "查看范围说明",
        "/review" => "核对计划差异",
        "/new" => "开始草拟计划",
        "/whoami" => "查看我的身份与权限",
        _ => prompt_text(line),
    }
}

// Show successful local navigation as a single event. Preserve the original
// transcript for copying and never reinterpret a literal /ask as navigation.
fn navigation<'a>(command: &str, reply: &'a str) -> Option<&'a str> {
    let (action, arg) = command.trim().split_once(' ')?;
    match action {
        "/focus" => {
            let (title, id) = reply.strip_prefix("当前工作 ")?.rsplit_once(" · ")?;
            (id == arg && id.parse::<Id>().is_ok()).then_some(title)
        }
        "/agent" => {
            let (name, _) = reply.strip_prefix("已选择 ")?.split_once(" · 主体 ")?;
            (name == arg).then_some(agent_label(name))
        }
        _ => None,
    }
}

pub(super) fn section(label: &'static str) -> Div {
    caption(label)
        .text_size(px(12.))
        .line_height(px(19.))
        .text_color(rgb(colors().text))
        .font_weight(FontWeight::SEMIBOLD)
        .flex_none()
}
pub(super) fn rule() -> Div {
    div().h(px(1.)).bg(rgb(colors().border)).flex_none().my_2()
}
fn open_page(
    id: &'static str,
    label: &'static str,
    kind: Icon,
    page: Page,
    cx: &mut Context<Workbench>,
) -> Stateful<Div> {
    control(id)
        .child(icon(kind, colors().muted))
        .child(label)
        .on_click(cx.listener(move |app, _, w, cx| app.navigate(page, w, cx)))
}

// Never complete over an argument or silently add --focus to /ask.
fn completions(text: &str) -> impl Iterator<Item = (&'static str, &'static str)> + '_ {
    let prefix = text.trim_start();
    let eligible = prefix.starts_with('/') && !prefix.contains(char::is_whitespace);
    PROMPTS
        .iter()
        .copied()
        .filter(move |(command, _)| eligible && command.starts_with(prefix) && *command != prefix)
}

// Keep selection attached to a conversation across sorting and pinning.
// A vanished selection must not silently open a different conversation.
fn session_index(items: &[Conversation], selected: Option<Id>) -> Option<usize> {
    match selected {
        Some(id) => items.iter().position(|s| s.id == id),
        None => (!items.is_empty()).then_some(0),
    }
}

impl Workbench {
    pub(super) fn chat_width(&self, width: f32) -> f32 {
        let panes = self.panes(width);
        (width - panes.rail - panes.trailing - 2.).max(1.)
    }
    pub(in crate::desk) fn chat_panel(&self, left: bool, width: f32) -> bool {
        self.chat_panels.visible(left, width)
    }

    pub(in crate::desk) fn chat_drawer(&self, w: &Window) -> Option<bool> {
        self.chat_panels
            .drawer
            .filter(|left| *left || w.viewport_size().width.to_f64() as f32 <= FLOATING_CONTEXT_MAX)
    }

    fn sessions_fit(&self, viewport: f32) -> bool {
        let context = if viewport > FLOATING_CONTEXT_MAX && self.chat_panel(false, viewport) {
            crate::components::detail_width(viewport)
        } else {
            0.
        };
        list_fits(self.chat_width(viewport), context)
    }

    fn session_width(&self, viewport: f32) -> f32 {
        if self.sessions_fit(viewport) && !self.chat_panels.list_hidden {
            pane::list_width(viewport)
        } else {
            0.
        }
    }

    pub(in crate::desk) fn toggle_chat_panel(
        &mut self,
        left: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != Page::Chat || self.settings.is_some() || self.model_picker.is_some() {
            return;
        }
        let width = w.viewport_size().width.to_f64() as f32;
        self.panels.drawer = false;
        if left && self.chat_panels.drawer != Some(true) {
            if self.sessions_fit(width) {
                self.chat_panels.list_hidden = !self.chat_panels.list_hidden;
                cx.notify();
            } else {
                self.search_conversations(w, cx);
            }
            return;
        }
        self.chat_panels.toggle(left, width);
        if left || width <= FLOATING_CONTEXT_MAX {
            if self.chat_panels.drawer.is_some() || self.live.is_some() {
                w.focus(&self.focus, cx);
            } else if let Some(name) = &self.chat_rename {
                name.update(cx, |s, cx| s.focus(w, cx));
            } else {
                self.input.update(cx, |s, cx| s.focus(w, cx));
            }
        }
        cx.notify();
    }

    pub(in crate::desk) fn search_conversations(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page != Page::Chat
            || self.settings.is_some()
            || self.model_picker.is_some()
            || self.lookup.is_some()
            || self.chat_panels.drawer == Some(true)
            || self.input.read(cx).is_composing()
        {
            return;
        }
        self.chat_panels
            .toggle(true, w.viewport_size().width.into());

        self.chat_panels.session_scroll = UniformListScrollHandle::default();
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("搜索会话标题"));
        cx.subscribe_in(&input, w, |app, field, e: &InputEvent, w, cx| {
            if app.chat_panels.search.as_ref() != Some(field) || field.read(cx).is_composing() {
                return;
            }
            match e {
                InputEvent::Change => {
                    app.chat_panels.session_cursor = None;
                    app.chat_panels
                        .session_scroll
                        .scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    let items = app.matching_sessions(cx);
                    if let Some(i) = session_index(&items, app.chat_panels.session_cursor) {
                        app.select_conversation(app.shown.scope, items[i].id, w, cx);
                    }
                }
                _ => {}
            }
        })
        .detach();
        input.update(cx, |s, cx| s.focus(w, cx));
        self.chat_panels.search = Some(input);
        cx.notify();
    }

    pub(super) fn scroll_history(&mut self, direction: f32, cx: &mut Context<Self>) {
        if self.page == Page::Chat {
            cx.stop_propagation();
            let mut offset = self.history.offset();
            offset.y += self.history.bounds().size.height * direction * 0.85;
            offset.y = offset.y.clamp(-self.history.max_offset().y, px(0.));
            self.history.set_offset(offset);
            self.follow_latest = offset.y + self.history.max_offset().y <= px(1.);
            self.unread_reply &= !self.follow_latest;
            cx.notify();
        }
    }
    pub(in crate::desk) fn new_conversation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Chat && !self.sending {
            self.dismiss_chat_controls(w, cx);
            self.submit(Source::Button(DeskAction::NewChat(String::new())), w, cx);
            self.input.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    // An independent settings page hides temporary overlays but keeps the
    // pending title edit and composer alive in the original conversation.
    pub(super) fn close_chat_popovers(&mut self, window: &Window) -> bool {
        let drawer = self.chat_drawer(window).is_some();
        self.chat_panels.drawer = None;
        self.chat_panels.search = None;
        let permission = self.chat_panels.permission.take().is_some();
        let timing = self.chat_panels.cancel_timing();
        self.model_picker.take().is_some() || drawer || permission || timing
    }

    pub(in crate::desk) fn dismiss_chat_controls(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let popup = self.close_chat_popovers(window);
        let closed = self.chat_rename.take().is_some() || popup;
        if closed {
            self.input.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
        }
        closed
    }

    fn rename_thread(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.chat_rename.is_none() {
            return;
        }
        let text = text.trim();
        if text.is_empty() || text.chars().count() > 80 || text.chars().any(char::is_control) {
            self.error = Some("请输入 1 至 80 个字符的会话名称。".into());
            cx.notify();
            return;
        }
        self.dismiss_chat_controls(window, cx);
        self.submit(
            Source::Button(DeskAction::ChatTitle(text.to_string())),
            window,
            cx,
        );
    }

    fn conversation_title(&self, name: &str, cx: &mut Context<Self>) -> Div {
        if let Some(entry) = &self.chat_rename {
            return row()
                .min_w_0()
                .flex_1()
                .child(
                    div().min_w_0().flex_1().child(
                        Input::new(entry)
                            .aria_label("会话名称")
                            .w_full()
                            .h(px(34.))
                            .bg(rgb(colors().field)),
                    ),
                )
                .child(control("cancel-name").child("取消").on_click(cx.listener(
                    |app, _, w, cx| {
                        app.dismiss_chat_controls(w, cx);
                    },
                )))
                .child(primary_button("save-name", "保存").on_click(cx.listener(
                    |app, _, w, cx| {
                        if let Some(entry) = &app.chat_rename {
                            let text = entry.read(cx).value().to_string();
                            app.rename_thread(&text, w, cx);
                        }
                    },
                )));
        }
        let name = name.to_owned();
        let mut header = row().flex_1().min_w_0().child(
            title(name.clone())
                .text_size(px(15.))
                .flex_shrink(1.)
                .min_w_0(),
        );
        if !self.sending {
            let rename = control("chat-rename")
                .px_1()
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("重命名会话").build(w, cx)
                })
                .child(icon(Icon::Edit, colors().muted));
            header = header.child(rename.on_click(cx.listener(move |app, _, w, cx| {
                let input = cx.new(|cx| InputState::new(w, cx).placeholder("会话名称"));
                cx.subscribe_in(&input, w, |app, entry, event: &InputEvent, w, cx| {
                    if matches!(event, InputEvent::PressEnter { .. })
                        && !entry.read(cx).is_composing()
                    {
                        let value = entry.read(cx).value().to_string();
                        app.rename_thread(&value, w, cx);
                    }
                })
                .detach();
                input.update(cx, |s, cx| {
                    s.set_value(name.clone(), w, cx);
                    s.focus(w, cx);
                    s.select_all(w, cx);
                });
                app.chat_rename = Some(input);
                cx.notify();
            })));
        }
        header
    }

    fn ordered_sessions(&self, limit: usize) -> Vec<Conversation> {
        let mut sessions = self.shown.conversations();
        let rank = |s: &Conversation| {
            (
                !self.chat_panels.pinned.contains(&(self.shown.scope, s.id)),
                std::cmp::Reverse(s.updated),
                s.id != self.shown.conversation_id(),
                s.id,
            )
        };
        // Only the full picker needs all rows ordered. Keep recent sessions in
        // the same deterministic order even when timestamps coincide.
        if limit < sessions.len() {
            sessions.select_nth_unstable_by_key(limit, rank);
            sessions.truncate(limit);
        }
        sessions.sort_unstable_by_key(rank);
        sessions
    }

    fn matching_sessions(&self, cx: &Context<Self>) -> Vec<Conversation> {
        let mut items = self.ordered_sessions(usize::MAX);
        if let Some(field) = &self.chat_panels.search {
            let query = field.read(cx).value().trim().to_lowercase();
            if !query.is_empty() {
                items.retain(|s| s.title.to_lowercase().contains(&query));
            }
        }
        items
    }

    pub(super) fn session_composing(&self, cx: &App) -> bool {
        self.chat_panels
            .search
            .as_ref()
            .is_some_and(|input| input.read(cx).is_composing())
    }

    pub(super) fn step_session(&mut self, delta: isize, cx: &mut Context<Self>) {
        let items = self.matching_sessions(cx);
        let Some(last) = items.len().checked_sub(1) else {
            return;
        };
        // A refresh can remove a selected conversation. Only an explicit
        // navigation key may pick a replacement, never Enter alone.
        let next = session_index(&items, self.chat_panels.session_cursor)
            .map(|i| i.saturating_add_signed(delta).min(last))
            .unwrap_or(if delta < 0 { last } else { 0 });
        self.chat_panels.session_cursor = Some(items[next].id);
        self.chat_panels
            .session_scroll
            .scroll_to_item(next, ScrollStrategy::Nearest);
        cx.notify();
    }

    pub(super) fn has_recent_group(&self) -> bool {
        self.page == Page::Chat && self.chat_panels.drawer != Some(true)
    }

    pub(super) fn recent_targets(&self) -> Vec<Id> {
        if self.chat_panels.recent_folded {
            return Vec::new();
        }
        self.ordered_sessions(5).into_iter().map(|s| s.id).collect()
    }

    pub(super) fn reveal_recent(&self, index: usize) {
        self.chat_panels.recent_scroll.scroll_to_item(index);
    }

    pub(super) fn fold_recent(&mut self, cx: &mut Context<Self>) {
        self.chat_panels.recent_folded = !self.chat_panels.recent_folded;
        cx.notify();
    }

    pub(super) fn select_conversation(
        &mut self,
        scope: Id,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending || self.shown.scope != scope || self.page != Page::Chat {
            return;
        }
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        if self.shown.conversation_id() != id {
            self.dismiss_chat_controls(w, cx);
            self.submit(Source::Button(DeskAction::Switch(id)), w, cx);
        } else if self.chat_drawer(w) == Some(true) {
            self.toggle_chat_panel(true, w, cx);
            return;
        }
        self.input.update(cx, |s, cx| s.focus(w, cx));
    }

    fn session_item(
        &self,
        session: &Conversation,
        picker_selected: Option<bool>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let desk = &self.shown;
        let current = desk.conversation_id();
        let scope = desk.scope;
        let id = session.id;
        let full_list = picker_selected.is_some();
        let active = current == id;
        let pinned = self.chat_panels.pinned.contains(&(scope, id));
        let draft = self.drafts.0.contains_key(&(scope, id))
            || active && !self.input.read(cx).value().is_empty();
        let mut tip = session.title.clone();
        if session.updated > 0
            && let Some(dt) = chrono::DateTime::from_timestamp(session.updated, 0)
        {
            tip.push_str(
                &dt.with_timezone(&desk.zone)
                    .format(" · %m/%d %H:%M")
                    .to_string(),
            );
        }
        let summary = format!(
            "{}本机会话 · {} 条消息",
            if draft { "草稿 · " } else { "" },
            session.count
        );
        let line_id = if full_list {
            format!("thread-{id}")
        } else {
            format!("recent-chat-{id}")
        };
        let mut line = pane::entry(
            line_id,
            if active { Icon::Check } else { Icon::Chat },
            session.title.clone(),
            Some(summary.clone()),
            picker_selected.unwrap_or(active),
        )
        .aria_label(format!("{} · {summary}", session.title))
        .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        .child(
            control(format!("pin-chat-{full_list}-{id}"))
                .size(px(if cfg!(target_os = "android") {
                    44.
                } else {
                    28.
                }))
                .px_0()
                .aria_label(if pinned { "取消置顶" } else { "置顶" })
                .child(icons::icon_at(
                    Icon::Pin,
                    if pinned {
                        colors().accent
                    } else {
                        colors().muted
                    },
                    14.,
                ))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(if pinned {
                        "取消置顶"
                    } else {
                        "在本窗口置顶"
                    })
                    .build(w, cx)
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    if app.shown.scope == scope && app.shown.conversation_id() == current {
                        if !app.chat_panels.pinned.remove(&(scope, id)) {
                            app.chat_panels.pinned.insert((scope, id));
                        }
                        if full_list {
                            app.chat_panels.session_cursor = Some(id);
                        }
                        if let Some(i) = session_index(&app.matching_sessions(cx), Some(id)) {
                            let scroll = if full_list {
                                &app.chat_panels.session_scroll
                            } else {
                                &app.chat_panels.dock_scroll
                            };
                            scroll.scroll_to_item(i, ScrollStrategy::Nearest);
                        }
                        cx.notify();
                    }
                })),
        );
        if !full_list {
            line = self.drawer_mark(DrawerTarget::Conversation(scope, id), line);
        }
        line.on_click(cx.listener(move |app, _, w, cx| {
            if app.shown.conversation_id() == current {
                app.select_conversation(scope, id, w, cx);
            }
        }))
    }

    fn new_chat_button(id: &'static str, size: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        control(id)
            .aria_label("新建会话")
            .size(px(28.))
            .px_0()
            .child(icons::icon_at(Icon::Plus, colors().muted, size))
            .tooltip(|w, cx| {
                gpui_kit::component::tooltip::Tooltip::new("新建会话    Ctrl N").build(w, cx)
            })
            .on_click(cx.listener(|app, _, w, cx| {
                if app.panels.drawer && !app.sending {
                    app.dismiss_drawer(w, cx);
                }
                app.new_conversation(w, cx);
            }))
    }

    pub(super) fn recent_chats(&self, cx: &mut Context<Self>) -> Div {
        let folded = self.chat_panels.recent_folded;
        let heading = row()
            .flex_none()
            .h(px(29.))
            .child(
                self.drawer_mark(
                    DrawerTarget::Link(DrawerLink::FoldRecent),
                    control("fold-recent-chats"),
                )
                .flex_1()
                .justify_start()
                .h(px(29.))
                .px(px(6.))
                .gap(px(5.))
                .child(icons::icon_at(
                    if folded { Icon::Right } else { Icon::Down },
                    colors().muted,
                    13.,
                ))
                .child(caption("最近会话").text_size(px(11.)))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.fold_recent(cx);
                })),
            )
            .child(self.drawer_mark(
                DrawerTarget::Link(DrawerLink::NewChat),
                Self::new_chat_button("recent-chat-new", 13., cx),
            ));
        let rail = column()
            .min_h_0()
            .px(px(10.))
            .gap(px(3.))
            .mt(px(8.))
            .child(heading);
        if folded {
            return rail;
        }
        let mut list = column()
            .id("recent-thread-list")
            .track_scroll(&self.chat_panels.recent_scroll)
            .min_h_0()
            .overflow_y_scroll()
            .gap(px(2.));
        for session in self.ordered_sessions(5) {
            list = list.child(self.session_item(&session, None, cx));
        }
        rail.child(list)
    }

    pub(super) fn session_overlay(&self, cx: &mut Context<Self>) -> Div {
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui_kit::rgba(colors().scrim))
            .child(
                div()
                    .id("close-session-picker")
                    .absolute()
                    .inset_0()
                    .on_click(cx.listener(|app, _, w, cx| app.toggle_chat_panel(true, w, cx))),
            )
            .child(
                self.session_list(None, cx)
                    .occlude()
                    .shadow(flyout_shadow()),
            )
    }

    fn session_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle(
            "chat-sessions",
            Role::List,
            open,
            if open {
                "收起会话列表"
            } else {
                "展开会话列表"
            },
        )
        .on_click(cx.listener(|app, _, w, cx| app.toggle_chat_panel(true, w, cx)))
    }

    fn session_list(&self, dock: Option<f32>, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let picker = dock.is_none();
        let items = if picker {
            self.matching_sessions(cx)
        } else {
            self.ordered_sessions(usize::MAX)
        };
        let cursor = session_index(&items, self.chat_panels.session_cursor);
        let (id, scroll) = if picker {
            ("chat-picker", &self.chat_panels.session_scroll)
        } else {
            ("chat-threads", &self.chat_panels.dock_scroll)
        };
        let count = items.len();
        let list = column()
            .min_h_0()
            .flex_1()
            .px_2()
            .py_1()
            .when(count == 0, |l| {
                l.child(
                    caption(if picker {
                        "没有匹配的会话"
                    } else {
                        "新建会话后可在这里切换"
                    })
                    .p_2(),
                )
            })
            .when(count > 0, |l| {
                l.child(
                    uniform_list(
                        id,
                        count,
                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|i| {
                                    items.get(i).map(|s| {
                                        app.session_item(s, picker.then_some(cursor == Some(i)), cx)
                                    })
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(scroll)
                    .flex_1(),
                )
            });
        let mut heading =
            pane::header(if picker { "查找会话" } else { "会话" }).when(!self.sending, |h| {
                h.child(Self::new_chat_button(
                    if picker { "picker-new" } else { "chat-new" },
                    16.,
                    cx,
                ))
            });
        let mut footer = pane::footer().child(self.session_toggle(true, cx));
        let frame = if let Some(width) = dock {
            heading = heading.child(
                control("filter-sessions")
                    .aria_label("查找会话")
                    .child(icon(Icon::Find, colors().muted))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("按标题查找会话").build(w, cx)
                    })
                    .on_click(cx.listener(|a, _, w, cx| a.search_conversations(w, cx))),
            );
            if cfg!(target_os = "linux") && !self.sending {
                footer = footer.child(div().flex_1()).child(
                    control("chat-settings")
                        .child(icon(Icon::Settings, colors().muted))
                        .child("连接设置")
                        .on_click(cx.listener(|app, _, w, cx| app.open_agent_settings(w, cx))),
                );
            }
            pane::frame(Role::List, width).child(heading)
        } else {
            footer = footer.child(caption("↑ ↓ 选择    ↵ 打开").truncate());
            let height = 225. + count.clamp(2, 7) as f32 * pane::SUMMARY_HEIGHT;
            column()
                .w(px(430.))
                .max_w(gpui_kit::relative(0.92))
                .h(px(height))
                .max_h(gpui_kit::relative(0.91))
                .flex_none()
                .rounded(px(12.))
                .overflow_hidden()
                .border_1()
                .border_color(rgb(colors().border))
                .bg(rgb(colors().panel))
                .child(heading)
                .when_some(self.chat_panels.search.as_ref(), |p, input| {
                    p.child(div().px_3().pt_2().child(Input::new(input)))
                })
        };
        frame
            .child(list)
            .child(
                caption("本机保留最近 100 条消息")
                    .px_3()
                    .text_size(px(12.))
                    .truncate()
                    .flex_none(),
            )
            .child(
                control(if picker {
                    "picker-identity"
                } else {
                    "chat-identity"
                })
                .justify_start()
                .h(px(38.))
                .child(icon(Icon::Lock, colors().muted))
                .child(div().flex_1().truncate().child(desk.user_name().to_owned()))
                .child(caption(if desk.can_write_work() {
                    "可编辑工作"
                } else {
                    "工作只读"
                }))
                .child(icon(Icon::Right, colors().muted))
                .on_click(cx.listener(|app, _, w, cx| {
                    app.dismiss_chat_controls(w, cx);
                    app.submit(Source::Button(DeskAction::Whoami), w, cx)
                })),
            )
            .child(footer)
    }

    fn chat_work(&self, r: &Row, cx: &mut Context<Self>) -> Stateful<Div> {
        let work = r.item.id;
        let name = div()
            .flex_1()
            .min_w_0()
            .text_size(px(12.))
            .line_height(px(19.))
            .text_color(rgb(colors().subtle))
            .child(r.item.title.clone());
        let link = row()
            .id("chat-work")
            .flex_none()
            .min_w_0()
            .gap(px(7.))
            .px(px(3.))
            .py(px(7.))
            .rounded(px(6.))
            .child(icons::icon_at(Icon::Calendar, colors().muted, 14.))
            .child(name);
        if self.sending || self.shown.confirm || self.offline.is_some() || self.form.is_some() {
            return link;
        }
        link.cursor_pointer()
            .hover(|s| s.bg(rgb(colors().hover)))
            .child(icon(Icon::Right, colors().muted))
            .on_click(cx.listener(move |app, _, w, cx| app.inspect_visible_work(work, w, cx)))
    }

    fn chat_context(&self, width: f32, floating: bool, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        // External recipients and commands keep their disclosure at the top.
        let local_note = desk.agent_name() == "local"
            && self.live.is_none()
            && !self.input.read(cx).value().trim_start().starts_with('/');
        let mut rail = column()
            .gap(px(8.))
            .flex_1()
            .id("chat-context")
            .overflow_y_scroll()
            .p(px(17.))
            .pb(px(48.))
            .text_size(px(12.))
            .line_height(px(19.))
            .child(section("当前范围"))
            .child(
                row()
                    .flex_none()
                    .px(px(3.))
                    .py(px(7.))
                    .gap(px(7.))
                    .child(icons::icon_at(Icon::Folder, colors().muted, 14.))
                    .child(
                        caption(desk.scope_label())
                            .flex_1()
                            .text_color(rgb(colors().subtle)),
                    ),
            )
            .child(pane::rule());
        if !local_note {
            rail = rail.child(self.turn_preview(cx)).child(pane::rule());
        }
        rail = rail.child(section(if self.chat_share.is_some() {
            "当前工作 · 已附上"
        } else {
            "当前工作 · 可引用"
        }));
        if let Some(r) = self.selected() {
            let (status, ink) = inspect::status(r);
            let item = &r.item;
            #[cfg(all(feature = "team", target_os = "linux"))]
            if team::can_background(r, self) {
                let id = item.id;
                rail = rail
                    .child(
                        control("chat-independent-job")
                            .child(icon(Icon::Clock, colors().accent))
                            .child("另开后台运行")
                            .on_click(cx.listener(move |app, _, w, cx| {
                                if app.shown.focus == Some(id) && app.page == Page::Chat {
                                    app.dismiss_chat_controls(w, cx);
                                    app.request_background(vec![id], w, cx);
                                }
                            })),
                    )
                    .child(caption("单独核对，不附会话与输入框草稿。").line_height(px(19.)));
            }
            rail = rail.child(self.chat_work(r, cx)).child(
                row()
                    .flex_none()
                    .child(caption(status).text_color(rgb(ink)))
                    .child(caption(format!(
                        "前置 {}   ·   后续 {}",
                        r.requires.len(),
                        r.dependents.len()
                    ))),
            );
            if item.block.is_none() {
                rail = rail.child(caption("未安排时段"));
            }
            for block in item.blocks() {
                rail = rail.child(
                    row()
                        .flex_none()
                        .child(icon(Icon::Clock, colors().muted))
                        .child(
                            caption(format!(
                                "{}    {}",
                                block.start.with_timezone(&desk.zone).format("%m/%d"),
                                agenda::time_label(desk, block)
                            ))
                            .flex_1(),
                        ),
                );
            }
            if let Some(day) = item.due {
                rail = rail.child(caption(format!("{day} 截止")).text_color(rgb(colors().amber)));
            }
            rail = rail.child(
                row()
                    .flex_none()
                    .child(
                        control("chat-why")
                            .child("查看前置")
                            .text_color(rgb(colors().info))
                            .on_click(cx.listener(|app, _, w, cx| {
                                app.dismiss_chat_controls(w, cx);
                                app.submit(Source::Button(DeskAction::Why), w, cx)
                            })),
                    )
                    .child(
                        control("chat-graph")
                            .child(icon(Icon::Graph, colors().info))
                            .child("关系图")
                            .on_click(
                                cx.listener(|app, _, w, cx| app.set_mode(Mode::Graph, w, cx)),
                            ),
                    ),
            );
        } else {
            rail = rail.child(caption("尚未选择工作")).child(
                control("chat-select")
                    .child("日程 · 工作项")
                    .on_click(cx.listener(|app, _, w, cx| app.set_mode(Mode::Items, w, cx))),
            );
        }
        rail = rail.child(pane::rule()).child(section("共享计划"));
        if let Some(p) = &desk.plan {
            let n = p.rows.iter().filter(|r| r.selected).count();
            let (symbol, tint) = match p.status {
                PlanStatus::Draft => (Icon::Edit, colors().info),
                PlanStatus::Applied => (Icon::Check, colors().positive),
                PlanStatus::Undone => (Icon::Undo, colors().muted),
            };
            rail = rail
                .child(
                    row()
                        .flex_none()
                        .child(
                            caption(match (p.status, desk.pending_redo()) {
                                (PlanStatus::Draft, Some(true)) => "待重做",
                                (PlanStatus::Draft, Some(false)) => "待撤销",
                                _ => plan_status(p.status, desk.confirm),
                            })
                            .text_color(rgb(if desk.confirm {
                                colors().amber
                            } else {
                                tint
                            })),
                        )
                        .child(caption(format!("涉及 {n} / {} 项", p.rows.len()))),
                )
                .child(caption(plan_source(&p.source)).truncate());
            for r in p.rows.iter().filter(|r| r.selected).take(3) {
                rail = rail.child(row().flex_none().child(icon(symbol, tint)).child(
                    div().flex_1().truncate().child(match &r.edit {
                        Edit::Due {
                            date: Some(day), ..
                        } => format!("{day} · {}", r.title),
                        _ => r.title.clone(),
                    }),
                ));
            }
            if !p.conflicts.is_empty() {
                rail = rail.child(caption(format!("{} 处并行安排", p.conflicts.len())));
            }
            rail = rail.child(
                open_page(
                    "chat-current-plan",
                    "查看计划",
                    Icon::Plan,
                    Page::Review,
                    cx,
                )
                .justify_start()
                .px_0()
                .text_color(rgb(colors().info)),
            );
        } else if !desk.drafting() && self.has_pending_plan() {
            rail = rail.child(
                open_page(
                    "chat-review-directory",
                    "查看待审阅的计划",
                    Icon::Plan,
                    Page::Review,
                    cx,
                )
                .justify_start()
                .px_0()
                .text_color(rgb(colors().info)),
            );
        } else {
            rail = rail.child(caption(if desk.drafting() {
                "正在草拟，下一次编辑会生成新计划。"
            } else if desk.can_draft() {
                "可以先起草，再逐项审阅与采纳。"
            } else {
                "还没有选定计划。"
            }));
        }
        if desk.plan.is_none() && desk.can_draft() && !desk.drafting() {
            rail = rail.child(
                outline("start-plan")
                    .child(icon(Icon::Plus, colors().info))
                    .child("开始草拟共享计划")
                    .on_click(cx.listener(|app, _, w, cx| {
                        app.dismiss_chat_controls(w, cx);
                        app.submit(Source::Button(DeskAction::NewPlan), w, cx)
                    })),
            );
        }
        if desk.agent_name() != "local"
            && !self.sending
            && let Some((label, _)) = desk.active_model()
        {
            rail = rail.child(rule()).child(
                control("context-model")
                    .px_0()
                    .justify_start()
                    .child(icon(Icon::Model, colors().muted))
                    .child(caption(picker::display_name(label)).min_w_0().truncate())
                    .child(icon(Icon::Down, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| app.open_model_picker(w, cx))),
            );
        }
        if local_note {
            rail = rail.child(pane::rule()).child(self.turn_preview(cx));
        }
        pane::frame(Role::Inspect, width)
            .child(pane::header("会话上下文").child(self.add_material_button(
                "context-materials",
                !floating,
                cx,
            )))
            .child(rail)
            .child(
                pane::footer()
                    .justify_end()
                    .child(self.context_toggle(true, cx)),
            )
    }

    fn context_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle(
            "chat-context-toggle",
            Role::Inspect,
            open,
            if open {
                "收起会话上下文"
            } else {
                "展开会话上下文"
            },
        )
        .on_click(cx.listener(|app, _, w, cx| app.toggle_chat_panel(false, w, cx)))
    }

    fn chat_review(&self, cx: &mut Context<Self>) -> Option<Div> {
        let desk = &self.shown;
        if desk.drafting()
            && !desk.confirm
            && !self.sending
            && self.input.read(cx).value().is_empty()
        {
            let work = desk.focus_title();
            let mut draft = row().flex_none().gap_1().child(
                caption(format!("起草计划 · {}", work.unwrap_or("未选择工作")))
                    .min_w_0()
                    .truncate()
                    .flex_1(),
            );
            for &(label, cmd) in if work.is_some() {
                &[("改标题", "/edit "), ("排期", "/time ")][..]
            } else {
                &[("选择工作", "/focus ")][..]
            } {
                draft = draft.child(
                    control(label)
                        .text_color(rgb(colors().info))
                        .child(label)
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.shown.drafting() && app.input.read(cx).value().is_empty() {
                                app.complete(cmd, w, cx);
                            }
                        })),
                );
            }
            if desk.plan.is_some() {
                draft = draft.child(open_page(
                    "draft-review",
                    "审阅",
                    Icon::Plan,
                    Page::Review,
                    cx,
                ));
            }
            return Some(
                draft.child(
                    control("leave-draft")
                        .child("结束起草")
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(
                                "保留已起草的改动，恢复直接编辑",
                            )
                            .build(w, cx)
                        })
                        .on_click(cx.listener(|app, _, w, cx| {
                            if app.shown.drafting()
                                && !app.shown.confirm
                                && app.input.read(cx).value().is_empty()
                            {
                                app.submit(Source::Button(DeskAction::Cancel), w, cx);
                            }
                        })),
                ),
            );
        }
        let plan = self.shown.plan.as_ref().filter(|_| self.shown.confirm)?;
        let selected = plan.rows.iter().filter(|r| r.selected).count();
        let mut summary = format!(
            "{} · 已选 {selected} 项",
            plans::review_labels(&self.shown).0
        );
        if !plan.conflicts.is_empty() {
            summary.push_str(&format!(" · {} 处并行", plan.conflicts.len()));
        }
        // Keep conversation and review linked to the very same decision.
        Some(
            row()
                .flex_none()
                .flex_wrap()
                .py_1()
                .child(icon(Icon::Plan, colors().info))
                .child(summary)
                .child(div().flex_1())
                .child(
                    open_page(
                        "chat-review-plan",
                        "在工作台核对",
                        Icon::Right,
                        Page::Review,
                        cx,
                    )
                    .text_color(rgb(colors().info)),
                ),
        )
    }

    fn tool_activity(&self, i: usize, index: usize, tool: &Tool, cx: &mut Context<Self>) -> Div {
        let (label, color, symbol) = tool_status(&tool.name, &tool.status);
        let key = (self.shown.conversation_id(), i, tool.id.clone());
        let open = self.chat_details
            || (self.chat_options.expand_tools ^ self.tool_overrides.contains(&key));
        let has_details = !tool.detail.is_empty();
        let (name, summary) = if self.chat_details {
            (tool.name.as_str(), String::new())
        } else {
            approval::tool_line(&tool.name, &tool.detail)
        };
        let mut header = control(format!("tool-row-{i}-{index}"))
            .h(px(35.))
            .px_2()
            .gap_2()
            .justify_start()
            .child(icon(symbol, color))
            .child(
                caption(name)
                    .min_w_0()
                    .flex_shrink(1.)
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(colors().subtle)),
            )
            .child(caption(summary).flex_1().min_w_0().truncate())
            .child(chip(label, rgb(color)));
        if !self.chat_details && has_details {
            header = header
                .child(icon(
                    if open { Icon::Down } else { Icon::Right },
                    colors().muted,
                ))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.shown.conversation_id() == key.0 {
                        if !app.tool_overrides.remove(&key) {
                            app.tool_overrides.insert(key.clone());
                        }
                        cx.notify();
                    }
                }));
        } else {
            header = header.cursor_default();
        }
        let mut section = column()
            .flex_none()
            .bg(rgb(colors().panel))
            .rounded_lg()
            .px_1()
            .child(header);
        if open && has_details {
            section = section.child(
                div()
                    .id(format!("tool-output-{i}-{index}"))
                    .overflow_scroll()
                    .max_h(px(196.))
                    .px_2()
                    .pb_2()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .font_family("Maple Mono NF CN")
                    .child(tool.detail.clone()),
            );
        }
        section
    }

    fn chat_message(&self, i: usize, message: &Message, live: bool, cx: &mut Context<Self>) -> Div {
        let user = message.user;
        let actor = message.actor.as_deref();
        let who = if user {
            self.shown.user_name()
        } else {
            actor.map_or("工作台", agent_label)
        };
        let body = if self.chat_details {
            &message.text
        } else if user {
            request_text(&message.text)
        } else {
            reply_text(actor, &message.text)
        };
        // A refused write has a definitive decision even if the outer
        // command was interrupted. Never extrapolate it to other actions.
        let text = if !self.chat_details
            && !user
            && !live
            && body == "本轮未完成 · 已拒绝写入"
            && message
                .tools
                .iter()
                .any(|tool| tool.name == "mcbtodo · 变更确认" && tool.status == "denied")
        {
            "已拒绝这次写入，相应的变更未提交。".to_owned()
        } else if !self.chat_details
            && message.plan.is_some()
            && actor.is_some()
            && let Some(diff) = body.strip_prefix("共享草稿 · 尚未提交\n")
        {
            format!("起草时的建议\n{diff}")
        } else {
            body.to_owned()
        };
        let mut copy = (!text.is_empty() && !live).then(|| {
            let content = body.to_owned();
            control(("copy", i))
                .h(px(25.))
                .px_1()
                .invisible()
                .group_hover("chat-message", |s| s.visible())
                .child(icon(Icon::Duplicate, colors().muted))
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("复制原文").build(w, cx)
                })
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(content.clone()))
                })
        });
        let rich = !user && !self.chat_details && actor.is_some() && message.plan.is_none();
        let content = if rich {
            rich_text::render(("reply-body", i), &text).into_any_element()
        } else {
            div()
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(26.6))
                .child(text)
                .into_any_element()
        };
        let ink = if user {
            colors().subtle
        } else {
            colors().accent
        };
        let mut head = row()
            .min_w_0()
            .gap_1p5()
            .child(icon(
                if user || actor.is_none() {
                    Icon::Chat
                } else {
                    Icon::Model
                },
                ink,
            ))
            .child(
                caption(who)
                    .text_color(rgb(colors().text))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate(),
            );
        if !user && let Some(model) = &message.model {
            head = head.child(
                caption(picker::display_name(model).to_owned())
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.)),
            );
        }
        if let Some(id) = message.plan
            && let Some(p) = self.shown.plans.iter().find(|p| p.id == id)
        {
            head = head.child(caption(plan_status(p.status, false)));
        }
        if user && Desk::shares_focus(&message.text) {
            head = head.child(caption("已附工作与日期"));
        }
        if live {
            head = head.child(caption("正在回复…"));
        }
        let mut block = column().flex_none().gap(px(10.));
        if user {
            block = block
                .max_w(gpui_kit::relative(0.88))
                .bg(rgb(colors().hover))
                .px(px(15.))
                .py(px(12.))
                .rounded(px(12.))
                .rounded_br(px(3.));
            // Keep sender details for explicit disclosures and raw history.
            if self.chat_details
                || message.plan.is_some()
                || Desk::shares_focus(&message.text)
                || live
            {
                block = block.child(head);
            }
        } else {
            block = block
                .group("chat-message")
                .w_full()
                .child(head.child(div().flex_1()).children(copy.take()));
        }
        for (index, tool) in message.tools.iter().enumerate() {
            block = block.child(self.tool_activity(i, index, tool, cx));
        }
        if !body.is_empty() {
            block = block.child(
                div()
                    .id(format!("bubble-{}-{i}", self.shown.conversation_id()))
                    .min_w_0()
                    .child(content),
            );
        }
        // An older reply may belong to another draft. Reopen by its durable
        // identity, never by the current sidebar selection or by parsing prose.
        if !live
            && !user
            && !self.sending
            && !self.shown.confirm
            && let Some(id) = message.plan
        {
            let scope = self.shown.scope;
            block = block.child(
                row().child(
                    control(("reply-plan", i))
                        .h(px(36.))
                        .px_0()
                        .text_color(rgb(colors().info))
                        .child("查看计划差异")
                        .child(icon(Icon::Right, colors().info))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.page == Page::Chat && app.shown.scope == scope {
                                app.open_plan(id, w, cx);
                            }
                        })),
                ),
            );
        }
        if user {
            row()
                .flex_none()
                .group("chat-message")
                .w_full()
                .justify_end()
                .gap(px(4.))
                .children(copy)
                .child(block)
        } else {
            block
        }
    }

    fn chat_thread(&self, compact: bool, short: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let desk = &self.shown;
        // The composer, approval panel and streamed Markdown all change height.
        // Follow the new layout until the reader explicitly scrolls away.
        if self.follow_latest && (!desk.messages.is_empty() || self.live.is_some()) {
            self.history.scroll_to_bottom();
        }
        let mut thread = column()
            .id("history")
            .overflow_y_scroll()
            .track_scroll(&self.history)
            .on_scroll(cx.listener(|_, _, window, cx| {
                // Read after GPUI has applied the wheel delta, including trackpad steps.
                cx.defer_in(window, |app, _, cx| {
                    let at_end = app.history.max_offset().y + app.history.offset().y <= px(1.);
                    if app.follow_latest != at_end {
                        app.follow_latest = at_end;
                        app.unread_reply &= !at_end;
                        cx.notify();
                    }
                });
            }))
            .flex_1()
            .gap(px(if short { 12. } else { 20. }))
            .pt(px(if short { 10. } else { 24. }))
            .pb(px(if short { 8. } else { 20. }))
            .child(
                row()
                    .flex_none()
                    .gap(px(8.))
                    .child(
                        row()
                            .min_w_0()
                            .h(px(23.))
                            .gap(px(5.))
                            .px(px(7.))
                            .bg(rgb(colors().hover))
                            .rounded(px(5.))
                            .child(icon(Icon::Folder, colors().muted))
                            .child(
                                caption(desk.scope_label())
                                    .truncate()
                                    .min_w_0()
                                    .text_size(px(11.))
                                    .text_color(rgb(colors().subtle)),
                            ),
                    )
                    .child(
                        caption(agent_label(desk.agent_name()))
                            .flex_none()
                            .text_size(px(11.)),
                    ),
            );
        if desk.messages.is_empty() && !desk.confirm && !self.sending && self.model_picker.is_none()
        {
            let local = desk.agent_name() == "local";
            let attached = self.chat_share.is_some() && !self.attachment_is_stale();
            let mut empty = column()
                .flex_none()
                .items_start()
                .py(px(if short { 8. } else { 55. }))
                .child(
                    row()
                        .size(px(23.))
                        .rounded(px(7.))
                        .justify_center()
                        .bg(rgb(colors().ink))
                        .mb(px(17.))
                        .child(icon(
                            if local { Icon::Book } else { Icon::Model },
                            colors().inverse,
                        )),
                )
                .child(
                    title(if desk.drafting() {
                        "想调整哪些工作？".to_owned()
                    } else if local {
                        "想记录什么？".to_owned()
                    } else {
                        format!("向 {} 提问", agent_label(desk.agent_name()))
                    })
                    .max_w(gpui_kit::relative(0.98))
                    .text_size(px(if compact { 20. } else { 23. }))
                    .line_height(px(32.)),
                )
                .child(
                    caption(if desk.drafting() {
                        "改标题、排期和截止日期会加入共享计划。新建和完成工作直接生效。"
                    } else if local {
                        "记录只保存在本机。"
                    } else if let Some(reason) = desk.agent_access().blocked(false) {
                        reason
                    } else if attached {
                        "请核对要附上的工作和日期，点 × 可移除。"
                    } else if !desk.agent_access().focus {
                        "此范围的工作附件已关闭。"
                    } else if self.selected().is_some() && self.input.read(cx).value().is_empty() {
                        "选择一个示例会附上当前工作，核对后再发送。"
                    } else if self.selected().is_some() {
                        "需要调整当前工作时，点「附上工作」。"
                    } else {
                        "直接输入问题，或在工作台选一项工作再回来。"
                    })
                    .mt(px(9.))
                    .text_size(px(13.))
                    .line_height(px(24.))
                    .text_color(rgb(colors().subtle)),
                );
            if local && !desk.drafting() {
                let mut choices = column().items_start().gap(px(6.)).mt(px(18.));
                for (label, cmd, glyph) in [
                    ("当日安排", DeskAction::Today, Icon::Calendar),
                    ("下一步", DeskAction::Next, Icon::List),
                    ("范围说明", DeskAction::Notes, Icon::Scope),
                ] {
                    choices = choices.child(
                        outline(label)
                            .h(px(33.))
                            .text_size(px(12.))
                            .child(icon(glyph, colors().muted))
                            .child(label)
                            .on_click(cx.listener(move |app, _, w, cx| {
                                app.submit(Source::Button(cmd.clone()), w, cx)
                            })),
                    );
                }
                empty = empty
                    .child(choices)
                    .children(cfg!(target_os = "linux").then(|| {
                        outline("connect-agent")
                            .h(px(33.))
                            .mt(px(6.))
                            .text_size(px(12.))
                            .child(icon(Icon::Settings, colors().muted))
                            .child(if desk.can_select_project_agent() {
                                "选择本机项目与 Agent"
                            } else {
                                "选择或连接 Agent"
                            })
                            .on_click(cx.listener(|app, _, w, cx| {
                                #[cfg(target_os = "linux")]
                                if app.shown.can_select_project_agent() {
                                    app.open_active_project(w, cx);
                                    return;
                                }
                                app.choose_programs(w, cx);
                            }))
                    }));
            } else if !local
                && desk.agent_access().send
                && self.input.read(cx).value().is_empty()
                && !self.attachment_is_stale()
            {
                empty = empty.child(self.examples(cx));
            }
            thread = thread.child(empty);
        }
        let mut history = desk.messages.iter().enumerate().peekable();
        while let Some((i, message)) = history.next() {
            if !self.chat_details
                && let Some((_, reply)) = history.peek()
                && message.user
                && !message.text.trim_start().starts_with('/')
                && reply.is_note_receipt()
            {
                thread = thread.child(self.chat_message(i, message, false, cx));
                history.next();
                continue;
            }
            if !self.chat_details
                && message.user
                && let Some((_, reply)) = history.peek()
                && !reply.user
                && reply.actor.is_none()
                && reply.plan.is_none()
                && reply.tools.is_empty()
                && let Some(label) = navigation(&message.text, &reply.text)
            {
                let work = message.text.trim_start().starts_with("/focus ");
                let action = if work { "已选工作" } else { "已切换至" };
                thread = thread.child(
                    row()
                        .flex_none()
                        .self_center()
                        .px_4()
                        .py_1()
                        .child(icon(
                            if work { Icon::Check } else { Icon::Chat },
                            colors().muted,
                        ))
                        .child(caption(format!("{action} · {label}")).truncate()),
                );
                history.next();
                continue;
            }
            thread = thread.child(self.chat_message(i, message, false, cx));
        }
        if let Some(live) = &self.live {
            let prompt = Message {
                user: true,
                text: live.prompt.clone(),
                model: None,
                actor: None,
                plan: None,
                tools: vec![],
            };
            thread = thread.child(self.chat_message(desk.messages.len(), &prompt, true, cx));
            if let Some(part) = &live.message {
                thread = thread.child(self.chat_message(desk.messages.len() + 1, part, true, cx));
            }
        } else if self.sending {
            thread = thread.child(caption("处理中…").text_color(rgb(colors().info)));
        }
        thread
    }

    pub(super) fn complete(&mut self, command: &str, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        // Completing changes the draft, never submits it.
        self.input.update(cx, |s, cx| {
            s.replace_all(command, w, cx);
            s.set_cursor_position(end_of_input(command), w, cx);
            s.focus(w, cx);
        });
    }

    fn chat_suggestions(
        &self,
        line: &str,
        short: bool,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let mut list = column()
            .flex_none()
            .id("shell-suggestions")
            .max_h(px(if short { 80. } else { 154. }))
            .overflow_y_scroll()
            .rounded_md()
            .bg(rgb(colors().panel))
            .p_1();
        let mut candidates = completions(line).peekable();
        candidates.peek()?;
        for (i, (command, label)) in candidates.enumerate() {
            let mut choice = control(label)
                .justify_start()
                .h(px(35.))
                .child(
                    mono(command.trim_end())
                        .text_color(rgb(colors().info))
                        .w(px(110.)),
                )
                .child(caption(label).flex_1().truncate())
                .on_click(cx.listener(move |app, _, w, cx| app.complete(command, w, cx)));
            if i == 0 {
                choice = choice
                    .bg(rgb(colors().select))
                    .child(mono("Tab").text_color(rgb(colors().info)));
            }
            list = list.child(choice);
        }
        Some(list)
    }

    pub(super) fn sync_chat_options(&mut self, cx: &mut Context<Self>) {
        let options = self.preference_layers.sync(&self.shown);
        if options.ctrl_enter != self.chat_options.ctrl_enter {
            self.input
                .update(cx, |s, cx| s.set_submit_on_enter(!options.ctrl_enter, cx));
        }
        if options.show_context != self.chat_options.show_context {
            self.chat_panels.context = options.show_context;
        }
        if options.expand_tools != self.chat_options.expand_tools {
            self.tool_overrides.clear();
        }
        self.chat_options = options;
    }

    pub(super) fn dialogue(
        &self,
        viewport: f32,
        height: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let desk = &self.shown;
        let width = self.chat_width(viewport);
        let list = self.session_width(viewport);
        let picker = self.chat_panel(true, viewport);
        let right = self.chat_panel(false, viewport);
        let drawer = viewport <= FLOATING_CONTEXT_MAX;
        let context = context_width(viewport, width);
        let center = width - list - if right && !drawer { context } else { 0. };
        let compact = center < 600.;
        let short = height < 610.;
        let sessions = desk.conversations();
        let mut body = row()
            .relative()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .flex_1()
            .overflow_hidden();
        let name = sessions.first().map_or("新会话", |t| t.title.as_str());
        let mut head = pane::bar().gap(px(if compact { 4. } else { 8. }));
        if list > 0. {
            body = body.child(self.session_list(Some(list), cx));
        } else if !picker && !self.sending && self.chat_rename.is_none() {
            head = head.child(Self::new_chat_button("chat-inline-new", 16., cx));
        }
        head = head.child(self.conversation_title(name, cx));
        if self.chat_rename.is_none() && !desk.messages.is_empty() {
            let details = self.chat_details;
            let mut toggle = control("chat-transcript")
                .child(icon(
                    Icon::History,
                    if details {
                        colors().info
                    } else {
                        colors().muted
                    },
                ))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(if details {
                        "收起命令与回执"
                    } else {
                        "查看原始命令与回执"
                    })
                    .build(w, cx)
                })
                .on_click(cx.listener(|app, _, _, cx| {
                    app.chat_details = !app.chat_details;
                    cx.notify();
                }));
            if !compact {
                toggle = toggle.child(if details {
                    "收起原始记录"
                } else {
                    "原始记录"
                });
            }
            head = head.child(toggle);
        }
        // Keep this control at the right edge when the transcript toggle appears.
        if cfg!(target_os = "linux")
            && self.chat_rename.is_none()
            && self.shown.agent_project().is_none()
        {
            head = head.child(self.vault_menu(compact, cx));
        }
        // The transcript and composer share the prototype's 6% gutters and
        // centred measure. Narrow screens need space for the complete toolbar.
        let measure = if compact {
            (center - 20.).max(1.)
        } else {
            (center * 0.88).min(790.)
        };
        let mut page = column()
            .flex_1()
            .w(px(measure))
            .pb(px(if self.live.is_some() || short {
                10.
            } else {
                20.
            }))
            .gap(px(8.));
        let line = self.input.read(cx).value();
        let mut thread = column()
            .relative()
            .flex_1()
            .min_h_0()
            .child(self.chat_thread(compact, short, cx));
        if !self.follow_latest && self.history.max_offset().y + self.history.offset().y > px(16.) {
            thread = thread.child(
                control("latest-message")
                    .absolute()
                    .bottom(px(6.))
                    .self_center()
                    .rounded_full()
                    .shadow(crate::components::paper_shadow())
                    .border_1()
                    .border_color(rgb(colors().border))
                    .bg(rgb(colors().panel))
                    .child(icon(Icon::Down, colors().info))
                    .child(if self.unread_reply {
                        "有新内容 · 回到最新"
                    } else {
                        "回到最新"
                    })
                    .on_click(cx.listener(|app, _, _, cx| {
                        app.follow_latest = true;
                        app.unread_reply = false;
                        cx.notify();
                    })),
            );
        }
        let permissions = self.vault_receipt(height, cx);
        let hide_composer = self.checking_vault_permission() || short && permissions.is_some();
        if permissions.is_some() && desk.messages.is_empty() {
            thread = column().flex_1();
        }
        page = page
            .children(permissions)
            .child(thread)
            .children(self.turn_receipt(cx));
        if let Some(review) = self.chat_review(cx) {
            page = page.child(review);
        }
        if let Some(error) = self.feedback() {
            page = page.child(error);
        }
        if !hide_composer
            && !picker
            && self.model_picker.is_none()
            && self.input.focus_handle(cx).is_focused(w)
            && !self.sending
            && let Some(suggestions) = self.chat_suggestions(&line, short, cx)
        {
            page = page.child(suggestions);
        }
        if !hide_composer {
            page = page.child(self.composer(compact, short, height, w, cx));
        }
        if (hide_composer || self.live.is_some()) && (list == 0. || !right) {
            page = page.child(
                row()
                    .flex_none()
                    .when(list == 0., |bar| bar.child(self.session_toggle(false, cx)))
                    .child(div().flex_1())
                    .when(!right, |bar| bar.child(self.context_toggle(false, cx))),
            );
        }
        if let Some(warning) = desk.conversation_warning() {
            let warning = if desk.agent_name() == "local"
                && !line.trim().is_empty()
                && !line.trim_start().starts_with('/')
            {
                "本机记录未保存。请复制输入框中的原文，再关闭窗口。"
            } else {
                warning
            };
            page = page.child(caption(warning).text_color(rgb(colors().amber)).flex_none());
        }
        body = body.child(
            column()
                .flex_1()
                .child(head)
                .child(column().items_center().flex_1().child(page)),
        );
        if right && !drawer {
            body = body.child(self.chat_context(context, false, cx));
        }
        if drawer && right {
            let overlay = row()
                .absolute()
                .inset_0()
                .items_stretch()
                .occlude()
                .bg(gpui_kit::rgba(colors().scrim))
                .child(
                    div()
                        .id("chat-dismiss-drawer")
                        .absolute()
                        .inset_0()
                        .on_click(
                            cx.listener(move |app, _, w, cx| app.toggle_chat_panel(false, w, cx)),
                        ),
                );
            let overlay = overlay.justify_end().child(
                self.chat_context(context, true, cx)
                    .occlude()
                    .shadow(flyout_shadow()),
            );
            body = body.child(overlay);
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{completions, plan_source, reply_text, request_text, tool_status};

    #[test]
    fn only_dock_sessions_when_the_editor_and_existing_context_fit() {
        assert!(!super::list_fits(639., 0.));
        assert!(super::list_fits(640., 0.));
        assert!(!super::list_fits(885., 246.));
        assert!(super::list_fits(886., 246.));
        for viewport in [1360., 1440.] {
            let paper = viewport - crate::components::rail_width(viewport, false) - 9.;
            let context = super::context_width(viewport, paper);
            assert!(super::list_fits(paper, context));
            assert!(paper - context - super::pane::list_width(viewport) >= 600.);
        }
    }

    #[test]
    fn narrow_chat_context_covers_only_the_paper_and_matches_the_docked_inspector() {
        use super::context_width;
        assert_eq!(context_width(480., 421.), 421.);
        assert_eq!(context_width(620., 561.), 561.);
        assert_eq!(context_width(850., 791.), 330.);
        assert_eq!(context_width(1051., 841.), 246.);
        assert_eq!(context_width(1350., 1117.), 278.);
    }

    #[test]
    fn session_picker_tracks_identity_across_duplicate_titles_and_reordering() {
        use super::{Conversation, Id, session_index};
        let session = |id| Conversation {
            id: Id::from_u128(id),
            title: "同名".into(),
            count: 1,
            updated: 0,
        };
        let mut items = vec![session(1), session(2)];
        assert_eq!(session_index(&items, None), Some(0));
        let selected = Some(items[1].id);
        assert_eq!(session_index(&items, selected), Some(1));
        items.reverse();
        assert_eq!(session_index(&items, selected), Some(0));
        items.remove(0);
        assert_eq!(session_index(&items, selected), None);
        assert_eq!(session_index(&[], None), None);
    }

    #[test]
    fn opening_the_session_picker_keeps_the_context_docked() {
        let mut panes = super::ChatPanels::with_context(true);
        assert!(!panes.visible(true, 1300.));
        for width in [900., 1300.] {
            panes.toggle(true, width);
            assert!(panes.visible(true, width) && panes.visible(false, width));
            panes.toggle(true, width);
            assert!(!panes.visible(true, width) && panes.visible(false, width));
        }
    }

    #[test]
    fn temporary_drawer_never_changes_the_regular_layout() {
        let mut panes = super::ChatPanels::default();
        panes.toggle(false, 500.);
        assert!(panes.visible(false, 500.));
        panes.toggle(true, 500.);
        assert!(panes.visible(true, 500.));
        assert!(!panes.visible(false, 500.));
        panes.toggle(true, 500.);
        assert!(!panes.visible(true, 500.));
        assert!(!panes.visible(true, 1300.));
        assert!(!panes.visible(false, 1300.));
    }

    #[test]
    fn tools_keep_failed_and_unknown_results_distinct_from_success() {
        assert_eq!(tool_status("generic", "completed").0, "已完成");
        for shell in ["shell", "commandExecution", "mcbtodo · 原生 CLI"] {
            assert_eq!(tool_status(shell, "completed").0, "命令结束");
            assert_eq!(tool_status(shell, "failed").0, "失败");
        }
        assert_eq!(tool_status("mcbtodo · 写入回执", "completed").0, "已提交");
        assert_eq!(tool_status("mcbtodo · 预览", "completed").0, "未提交");
        assert_eq!(tool_status("generic", "failed").0, "失败");
        assert_eq!(tool_status("generic", "running").0, "运行中");
        assert_eq!(tool_status("generic", "pending").0, "待审批");
        assert_eq!(tool_status("generic", "cancelled").0, "已停止");
        assert_eq!(tool_status("generic", "denied").0, "已拒绝");
        assert_eq!(tool_status("shell", "unknown").0, "无退出状态");
        assert_eq!(tool_status("mcbtodo · 变更确认", "denied").0, "已拒绝写入");
        assert_eq!(tool_status("mcbtodo · 变更确认", "unknown").0, "未收到结果");
        assert_eq!(tool_status("generic", "incomplete").0, "未知");
        assert_eq!(reply_text(Some("a"), "a · b · c"), "b · c");
        assert_eq!(reply_text(Some("b"), "a · b"), "a · b");
        assert_eq!(reply_text(None, "a · b"), "a · b");
    }

    #[test]
    fn transcript_keeps_literal_questions_distinct_from_actions() {
        assert_eq!(request_text("/ask /today"), "/today");
        assert_eq!(request_text("/ask --focus /done"), "/done");
        assert_eq!(request_text("/today"), "查看当日安排");
        let id = super::Id::new_v4();
        let status = format!("当前工作 周会 · {id}");
        assert_eq!(
            super::navigation(&format!("/focus {id}"), &status),
            Some("周会")
        );
        assert_eq!(
            super::navigation(&format!("/ask /focus {id}"), &status),
            None
        );
        assert_eq!(
            super::navigation("/agent codex", "已选择 codex · 主体 owner。"),
            Some("Codex")
        );
        assert_eq!(plan_source("agent:opencode"), "来自 OpenCode");
        assert_eq!(plan_source("agent:codex"), "来自 Codex");
        assert_eq!(plan_source("团队计划"), "团队计划");
    }

    #[test]
    fn shell_completions_never_replace_user_arguments() {
        let first = |text: &str| completions(text).next().map(|(cmd, _)| cmd);
        assert_eq!(
            first("  /ag"),
            cfg!(target_os = "linux").then_some("/agent ")
        );
        assert_eq!(first("/"), Some("/today"));
        assert_eq!(first("/ask"), cfg!(target_os = "linux").then_some("/ask "));
        assert_eq!(first("/chat-n"), Some("/chat-new "));
        assert_eq!(first("/sw"), Some("/switch "));
        assert_eq!(first("/switch 3"), None);
        assert_eq!(first("/today"), None);
        for text in [
            "",
            "今天",
            "draft /ask",
            "/ask --focus 编辑",
            "/time ",
            "/add\t会议",
        ] {
            assert_eq!(first(text), None);
        }
    }
}
