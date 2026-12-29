//! Each Scope owns several device-local conversations. The
//! shared Desk handles authorization, agent disclosure, and plan decisions.
use super::*;
use chrome::{control, outline};
use gpui_kit::{
    ClipboardItem,
    component::input::{IndentInline, Textarea},
};
use gpui_kit::{Focusable as _, prelude::FluentBuilder as _};
pub(super) use pane::rule;

use mcbtodo_client::desk::Conversation;
pub(super) mod answers;
mod approval;
mod archive;
#[cfg(mcb_chat_history)]
mod earlier;
mod feedback;
mod handoff;
mod motion;
mod peers;
#[cfg(mcb_chat_history)]
mod usage;
use crate::components::pane::{self, Role};
use feedback::Line as FeedbackLine;
pub(super) mod composer;
mod picker;
mod recap;
use crate::reading as rich_text;
mod transcript;
#[cfg(all(mcb_chat_history, target_os = "linux"))]
pub(super) use transcript::Anchor;
pub(super) use transcript::NoteFigure;
mod turn;
mod vault;
mod workspace;
#[cfg(mcb_chat_history)]
pub(in crate::desk) use composer::LiveInput;
pub(in crate::desk::ui) use composer::agent_label;
use composer::prompt_text;
pub(in crate::desk) use picker::ModelPicker;

impl Workbench {
    pub(in crate::desk) fn aside_body(id: Id, text: &str) -> impl IntoElement + use<> {
        rich_text::render(format!("aside-answer-{id}"), text)
    }
}

const FLOATING_CONTEXT_MAX: f32 = 850.;

// A reply temporarily reserves plain Enter for the next draft, including
// when the user changes the effective send preference during streaming.
fn submit_on_enter(ctrl_enter: bool, replying: bool) -> bool {
    !ctrl_enter && !replying
}

fn context_width(viewport: f32, paper: f32) -> f32 {
    if viewport <= crate::components::SMALL_WINDOW {
        paper
    } else if viewport <= FLOATING_CONTEXT_MAX {
        paper.min(330.)
    } else {
        crate::components::detail_width(viewport)
    }
}

fn reading_width(center: f32) -> f32 {
    if center < 600. {
        (center - 20.).max(1.)
    } else {
        (center * 0.88).min(790.)
    }
}

const NEW_REPLY: &str = "有新内容 · 回到最新";
const LATEST: &str = "回到最新";

fn latest_in_dock(center: f32, unread: bool) -> Option<(f32, &'static str)> {
    // Leave room on either side for both leading pane toggles.
    let available = center
        - if cfg!(target_os = "android") {
            216.
        } else {
            168.
        };
    if unread && available >= 148. {
        Some((148., NEW_REPLY))
    } else {
        (available >= 92.).then_some((92., if unread { "有新内容" } else { LATEST }))
    }
}

// A narrow paper uses the same list in a keyboard picker. Opening that
// picker must never change the user's docked layout or its scroll position.
fn list_fits(paper: f32, context: f32) -> bool {
    paper - context >= pane::LIST_SPLIT
}

#[derive(Default)]
pub(in crate::desk) struct ChatPanels {
    question: Option<answers::Running>,
    search: Option<Entity<InputState>>,
    jump: Option<archive::Jump>,
    session_cursor: Option<Id>,
    session_scroll: UniformListScrollHandle,
    dock_scroll: UniformListScrollHandle,
    list_hidden: bool,
    context: pane::Inspector,
    drawer: Option<bool>,
    permission: Option<vault::Panel>,
    expanded_write: Option<u64>,
    workspace: workspace::Workspace,
    feedback: feedback::Feedback,
    motion: motion::Motion,
    peer_excerpt: Option<crate::desk::session::watch::Ticket>,
    handoff: Option<handoff::Preview>,
    recap: Option<recap::Review>,
    #[cfg(mcb_chat_history)]
    earlier: Option<earlier::Reader>,
    #[cfg(mcb_chat_history)]
    usage: Option<usage::Sheet>,
    transcript: transcript::State,
    composer: composer::ComposerState,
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
            context: pane::Inspector::new(context),
            ..Self::default()
        }
    }
    fn visible(&self, left: bool, width: f32) -> bool {
        if left {
            self.drawer == Some(true)
        } else {
            self.context.visible(width > FLOATING_CONTEXT_MAX)
        }
    }

    // Only a real overlay takes the keyboard away from the conversation.
    fn drawer_at(&self, width: f32) -> Option<bool> {
        self.drawer.or_else(|| {
            (width <= FLOATING_CONTEXT_MAX && self.visible(false, width)).then_some(false)
        })
    }

    fn clear_drawer(&mut self, width: f32) -> bool {
        // Consume Escape for a temporary column too, before it can stop a reply.
        let dismissed = self.drawer_at(width).is_some()
            || (self.visible(false, width) && !self.context.pinned());
        self.drawer = None;
        self.context.clear_temporary();
        self.search = None;
        dismissed
    }

    fn columns(&self, viewport: f32, paper: f32, parked: bool) -> (f32, f32) {
        let docked = if viewport > FLOATING_CONTEXT_MAX && self.visible(false, viewport) && !parked
        {
            context_width(viewport, paper)
        } else {
            0.
        };
        let list = pane::list_span(
            viewport,
            paper - docked,
            list_fits(paper, docked) && !self.list_hidden,
        );
        (list, docked)
    }

    fn toggle(&mut self, left: bool, width: f32) {
        self.search = None;
        self.session_cursor = None;
        if left {
            self.context.clear_temporary();
            self.drawer = (self.drawer != Some(true)).then_some(true);
        } else {
            self.drawer = None;
            self.context.toggle(width > FLOATING_CONTEXT_MAX);
        }
    }
}

const PROMPTS: &[(&str, &str)] = &[
    ("/today", "当日安排与截止"),
    #[cfg(target_os = "linux")]
    ("/btw ", "另问一句，不写入当前会话"),
    ("/attach", "引用本轮材料"),
    ("/compact", "预览并挑选前文，不改原记录"),
    #[cfg(mcb_chat_history)]
    ("/earlier", "查看或检索往期文字，可加关键词"),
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
    #[cfg(mcb_chat_history)]
    ("/fork ", "从指定提问序号前分支，end 保留已确认全文"),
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
    pub(in crate::desk) fn chat_panel(&self, left: bool, width: f32) -> bool {
        self.chat_panels.visible(left, width)
    }

    pub(in crate::desk) fn chat_drawer(&self, w: &Window) -> Option<bool> {
        let width = w.viewport_size().width.to_f64() as f32;
        self.chat_panels.drawer_at(width)
    }

    fn save_inspector(&mut self, cx: &mut Context<Self>) {
        use crate::appearance::layers::{Level, OptionKey};
        let pin = self.chat_panels.context.pinned();
        if pin != self.chat_options.show_context {
            self.preference_layers.change(
                &self.shown,
                Level::Conversation,
                OptionKey::Context,
                Some(pin),
            );
            if let Some(error) = &self.preference_layers.error {
                self.error = Some(error.clone());
            }
        }
        cx.notify()
    }

    pub(super) fn chat_columns(&self, viewport: f32, paper: f32) -> (f32, f32) {
        self.chat_panels.columns(viewport, paper, self.parked())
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
        let width = self.viewport_width();
        self.panels.drawer = false;
        if left && self.chat_panels.drawer != Some(true) {
            let paper = self.paper_space(width);
            let (_, context) = self.chat_columns(width, paper);
            if list_fits(paper, context) {
                self.chat_panels.list_hidden = !self.chat_panels.list_hidden;
                cx.notify();
            } else {
                self.search_conversations(w, cx);
            }
            return;
        }
        if !left && self.parked() {
            return;
        }
        let temporary = self.chat_drawer(w).is_some();
        #[cfg(mcb_chat_history)]
        if !left {
            self.chat_panels.earlier = None;
            self.chat_panels.usage = None;
        }
        self.chat_panels.toggle(left, width);
        if !left {
            self.save_inspector(cx);
        }
        if temporary || self.chat_drawer(w).is_some() {
            if self.chat_drawer(w).is_some() || self.live.is_some() || self.parked() {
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
            || self.chat_input_composing(cx)
        {
            return;
        }
        self.chat_panels.toggle(true, self.viewport_width());

        self.chat_panels.session_scroll = UniformListScrollHandle::default();
        let input = cx.new(|cx| InputState::new(w, cx).placeholder(archive::LOOKUP));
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

    pub(in crate::desk) fn new_conversation(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.page == Page::Chat
            && self.can_route_chat()
            && !self.read_denied
            && !self.session_composing(cx)
            && !self.chat_input_composing(cx)
        {
            self.dismiss_chat_controls(w, cx);
            self.submit(Source::Button(DeskAction::NewChat(String::new())), w, cx);
            self.input.update(cx, |s, cx| s.focus(w, cx));
        }
    }

    // An independent settings page hides temporary overlays but keeps the
    // pending title edit and composer alive in the original conversation.
    pub(super) fn close_chat_popovers(&mut self, window: &Window) -> bool {
        let recap = self.chat_panels.recap.take().is_some();
        #[cfg(mcb_chat_history)]
        let recap = self.chat_panels.earlier.take().is_some() || recap;
        #[cfg(mcb_chat_history)]
        let recap = self.chat_panels.usage.take().is_some() || recap;
        let brief = self.chat_panels.handoff.take().is_some();
        let drawer = self
            .chat_panels
            .clear_drawer(window.viewport_size().width.to_f64() as f32);
        let permission = self.chat_panels.permission.take().is_some();
        let timing = self.chat_panels.cancel_timing();
        self.model_picker.take().is_some() || drawer || permission || timing || brief || recap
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
        closed || self.dismiss_transcript_find(window, cx)
    }

    fn rename_thread(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.parked() || self.chat_rename.is_none() {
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

    fn edit_chat_name(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.parked() || self.chat_input_composing(cx) {
            return;
        }
        let Some(name) = self
            .catalog()
            .into_iter()
            .find(|s| s.id == self.shown.conversation_id())
            .map(|s| s.title)
        else {
            return;
        };
        self.dismiss_chat_controls(w, cx);
        let input = cx.new(|cx| InputState::new(w, cx).placeholder("会话名称"));
        cx.subscribe_in(&input, w, |app, entry, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && app.chat_rename.as_ref() == Some(entry)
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
        self.chat_rename = Some(input);
        cx.notify();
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
        let header = row().flex_1().min_w_0().child(
            crate::components::title_inline(name)
                .text_size(px(15.))
                .flex_shrink(1.)
                .min_w_0(),
        );
        header.when(!self.sending, |h| {
            h.child(
                control("chat-rename")
                    .px_1()
                    .aria_label("重命名会话")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("重命名会话").build(w, cx)
                    })
                    .child(icon(Icon::Edit, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| app.edit_chat_name(w, cx))),
            )
        })
    }

    fn ordered_sessions(&self) -> Vec<Conversation> {
        let mut sessions = self.catalog();
        let rank = |s: &Conversation| {
            (
                !self.chat_mark(s.id).pinned,
                !self.chat_mark(s.id).follow,
                std::cmp::Reverse(s.updated),
                s.id != self.shown.conversation_id(),
                s.id,
            )
        };
        sessions.sort_unstable_by_key(rank);
        sessions
    }

    fn matching_sessions(&self, cx: &Context<Self>) -> Vec<Conversation> {
        let mut items = self.ordered_sessions();
        if let Some(field) = &self.chat_panels.search {
            let query = field.read(cx).value().trim().to_lowercase();
            if !query.is_empty() {
                items.retain(|s| {
                    s.title.to_lowercase().contains(&query)
                        || self
                            .shown
                            .scope_path(self.visible_group(s.id))
                            .to_lowercase()
                            .contains(&query)
                        || self.archive_preview(s.id, cx).is_some()
                });
            }
        }
        items
    }

    pub(super) fn session_composing(&self, cx: &App) -> bool {
        #[cfg(mcb_chat_history)]
        if self
            .chat_panels
            .earlier
            .as_ref()
            .is_some_and(|r| r.composing(cx))
        {
            return true;
        }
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

    pub(super) fn select_conversation(
        &mut self,
        scope: Id,
        id: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.routing_chat()
            || (self.shown.conversation_id() != id && !self.can_route_chat())
            || self.shown.scope != scope
            || self.page != Page::Chat
            || self.read_denied
            || self.session_composing(cx)
            || self.chat_input_composing(cx)
            || !self.catalog().iter().any(|s| s.id == id)
        {
            return;
        }
        if self.panels.drawer {
            self.dismiss_drawer(w, cx);
        }
        self.remember_jump(id, cx);
        if self.shown.conversation_id() != id {
            self.dismiss_chat_controls(w, cx);
            self.submit(Source::Button(DeskAction::Switch(id)), w, cx);
            if !self.sending && !self.routing_chat() {
                self.chat_panels.jump = None;
            }
        } else {
            self.reopen_chat(cx);
            if self.chat_drawer(w) == Some(true) {
                self.toggle_chat_panel(true, w, cx);
            }
        }
        self.input.update(cx, |s, cx| s.focus(w, cx));
        if self.shown.conversation_id() == id {
            self.finish_archive_jump(w, cx);
        }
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
                if app.panels.drawer && app.can_route_chat() {
                    app.dismiss_drawer(w, cx);
                }
                app.new_conversation(w, cx);
            }))
    }

    pub(super) fn session_overlay(&self, cx: &mut Context<Self>) -> Div {
        pane::overlay()
            .items_center()
            .justify_center()
            .child(
                pane::scrim("close-session-picker")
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
        pane::toggle("chat-sessions", Role::List, open, "会话列表")
            .on_click(cx.listener(|app, _, w, cx| app.toggle_chat_panel(true, w, cx)))
    }

    fn session_list(&self, dock: Option<f32>, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let picker = dock.is_none();
        let (list, count) = self.catalog_list(picker, cx);
        let mut heading = pane::header(if picker { "查找会话" } else { "会话" }).when(
            self.can_route_chat(),
            |h| {
                h.child(Self::new_chat_button(
                    if picker { "picker-new" } else { "chat-new" },
                    16.,
                    cx,
                ))
            },
        );
        let mut footer = pane::footer()
            .when(!picker, |r| r.children(self.reopen_rail(cx)))
            .child(self.session_toggle(true, cx));
        let frame = if let Some(width) = dock {
            heading = heading.child(
                control("filter-sessions")
                    .aria_label("查找会话")
                    .child(icon(Icon::Find, colors().muted))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(format!(
                            "{}    Ctrl F",
                            archive::LOOKUP
                        ))
                        .build(w, cx)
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
                caption(if self.shelf_warning() {
                    "会话标记仅在本窗口生效"
                } else {
                    "本机保留最近 100 条记录，含回执"
                })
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
            .child(crate::reading::inline(&r.item.title));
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

    fn chat_context(
        &self,
        width: f32,
        floating: bool,
        _short: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        #[cfg(mcb_chat_history)]
        if let Some(panel) = self
            .earlier_panel(_short, cx)
            .or_else(|| self.usage_panel(cx))
        {
            return pane::frame(Role::Inspect, width).child(panel).child(
                pane::footer()
                    .justify_end()
                    .child(self.context_toggle(true, cx)),
            );
        }
        if let Some(panel) = self.selected().and_then(|r| self.handoff_panel(r, cx)) {
            let back = control("chat-handoff-back")
                .size(px(32.))
                .px_0()
                .aria_label("返回会话上下文")
                .tooltip(|w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new("返回会话上下文").build(w, cx)
                })
                .child(icon(Icon::Left, colors().subtle))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.chat_panels.handoff = None;
                    cx.notify();
                }));
            let header = pane::bar()
                .pl(px(7.))
                .gap(px(4.))
                .child(back)
                .child(title("工作交接").flex_1().min_w_0().text_size(px(15.)))
                .children(self.context_pin(cx));
            return pane::frame(Role::Inspect, width)
                .child(header)
                .child(
                    pane::scroll("chat-handoff-context")
                        .p(px(16.))
                        .gap(px(8.))
                        .text_size(px(12.))
                        .line_height(px(19.))
                        .child(panel),
                )
                .child(
                    pane::footer()
                        .justify_end()
                        .child(self.context_toggle(true, cx)),
                );
        }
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
                    )
                    .children(self.recap_toggle(cx)),
            )
            .child(rule())
            .children(self.recap_panel(cx));
        if !local_note {
            rail = rail.child(self.turn_preview(cx)).child(rule());
        }
        #[cfg(mcb_chat_history)]
        {
            rail = rail.children(self.usage_details(cx));
        }
        rail = rail
            .children(self.peer_panel(cx))
            .children(self.transcript_detail(cx))
            .child(section(if self.chat_share.is_some() {
                "当前工作 · 已附上"
            } else {
                "当前工作 · 可引用"
            }));
        if let Some(r) = self.selected() {
            let status = handoff::work_label(r);
            let ink = inspect::status(r).1;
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
            #[cfg(feature = "team")]
            {
                rail = rail.children(self.chat_attempt(r, cx));
            }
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
                    )
                    .children(self.handoff_toggle(r, cx)),
            );
        } else {
            rail = rail.child(caption("尚未选择工作")).child(
                control("chat-select")
                    .child("日程 · 工作项")
                    .on_click(cx.listener(|app, _, w, cx| app.set_mode(Mode::Items, w, cx))),
            );
        }
        rail = rail
            .child(rule())
            .children(self.checkpoint_control(cx))
            .child(rule())
            .child(section("共享计划"));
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
                        } => crate::reading::decorated(&format!("{day} · "), &r.title, ""),
                        _ => crate::reading::inline(&r.title),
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
            rail = rail.child(rule()).child(self.turn_preview(cx));
        }
        let header = pane::header("会话上下文")
            .children(floating.then(|| self.add_material_button("context-materials", false, cx)))
            .children(self.context_pin(cx));
        let footer = pane::footer();
        #[cfg(mcb_chat_history)]
        let footer = footer.child(self.earlier_toggle(cx)).child(div().flex_1());
        pane::frame(Role::Inspect, width)
            .child(header)
            .child(rail)
            .child(footer.justify_end().child(self.context_toggle(true, cx)))
    }

    fn context_pin(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let pinned = self.chat_panels.context.pinned();
        let pin = if pinned {
            "取消固定上下文"
        } else {
            "固定会话上下文"
        };
        (self.viewport_width() > FLOATING_CONTEXT_MAX).then(|| {
            control("chat-inspector-pin")
                .aria_label(pin)
                .aria_selected(pinned)
                .child(icon(
                    Icon::Pin,
                    if pinned {
                        colors().accent
                    } else {
                        colors().muted
                    },
                ))
                .tooltip(move |w, cx| gpui_kit::component::tooltip::Tooltip::new(pin).build(w, cx))
                .on_click(cx.listener(|a, _, _, cx| {
                    if a.viewport_width() > FLOATING_CONTEXT_MAX && a.page == Page::Chat {
                        a.chat_panels.context.toggle_pin();
                        a.save_inspector(cx);
                    }
                }))
        })
    }

    fn context_toggle(&self, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        pane::toggle("chat-context-toggle", Role::Inspect, open, "会话上下文")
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
                caption(format!(
                    "起草计划 · {}",
                    crate::reading::plain(work.unwrap_or("未选择工作"))
                ))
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
            if i == self.completion_index(line) {
                choice = choice
                    .bg(rgb(colors().select))
                    .child(mono("Tab").text_color(rgb(colors().info)));
            }
            list = list.child(choice);
        }
        Some(list)
    }

    pub(super) fn sync_chat_options(&mut self, cx: &mut Context<Self>) {
        self.sync_session_workspace();
        self.open_checkpoint(cx);
        let options = self.preference_layers.sync(&self.shown);
        if options.ctrl_enter != self.chat_options.ctrl_enter {
            let submit = submit_on_enter(options.ctrl_enter, self.live.is_some());
            self.input
                .update(cx, |s, cx| s.set_submit_on_enter(submit, cx));
        }
        if options.show_context != self.chat_options.show_context
            && self.chat_panels.context.pinned() != options.show_context
        {
            self.chat_panels.context = pane::Inspector::new(options.show_context);
        }
        if options.expand_tools != self.chat_options.expand_tools {
            self.tool_overrides.clear();
        }
        self.chat_options = options;
    }

    pub(super) fn dialogue(
        &mut self,
        viewport: f32,
        height: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let width = self.paper_space(viewport);
        let (list, docked) = self.chat_columns(viewport, width);
        let picker = self.chat_panel(true, viewport);
        let right = self.chat_panel(false, viewport);
        let drawer = docked == 0.;
        let context = if drawer {
            context_width(viewport, width)
        } else {
            docked
        };
        let center = width - list - docked;
        let compact = center < 600.;
        let mut dock = pane::restore(
            (list == 0.).then(|| self.reopen_rail(cx)).flatten(),
            (list == 0. && !picker).then(|| self.session_toggle(false, cx)),
            (!right && !self.parked()).then(|| self.context_toggle(false, cx)),
        );
        let height = pane::body_height(height, &dock);
        let short = height < 610.;
        let messages = self.transient_feedback(compact, short, picker || drawer && right, cx);
        let desk = &self.shown;
        let sessions = self.catalog();
        let mut body = row()
            .relative()
            .gap_0()
            .items_stretch()
            .min_h_0()
            .flex_1()
            .overflow_hidden();
        let name = sessions
            .iter()
            .find(|s| s.id == desk.conversation_id())
            .map_or("新会话", |t| t.title.as_str());
        let mut head = pane::bar().gap(px(if compact { 4. } else { 8. }));
        if list > 0. {
            body = body.child(self.session_list(Some(list), cx));
        } else if !picker && self.can_route_chat() && self.chat_rename.is_none() {
            head = head.child(Self::new_chat_button("chat-inline-new", 16., cx));
        }
        if self.parked() {
            return body.child(
                column()
                    .min_w_0()
                    .flex_1()
                    .child(head.child(title("会话")))
                    .child(self.parked_chat(cx))
                    .children(dock),
            );
        }
        head = head.child(
            self.chat_tabs(compact, &sessions, cx)
                .unwrap_or_else(|| self.conversation_title(name, cx)),
        );
        // Use existing chrome only. Adding or removing a transcript row here
        // would change the scroll threshold that shows this button.
        if !self.follow_latest && self.history.max_offset().y + self.history.offset().y > px(16.) {
            let label = if self.unread_reply { NEW_REPLY } else { LATEST };
            let jump = control("latest-message")
                .aria_label(label)
                .px_0()
                .gap(px(4.))
                .text_size(px(12.))
                .when(self.unread_reply, |b| b.bg(rgb(colors().select)))
                .child(icon(Icon::Down, colors().info))
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(label).build(w, cx)
                })
                .on_click(cx.listener(|app, _, _, cx| {
                    app.chat_panels.motion.stop();
                    app.follow_latest = true;
                    app.unread_reply = false;
                    cx.notify();
                }));
            if let Some((width, text)) = latest_in_dock(center, self.unread_reply)
                && let Some(bar) = dock.take()
            {
                dock = Some(
                    bar.relative().child(
                        jump.absolute()
                            .left(px((center - width) * 0.5))
                            .top(px(4.))
                            .w(px(width))
                            .h(px(if cfg!(target_os = "android") {
                                44.
                            } else {
                                32.
                            }))
                            .child(text),
                    ),
                );
            } else {
                head = head.child(jump.size(px(30.)));
            }
        }
        if self.chat_rename.is_none() {
            head = head.child(self.active_chat_menu(compact, cx));
            if !desk.messages.is_empty() {
                head = head.child(self.find_in_chat_button(cx));
            }
        }
        if self.chat_rename.is_none() && !compact && !desk.messages.is_empty() {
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
            if center > 720. {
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
        let measure = reading_width(center);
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
            .children(self.transcript_search(cx))
            .child(self.chat_thread(compact, short, cx));
        let permissions = self.vault_receipt(height, cx);
        thread = thread.children(messages);
        let hide_composer = self.checking_vault_permission() || short && permissions.is_some();
        if permissions.is_some() && desk.messages.is_empty() {
            thread = column().flex_1();
        }
        page = page
            .children(permissions)
            .child(thread)
            .children(self.aside_panel(cx))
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
            page = page.child(self.composer(measure, short, height, w, cx));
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
                .child(column().items_center().min_h_0().flex_1().child(page))
                .children(dock),
        );
        if right && !drawer {
            body = body.child(self.chat_context(context, false, short, cx));
        }
        if drawer && right {
            let overlay = pane::overlay()
                .child(
                    pane::scrim("chat-dismiss-drawer")
                        .on_click(cx.listener(|app, _, w, cx| app.toggle_chat_panel(false, w, cx))),
                )
                .child(
                    self.chat_context(context, true, short, cx)
                        .occlude()
                        .shadow(flyout_shadow()),
                );
            body = body.child(pane::appear("inspect-chat", overlay));
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{completions, plan_source, reply_text, request_text, tool_status};

    #[test]
    fn changing_the_send_preference_mid_reply_keeps_plain_enter_for_newlines() {
        for ctrl_enter in [true, false, true, false] {
            assert!(!super::submit_on_enter(ctrl_enter, true));
        }
        assert!(super::submit_on_enter(false, false));
        assert!(!super::submit_on_enter(true, false));
    }

    #[test]
    fn centered_reading_preserves_insets_without_an_extra_rail() {
        assert_eq!(super::reading_width(380.), 360.);
        assert_eq!(super::reading_width(680.), 598.4);
        assert_eq!(super::reading_width(1120.), 790.);
        assert_eq!(super::reading_width(1560.), 790.);
    }
    #[test]
    fn latest_uses_the_existing_dock_or_header_without_changing_message_height() {
        // Even with the global rail and list hidden, leave both controls clear.
        for width in [314., 331., 384., 605., 790.] {
            for unread in [false, true] {
                let (button, label) = super::latest_in_dock(width, unread).unwrap();
                assert!((width - button) / 2. >= 84.);
                assert!(label.contains("最新") || unread && label.contains("新内容"));
            }
        }
        assert!(super::latest_in_dock(220., true).is_none());
        assert_eq!(
            super::latest_in_dock(384., true).unwrap().1,
            "有新内容 · 回到最新"
        );
    }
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
    fn temporary_desktop_context_reserves_the_pinned_width_without_blocking_input() {
        for viewport in [851., 960., 1150., 1360., 1440., 1920.] {
            let paper = viewport
                - super::pane::rail(viewport, true, false)
                - super::pane::paper_inset(viewport);
            let mut panes = super::ChatPanels::default();
            let closed = panes.columns(viewport, paper, false);
            panes.toggle(false, viewport);
            let (list, right) = panes.columns(viewport, paper, false);
            assert_eq!(right, crate::components::detail_width(viewport));
            assert_eq!(panes.drawer_at(viewport), None);
            let center = paper - list - right;
            assert!(center >= 380.);
            assert!(super::reading_width(center) < center);
            assert_eq!(panes.columns(viewport, paper, true), closed);
            panes.context.toggle_pin();
            assert!(!panes.clear_drawer(viewport));
            assert_eq!(panes.columns(viewport, paper, false), (list, right));
            panes.context.toggle_pin();
            assert_eq!(panes.columns(viewport, paper, false), (list, right));
            assert!(panes.clear_drawer(viewport));
            assert_eq!(panes.columns(viewport, paper, false), closed);
        }
    }

    #[test]
    fn a_narrow_drawer_blocks_submission_without_changing_the_desktop_pin() {
        for width in [390., 620., 850.] {
            let mut panes = super::ChatPanels::with_context(true);
            panes.toggle(false, width);
            assert_eq!(panes.drawer_at(width), Some(false));
            assert_eq!(panes.columns(width, width - 9., false).1, 0.);
            assert!(panes.clear_drawer(width));
            assert_eq!(panes.drawer_at(width), None);
            assert!(panes.visible(false, 1440.));
        }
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
        assert_eq!(first("/bt"), cfg!(target_os = "linux").then_some("/btw "));
        assert_eq!(first("/btw 核对"), None);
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
