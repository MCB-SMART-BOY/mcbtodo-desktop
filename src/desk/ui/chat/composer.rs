//! The recipient and any attached work are visible before sending.
//! A turn and a tool request are separate decisions.
mod checkpoint;
mod delivery;
pub(super) mod dialogue;
pub(in crate::desk) use dialogue::LiveInput;
#[cfg(test)]
mod dialogue_tests;
mod history;
mod markdown;
pub(in crate::desk) use markdown::bind_keys;
mod pending;
mod queue;
mod quotes;
pub(super) mod state;
pub(super) mod suggest;
mod writing;

use super::*;
use gpui_kit::{
    Anchor,
    component::{
        button::{Button, ButtonVariants as _},
        menu::{DropdownMenu as _, PopupMenuItem},
    },
};
pub(super) use state::ComposerState;

// Native, multi-turn clients with both project and personal configurations.
// Conversation recipients come from device discovery, independently.
pub(in crate::desk::ui) const MODEL_EDITORS: [&str; 2] = ["opencode", "codex"];
// These clients bind their own model to a shared local endpoint. They
// never inherit a personal login or qualify as project launchers.
pub(in crate::desk::ui) const LOCAL_MODEL_EDITORS: [&str; 2] = ["pi", "omp"];

pub(in crate::desk::ui) fn model_program(name: &str, protocol: &str) -> bool {
    name == protocol && (MODEL_EDITORS.contains(&name) || LOCAL_MODEL_EDITORS.contains(&name))
}

fn continuity_status(enabled: bool, active: bool) -> &'static str {
    match (enabled, active) {
        (false, _) => "默认单轮 · 开启后仅保留文字上下文",
        (true, false) => "从下一次纯文字提问开始",
        (true, true) => "文字对话已连接 · 空闲 15 分钟后结束",
    }
}

const LOCAL_ONLY: &str = "此平台可使用本机记录和工作区命令。外部 Agent 仅能在 Linux 运行。";

// A validated local endpoint or an existing personal model, combined with
// support for structured edits, excludes plain text and unbound ACP profiles.
pub(super) fn restricted(desk: &Desk) -> bool {
    desk.agent_project().is_none()
        && desk.accepts_focus_edits()
        && (desk.active_endpoint().is_some()
            || desk.active_model().is_some_and(|(_, personal)| personal))
}

pub(super) fn vault_eligible(desk: &Desk) -> bool {
    restricted(desk)
        && desk.agent_access().send
        && desk.is_owner()
        && desk.session_id().is_none()
        && desk.scope == desk.view.cursor.root
}

// ACP permission requests do not grant use of the native CLI. Vault and CLI
// grants are checked separately at dispatch, so the preview stays conditional.
pub(super) fn cli_eligible(desk: &Desk) -> bool {
    let access = desk.agent_access();
    vault_eligible(desk) && desk.active_endpoint().is_some() && access.tools && access.focus
}

// Keep old conversations readable on a different host. Never silently turn
// a question for an unavailable program into a local note.
fn unavailable_question(line: &str, local: bool) -> bool {
    !cfg!(target_os = "linux")
        && (line.split_whitespace().next() == Some("/ask")
            || (!local && !line.trim_start().starts_with('/')))
}

pub(in crate::desk::ui) fn agent_label(id: &str) -> &str {
    match id {
        "local" => "本机记录",
        "codex" => "Codex",
        "pi" => "Pi",
        "omp" => "OMP",
        "opencode" => "OpenCode",
        _ => id,
    }
}

pub(super) fn prompt_text(line: &str) -> &str {
    let Some(tail) = line.trim_start().strip_prefix("/ask") else {
        return line;
    };
    if !tail.starts_with(char::is_whitespace) {
        return line;
    }
    let prompt = tail.trim_start();
    if Desk::shares_focus(line) {
        prompt
            .strip_prefix("--focus")
            .unwrap_or(prompt)
            .trim_start()
    } else {
        prompt
    }
}

// A draft only captures focused edits. In particular /done, /add and
// /quick commands do not change their meaning when drafting is enabled.
fn draft_edit(line: &str) -> bool {
    matches!(
        line.split_whitespace().next(),
        Some("/edit" | "/time" | "/due" | "/clear" | "/unschedule")
    )
}

// Never allow pasting a bare piece of text to turn into a disclosure flag.
fn routed(line: &str, local: bool, attached: bool) -> Result<ComposerInput, String> {
    let text = line.trim();
    if local || text.starts_with('/') || text.is_empty() {
        return Ok(ComposerInput::Text(line.into()));
    }
    if !attached && text.split_whitespace().next() == Some("--focus") {
        return Err("开头的 --focus 会附带工作。请点「附上工作」，或换一种问法。".into());
    }
    Ok(ComposerInput::Question {
        #[cfg(target_os = "linux")]
        files: vec![],
        entered: line.into(),
        focus: attached,
        #[cfg(all(feature = "team", target_os = "linux"))]
        skills: vec![],
    })
}

// Recovery only creates an editable draft. Never reattach work, transform
// literal text into a command, or record a question as an ordinary note.
fn restored(input: &str, local: bool) -> String {
    let text = prompt_text(input);
    if text.split_whitespace().next() == Some("--focus") {
        format!("/ask 问题是「{text}」")
    } else if local || text.starts_with('/') {
        format!("/ask {text}")
    } else {
        text.to_owned()
    }
}

struct ComposerLayout {
    split_route: bool,
    icon_only_work: bool,
    editor_floor: f32,
}

impl ComposerLayout {
    fn new(width: f32, short: bool, work_preview: bool) -> Self {
        // The reading column can be narrow even in a wide window. Keep the
        // recipient and submit action together, moving the tools up as a unit.
        Self {
            split_route: width < 528.,
            icon_only_work: width < 276.,
            editor_floor: if short {
                30.
            } else if work_preview {
                76.
            } else {
                44.
            },
        }
    }
}

fn submit_label(line: &str, local: bool, drafting: bool, sending: bool) -> &'static str {
    if sending {
        return "处理中";
    }
    match line.split_whitespace().next() {
        Some("/btw") => "另问一句",
        Some("/ask") => "发送",
        Some(cmd) if cmd.starts_with('/') => {
            if drafting && draft_edit(line) {
                "起草"
            } else {
                "执行"
            }
        }
        _ if local => "记录",
        _ => "发送",
    }
}

fn question_hint(attached: bool, structured: bool, draft: bool) -> &'static str {
    if attached && structured && draft {
        "本机会话 · 可为所附工作起草最多 3 项共享修改"
    } else if attached {
        "本机会话 · 已附工作，不起草共享计划"
    } else {
        "本机会话"
    }
}

fn text_route_hint(continuity: (bool, bool), expired: bool, separate: bool) -> &'static str {
    match (continuity, expired, separate) {
        ((false, _), _, _) => "本机会话 · 每轮独立发送",
        (_, _, true) => "本轮独立发送 · 不加入连续对话",
        (_, true, _) => "对话连接已结束 · 请在接收方菜单重新开启或关闭保留",
        ((true, true), _, _) => "本机会话 · 接续文字对话",
        ((true, false), _, _) => "本机会话 · 从本轮开始保留文字上下文",
    }
}

fn question_notice(
    restricted: bool,
    hint: Option<&str>,
    narrow: bool,
    vault: bool,
    cli: bool,
) -> String {
    if !restricted {
        return hint.unwrap_or_default().to_owned();
    }
    let mut text = String::from("受限模式");
    if let Some(note) = hint {
        text.push_str(" · ");
        text.push_str(note);
    }
    text.push(if narrow { '\n' } else { '。' });
    if cli {
        text.push_str("Vault 与 CLI 另行授权。");
    } else if vault {
        text.push_str("Vault 文件另行授权。");
    }
    text.push_str("授权内容可发往模型。");
    text
}

fn team_blocks(desk: &Desk, row: &Row) -> String {
    let labels: Vec<_> = row
        .item
        .blocks()
        .map(|b| {
            format!(
                "{} {}",
                b.start.with_timezone(&desk.zone).format("%m/%d"),
                agenda::time_label(desk, b)
            )
        })
        .collect();
    if labels.is_empty() {
        "未排期".into()
    } else {
        labels.join("、")
    }
}

pub(super) fn stop_button(cx: &mut Context<Workbench>) -> Stateful<Div> {
    outline("stop-agent")
        .h(px(35.))
        .px_3()
        .text_color(rgb(colors().red))
        .child(div().size(px(10.)).rounded_sm().bg(rgb(colors().red)))
        .child("停止")
        .on_click(cx.listener(|app, _, _, cx| app.stop_reply(cx)))
}

impl Workbench {
    /// Work examples include an editable attachment preview, never a submission.
    pub(super) fn examples(&self, cx: &mut Context<Self>) -> Div {
        let access = self.shown.agent_access();
        let work = access.focus && self.selected().is_some();
        let draft = access.draft && self.shown.accepts_focus_edits();
        let choices = if work {
            [
                (
                    "拆解工作",
                    "请把这项工作拆成几个可执行的小步骤。",
                    Icon::List,
                ),
                if draft {
                    (
                        "安排明天",
                        "请把这项工作安排在明天上午 10 点到 11 点，先起草计划。",
                        Icon::Calendar,
                    )
                } else {
                    (
                        "估算用时",
                        "完成这项工作大约需要多久？请说明估计依据。",
                        Icon::Clock,
                    )
                },
            ]
        } else {
            [
                (
                    "安排一天",
                    "请先问我今天要完成什么、有哪些固定安排，再帮我安排一天。",
                    Icon::Calendar,
                ),
                (
                    "梳理思路",
                    "我想梳理一件事，请先问我一个问题，帮我明确目标。",
                    Icon::Chat,
                ),
            ]
        };
        let mut group = column().items_start().gap(px(6.)).mt(px(18.));
        for (label, prompt, glyph) in choices {
            let example = outline(label)
                .h(px(33.))
                .text_size(px(12.))
                .child(icon(glyph, colors().muted))
                .child(label);
            group = group.child(example.on_click(cx.listener(move |app, _, w, cx| {
                if app.input.read(cx).value().is_empty() && !app.sending {
                    if work && app.selected().is_some() {
                        app.attach();
                    }
                    app.complete(prompt, w, cx);
                }
            })));
        }
        group
    }

    fn attach(&mut self) {
        if !self.shown.agent_access().focus {
            return;
        }
        self.draft = Some(DraftContext::new(&self.shown));
        self.chat_share = Some((self.shown.conversation_id(), DraftContext::new(&self.shown)));
    }

    pub(super) fn attachment_is_stale(&self) -> bool {
        self.chat_share.as_ref().is_some_and(|(chat, context)| {
            *chat != self.shown.conversation_id()
                || context != &DraftContext::new(&self.shown)
                || self.selected().is_none()
        })
    }

    pub(in crate::desk) fn chat_submission(&self, line: &str) -> Result<ComposerInput, String> {
        let local = self.shown.agent_name() == "local";
        if unavailable_question(line, local) {
            return Err(LOCAL_ONLY.into());
        }
        if local && line.split_whitespace().next() == Some("/ask") {
            return Err("请点输入框下方的「本机记录」，选择接收提问的 Agent。".into());
        }
        if !local && !line.trim_start().starts_with('/') && self.attachment_is_stale() {
            return Err("工作或日期已变化。请取消附件并重新选择，核对后再发送。".into());
        }
        let routed = routed(line, local, self.chat_share.is_some())?;
        if routed.is_local_note() && self.shown.conversation_warning().is_some() {
            return Err("本机记录暂时无法保存。请先复制原文，检查存储后重新打开窗口。".into());
        }
        if routed.asks() {
            routed.check_embedded_reference(&self.shown)?;
            if let Some(reason) = self.shown.agent_access().blocked(routed.shares_focus()) {
                return Err(reason.into());
            }
            self.shown
                .validate_active_service()
                .map_err(|e| e.to_string())?;
        }
        Ok(routed)
    }

    pub(in crate::desk::ui) fn pick_recipient(
        &mut self,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending {
            return;
        }
        if self.shown.agent_name() != name {
            self.submit(
                Source::Button(DeskAction::Agent(AgentSelection::Select(name.into()))),
                w,
                cx,
            );
        }
        self.input.update(cx, |s, cx| s.focus(w, cx));
        cx.notify();
    }

    pub(in crate::desk::ui) fn choose_recipient(
        &mut self,
        name: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "linux")]
        if name != "local" && self.agents.protocol(name).is_none() {
            self.error = Some("接收方已变化，请重新检测并选择。".into());
            cx.notify();
            return;
        }
        #[cfg(target_os = "linux")]
        if LOCAL_MODEL_EDITORS.contains(&name) && self.agents.protocol(name) == Some(name) {
            if self.shown.agent_name() == name || self.shown.local_model(name).is_none() {
                self.configure_model(name, w, cx);
            } else {
                self.pick_recipient(name, w, cx);
            }
            return;
        }
        if !MODEL_EDITORS.contains(&name)
            || (self.shown.agent_name() != name && self.shown.uses_existing(name))
        {
            self.pick_recipient(name, w, cx);
        } else if self.shown.agent_name() != name
            && self.shown.native_program(name).is_ok()
            && let Some((url, id)) = self.shown.local_model(name)
        {
            self.submit(
                Source::Button(DeskAction::Agent(AgentSelection::Model {
                    agent: name.into(),
                    endpoint: url.to_owned(),
                    model: id.to_owned(),
                })),
                w,
                cx,
            );
            self.input.update(cx, |s, cx| s.focus(w, cx));
        } else {
            self.configure_model(name, w, cx);
        }
    }

    // Read through the adapter every time. Neither a parked tab nor a
    // reselected program should inherit a checkmark from the UI.
    fn text_continuity(&self) -> Option<(bool, bool)> {
        if self.page != Page::Chat
            || self.read_denied
            || self.offline.is_some()
            || self.reconnect
            || self.parked()
            || self.shown.agent_project().is_some()
            || !LOCAL_MODEL_EDITORS.contains(&self.shown.agent_name())
        {
            return None;
        }
        crate::desk::session::protocol::continuity(&self.shown)
    }

    fn recipient_menu(&self, compact: bool, cx: &mut Context<Self>) -> AnyElement {
        let current = self.shown.agent_name();
        if !cfg!(target_os = "linux") {
            if current != "local" {
                return control("recipient-local")
                    .child("切回本机记录")
                    .on_click(cx.listener(|app, _, w, cx| app.pick_recipient("local", w, cx)))
                    .into_any_element();
            }
            return caption("本机记录").px_1().into_any_element();
        }
        let mut label = agent_label(current).to_owned();
        if current != "local"
            && (!self.input.read(cx).value().trim_start().starts_with('/')
                || self.input.read(cx).value().split_whitespace().next() == Some("/ask"))
        {
            label = format!("发给 {label}");
        }
        let owner = cx.weak_entity();
        let conversation = self.shown.conversation_id();
        Button::new("recipient")
            .ghost()
            .px(px(5.))
            .accessibility_label(format!("选择接收方，当前为{label}"))
            .tooltip(format!("{label} · 选择本机记录或 Agent"))
            .child(icon(
                if current == "local" {
                    Icon::Book
                } else {
                    Icon::Model
                },
                colors().muted,
            ))
            .child(
                div()
                    .text_size(px(12.))
                    .max_w(px(if compact { 90. } else { 116. }))
                    .truncate()
                    .child(label),
            )
            .child(icon(Icon::Down, colors().muted))
            .dropdown_menu(move |mut menu, _, cx| {
                let Some(view) = owner.upgrade() else {
                    return menu;
                };
                let app = view.read(cx);
                let selected = app.shown.agent_name();
                let recipients = std::iter::once("local");
                #[cfg(target_os = "linux")]
                let recipients = recipients.chain(app.agents.recipients().map(|p| p.name.as_str()));
                for name in recipients {
                    let target = owner.clone();
                    let name = name.to_owned();
                    menu = menu.item(
                        PopupMenuItem::new(agent_label(&name).to_owned())
                            .checked(name == selected && app.shown.agent_project().is_none())
                            .on_click(move |_, w, cx| {
                                let _ = target.update(cx, |app, cx| {
                                    if app.page == Page::Chat
                                        && !app.sending
                                        && app.shown.conversation_id() == conversation
                                    {
                                        app.choose_recipient(&name, w, cx)
                                    }
                                });
                            }),
                    );
                }
                if app.shown.conversation_id() == conversation
                    && let Some((enabled, active)) = app.text_continuity()
                {
                    let target = owner.clone();
                    let recipient = crate::desk::ui::materials::Recipient::current(&app.shown);
                    menu = menu
                        .separator()
                        .item(
                            PopupMenuItem::new("保留本次对话")
                                .checked(enabled)
                                .disabled(app.sending || app.shown.agent_running())
                                .on_click(move |_, _, cx| {
                                    let _ = target.update(cx, |app, cx| {
                                        if app.sending
                                            || app.shown.agent_running()
                                            || app.text_continuity() != Some((enabled, active))
                                            || crate::desk::ui::materials::Recipient::current(
                                                &app.shown,
                                            ) != recipient
                                        {
                                            return;
                                        }
                                        if let Err(error) =
                                            crate::desk::session::protocol::set_continuity(
                                                &app.shown, !enabled,
                                            )
                                        {
                                            app.error = Some(error.to_string());
                                        }
                                        cx.notify();
                                    });
                                }),
                        )
                        .label(
                            if enabled && crate::desk::session::protocol::expired(&app.shown) {
                                "连接已结束 · 关闭后可重新开启"
                            } else {
                                continuity_status(enabled, active)
                            },
                        )
                        .label("附工作、技能或资料时独立发送");
                }
                #[cfg(target_os = "linux")]
                if app.shown.can_select_project_agent() {
                    let target = owner.clone();
                    menu = menu.separator().item(
                        PopupMenuItem::new("在本机项目中工作…")
                            .checked(app.shown.agent_project().is_some())
                            .on_click(move |_, w, cx| {
                                let _ = target.update(cx, |app, cx| {
                                    if app.page == Page::Chat
                                        && !app.sending
                                        && app.shown.conversation_id() == conversation
                                    {
                                        app.open_active_project(w, cx);
                                    }
                                });
                            }),
                    );
                }
                let target = owner.clone();
                menu.separator()
                    .item(
                        PopupMenuItem::new("全部程序与独立终端…").on_click(move |_, w, cx| {
                            let _ = target.update(cx, |app, cx| {
                                if app.page == Page::Chat
                                    && app.shown.conversation_id() == conversation
                                {
                                    app.choose_programs(w, cx)
                                }
                            });
                        }),
                    )
            })
            .anchor(Anchor::BottomLeft)
            .into_any_element()
    }

    fn disclosure(&self, line: &str, compact: bool, cx: &mut Context<Self>) -> Div {
        let desk = &self.shown;
        let agent = desk.agent_name();
        let slash = line.trim_start().starts_with('/');
        let mut bar = row().flex_1().min_w_0().gap(px(3.));
        if line.is_empty() && !self.sending && self.chat_share.is_none() {
            bar = bar.child(
                control("chat-commands")
                    .size(px(26.))
                    .px_0()
                    .aria_label("输入会话命令")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("输入会话命令    /").build(w, cx)
                    })
                    .child(icon(Icon::Command, colors().muted))
                    .on_click(cx.listener(|app, _, w, cx| {
                        if app.input.read(cx).value().is_empty() {
                            app.complete("/", w, cx);
                        }
                    })),
            );
        }
        if slash {
            let (label, ink) = if unavailable_question(line, agent == "local") {
                ("此平台不支持提问".into(), colors().muted)
            } else if line.split_whitespace().next() == Some("/btw") {
                ("另问一句 · 独立文字通道".into(), colors().info)
            } else if agent == "local" && line.split_whitespace().next() == Some("/ask") {
                ("请先选择 Agent".into(), colors().info)
            } else if line.split_whitespace().next() == Some("/agent-tui") {
                (
                    "独立终端 · 使用系统账号，可能联网计费".into(),
                    colors().amber,
                )
            } else if Desk::shares_focus(line) {
                (
                    format!("附上工作与日期 · {}", agent_label(agent)),
                    colors().amber,
                )
            } else if line.split_whitespace().next() == Some("/ask") {
                (format!("不附工作 · {}", agent_label(agent)), colors().info)
            } else if desk.drafting() && draft_edit(line) {
                (
                    format!(
                        "共享计划 · {}",
                        crate::reading::plain(desk.focus_title().unwrap_or("请先选择工作"))
                    ),
                    colors().info,
                )
            } else if desk.drafting()
                && matches!(
                    line.split_whitespace().next(),
                    Some("/add" | "/done" | "/quick")
                )
            {
                ("直接执行，不加入计划".into(), colors().amber)
            } else {
                ("本地命令".into(), colors().muted)
            };
            return bar.child(
                caption(label)
                    .min_w_0()
                    .truncate()
                    .line_height(px(18.))
                    .text_color(rgb(ink)),
            );
        }
        if agent == "local" {
            #[cfg(target_os = "linux")]
            if desk.can_select_project_agent() {
                bar = bar.child(
                    control("select-project")
                        .px(px(5.))
                        .gap(px(4.))
                        .aria_label("在本机项目中使用 Agent")
                        .tooltip(|w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(
                                "在本机项目中使用 Agent    Ctrl Shift O",
                            )
                            .build(w, cx)
                        })
                        .child(icon(Icon::Folder, colors().muted))
                        .child(if compact {
                            "本机项目"
                        } else {
                            "在本机项目中使用 Agent…"
                        })
                        .on_click(cx.listener(|app, _, w, cx| app.open_active_project(w, cx))),
                );
            }
            if !compact && let Some((name, model, _)) = desk.last_model() {
                bar = bar.child(
                    caption(format!("上次使用 {} · {model}", agent_label(name)))
                        .min_w_0()
                        .truncate(),
                );
            }
            return bar;
        }
        let sharing = self.chat_share.is_some();
        if self.selected().is_some() && desk.agent_access().focus || sharing {
            let mut attach = control("share-work")
                .h(px(28.))
                .text_size(px(12.))
                .px_1()
                .flex_shrink(1.)
                .min_w_0()
                .on_click(cx.listener(|app, _, w, cx| {
                    if app.chat_share.take().is_none() && app.selected().is_some() {
                        app.attach();
                    }
                    app.chat_panels.cancel_timing();
                    app.input.update(cx, |s, cx| s.focus(w, cx));
                    cx.notify();
                }));
            if sharing {
                let stale = self.attachment_is_stale();
                let title = if stale {
                    "工作已变化，请移除"
                } else {
                    "移除工作附件"
                };
                attach = attach
                    .aria_label(title)
                    .bg(rgb(colors().select))
                    .text_color(rgb(if stale { colors().amber } else { colors().info }))
                    .child(div().truncate().flex_shrink(1.).child(title))
                    .child(icon(Icon::Close, colors().info));
            } else {
                attach = attach
                    .gap(px(4.))
                    .aria_label("附上当前工作和日期")
                    .child(icon(Icon::Checklist, colors().muted))
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("附上当前工作和日期")
                            .build(w, cx)
                    });
                if !compact {
                    attach = attach.child("附上工作");
                }
            }
            bar = bar.child(attach);
        }
        if !sharing && !compact && self.selected().is_none() {
            bar = bar.child(caption("未附工作").truncate());
        }
        bar
    }

    fn progress(&self, height: f32, cx: &mut Context<Self>) -> Div {
        let panel = column()
            .flex_none()
            .rounded_lg()
            .bg(rgb(colors().panel))
            .border_1()
            .border_color(rgb(colors().border))
            .px_3()
            .py_2()
            .gap_2();
        if self.live.as_ref().is_some_and(|reply| reply.stopping) {
            return panel.child(
                row().child(icon(Icon::Clock, colors().amber)).child(
                    caption("已请求停止，等待本轮结束。已发出的内容和操作无法撤回。")
                        .flex_1()
                        .line_height(px(19.)),
                ),
            );
        }
        let Some(request) = self.shown.agent_approval() else {
            if let Some(info) = self.shown.agent_turn_info()
                && info.metrics.retrying
            {
                let label = format!(
                    "{} 正在重试 · 第 {} 次",
                    agent_label(self.shown.agent_name()),
                    info.metrics.retries
                );
                return panel.child(
                    row()
                        .child(icon(Icon::Clock, colors().amber))
                        .child(div().flex_1().truncate().child(label))
                        .child(stop_button(cx)),
                );
            }
            return panel.child(
                row()
                    .child(icon(Icon::Clock, colors().info))
                    .child(div().flex_1().truncate().child(format!(
                        "{} 正在处理…",
                        agent_label(self.shown.agent_name())
                    )))
                    .child(stop_button(cx)),
            );
        };
        self.approval_card(request, height, cx)
    }

    pub(super) fn composer(
        &self,
        width: f32,
        short: bool,
        height: f32,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let compact = width < 560.;
        let key = state::Key::of(&self.shown);
        let version = self.input_version;
        if let Some(turn) = self.running_turn() {
            if let Some(form) = self.questionnaire(height, compact, cx) {
                return form;
            }
            let line = self.input.read(cx).value();
            let aside = line.split_whitespace().next() == Some("/btw");
            let ready = !line.trim().is_empty() && self.can_take_input(cx);
            let mut action = control("enqueue-message")
                .h(px(if compact { 36. } else { 28. }))
                .child(if aside {
                    "另问一句"
                } else {
                    "加入待发"
                });
            if ready {
                action = action
                    .bg(rgb(colors().select))
                    .text_color(rgb(colors().accent))
                    .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                        // A late click on the busy surface must not become an idle Send.
                        if ev.click_count() == 1
                            && app.running_turn() == Some(turn)
                            && key == state::Key::of(&app.shown)
                            && version == app.input_version
                            && app.can_take_input(cx)
                        {
                            let text = app.input.read(cx).value().to_string();
                            app.submit_chat(text, w, cx);
                        }
                    }));
            } else {
                action = action.cursor_default().text_color(rgb(colors().disabled));
            }
            let status = match (aside, compact) {
                (true, true) => "旁问 · 独立发送",
                (true, false) => "旁问 · 独立发送文字 · Ctrl Enter",
                (false, true) => "待手动发送",
                (false, false) => "下一条草稿 · 待手动发送 · Ctrl Enter",
            };
            let quote = self.quote_strip(&line, cx);
            let waiting = self.waiting_strip(short, cx);
            let reserved = 94.
                + if waiting.is_some() { 48. } else { 0. }
                + if quote.is_some() { 32. } else { 0. };
            let progress = self.progress((height - reserved).max(160.), cx);
            let mut controls = row()
                .flex_none()
                .min_w_0()
                .gap_2()
                .text_size(px(12.))
                .child(caption(status).truncate().flex_1().min_w_0());
            controls = controls.children(self.steer_button(&line, compact, cx));
            controls = controls.child(action);
            let next = column()
                .flex_none()
                .min_w_0()
                .rounded_md()
                .bg(rgb(colors().panel))
                .px_3()
                .py_1()
                .child(controls)
                .children(quote)
                .child(
                    self.message_editor(
                        None,
                        Textarea::new(&self.input)
                            .appearance(false)
                            .aria_label("下一条草稿")
                            .w_full()
                            .h(px(if short { 32. } else { 46. })),
                        cx,
                    ),
                );
            return column()
                .gap_1()
                .flex_none()
                .child(progress)
                .children(self.extra_strip(cx))
                .children(waiting)
                .child(self.input_keys(next, cx));
        }
        let desk = &self.shown;
        let line = self.input.read(cx).value();
        let agent = desk.agent_name();
        let local = agent == "local";
        let slash = line.trim_start().starts_with('/');
        let ask = line.split_whitespace().next() == Some("/ask");
        let blocked = if unavailable_question(&line, local) {
            Some(LOCAL_ONLY)
        } else if !local && (ask || !slash) {
            desk.agent_access().blocked(if ask {
                Desk::shares_focus(&line)
            } else {
                self.chat_share.is_some()
            })
        } else {
            None
        };
        let blocked = blocked.or_else(|| if slash { None } else { self.passage_warning() });
        let budget = self.materials.budget(&line);
        let limit = budget.and_then(|b| b.reason());
        let ctrl_enter = self.chat_options.ctrl_enter;
        let enabled = !self.sending
            && !self.checking_vault_permission()
            && blocked.is_none()
            && limit.is_none()
            && self.offline.is_none()
            && !line.trim().is_empty()
            && !(ask && local)
            && (slash || !local || desk.conversation_warning().is_none())
            && (slash || local || !self.attachment_is_stale());
        let fill = self.filling_command(&line, w, cx);
        let label = if fill {
            "补全"
        } else {
            submit_label(&line, local, desk.drafting(), self.sending)
        };
        let sharing = !local
            && (Desk::shares_focus(&line)
                || (!slash && self.chat_share.is_some() && !self.attachment_is_stale()));
        let layout = ComposerLayout::new(width, short, sharing);
        let c = colors();
        let foreground = if enabled { c.inverse } else { c.muted };
        // Losing input focus on mouse-down would dismiss the suggestion
        // panel before mouse-up and dispatch the unfinished text instead.
        let send = clickable(if fill { "fill-command" } else { "send" })
            .when(fill, |button| {
                button.on_mouse_down(gpui_kit::MouseButton::Left, |_, w, _| w.prevent_default())
            })
            .h(px(if layout.split_route { 36. } else { 30. }))
            .px(px(10.))
            .gap(px(4.))
            .rounded(px(7.))
            .text_size(px(12.))
            .font_weight(FontWeight::MEDIUM)
            .bg(rgb(if enabled { c.ink } else { c.select }))
            .text_color(rgb(foreground))
            .aria_label(label)
            .tooltip(move |w, cx| {
                let shortcut = if fill {
                    "Tab 只填入草稿"
                } else if ctrl_enter {
                    "Ctrl Enter 提交，Enter 换行"
                } else {
                    "Enter 提交，Shift Enter 换行"
                };
                gpui_kit::component::tooltip::Tooltip::new(format!(
                    "{label} · {}",
                    blocked.or(limit).unwrap_or(shortcut)
                ))
                .build(w, cx)
            });
        let send = send
            .when(
                !slash && !local && !self.sending && !layout.split_route,
                |b| b.child(icons::icon_at(Icon::Send, foreground, 16.)),
            )
            .child(label);
        let send = if enabled {
            send.hover(|s| s.bg(rgb(colors().ink_hover)))
                .on_click(cx.listener(move |app, ev: &gpui_kit::ClickEvent, w, cx| {
                    if ev.click_count() == 1
                        && app.live.is_none()
                        && key == state::Key::of(&app.shown)
                        && version == app.input_version
                    {
                        if fill {
                            app.complete_selected(true, w, cx);
                        } else {
                            let text = app.input.read(cx).value().to_string();
                            app.submit_chat(text, w, cx);
                        }
                    }
                }))
        } else {
            send.cursor_default()
        };
        let mut area = column()
            .flex_none()
            .gap_2()
            .children(self.waiting_strip(short, cx))
            .children(self.extra_strip(cx));
        if !self.sending
            && let Some(receipt) = &self.last_turn
            && receipt.state.can_recover(receipt.plan_unknown)
            && !self
                .writing()
                .is_some_and(|t| t.waiting.recovering(receipt.id))
            && let Some(input) = receipt.prompt.clone()
        {
            let key = receipt.id;
            #[cfg(target_os = "linux")]
            let with_files = self.offer_files(receipt);
            #[cfg(not(target_os = "linux"))]
            let with_files = false;
            let mut recovery = row()
                .flex_none()
                .child(icon(Icon::Undo, colors().muted))
                .child(
                    caption(if !line.is_empty() {
                        "上次提问未发送"
                    } else if with_files {
                        "上次提问未发送 · 其余材料需重选"
                    } else {
                        "上次提问未发送 · 仅恢复文字"
                    })
                    .flex_1()
                    .truncate(),
                );
            if line.is_empty() && !self.materials.is_empty() {
                recovery = recovery.child(caption("请先移除所选材料").truncate());
            } else if line.is_empty() {
                recovery = recovery.child(
                    outline("restore-prompt")
                        .child(if with_files {
                            "恢复文字和文件"
                        } else {
                            "恢复提问"
                        })
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if !app.sending
                                && app.last_turn.as_ref().is_some_and(|turn| {
                                    turn.id == key
                                        && turn.state.can_recover(turn.plan_unknown)
                                        && turn.prompt.is_some()
                                })
                                && app.materials.is_empty()
                                && !app.read_denied
                                && app.input.read(cx).value().is_empty()
                                && !app.chat_input_composing(cx)
                            {
                                #[cfg(target_os = "linux")]
                                if !app.take_recovery(with_files) {
                                    return;
                                }
                                app.chat_share = None;
                                #[cfg(all(feature = "team", target_os = "linux"))]
                                app.agents.chat.clear();
                                app.chat_panels.cancel_timing();
                                let draft = restored(&input, app.shown.agent_name() == "local");
                                app.error = None;
                                app.complete(&draft, w, cx);
                            }
                        })),
                );
            } else {
                recovery = recovery.child(caption("核对后可再次发送").truncate());
            }
            area = area.child(recovery);
        } else if self.last_turn.is_none()
            && self.finished_turn().is_none()
            && desk.interrupted_prompt().is_some()
        {
            // Restored history has no current turn to acknowledge. An explicit
            // acknowledgement clears the notice for the active turn only.
            area = area.child(caption("上次提问可能已发出，未自动重发。可查看原始记录。"));
        }
        let tight = height < 380.;
        let mut input = column()
            .flex_none()
            .capture_action(cx.listener(
                |app, _: &gpui_kit::component::input::MovePageUp, _, cx| {
                    if !app.input.read(cx).value().contains('\n') {
                        app.scroll_history(1., cx)
                    }
                },
            ))
            .capture_action(cx.listener(
                |app, _: &gpui_kit::component::input::MovePageDown, _, cx| {
                    if !app.input.read(cx).value().contains('\n') {
                        app.scroll_history(-1., cx)
                    }
                },
            ))
            .bg(rgb(c.soft))
            .shadow(vec![
                gpui_kit::BoxShadow::new(
                    px(0.),
                    px(2.),
                    gpui_kit::rgba((c.shadow << 8) | (3 * c.shadow_strength)).into(),
                )
                .blur_radius(px(5.)),
            ])
            .border_1()
            .border_color(rgb(if self.input.focus_handle(cx).is_focused(w) {
                c.muted
            } else {
                c.border
            }))
            .rounded(px(11.))
            .px(px(12.))
            .py(px(if tight {
                4.
            } else if !short && sharing {
                12.
            } else {
                8.
            }))
            .gap(px(if tight {
                2.
            } else if sharing {
                6.
            } else {
                4.
            }));
        if sharing && let Some(work) = self.selected() {
            let due = work
                .item
                .due
                .map_or_else(|| "无截止日".into(), |d| format!("{d} 截止"));
            let block = team_blocks(desk, work);
            let ready = if work.ready { "可开始" } else { "未就绪" };
            let description = &work.item.title;
            let cli = if cli_eligible(desk) {
                " · 若已授权，工作台 CLI 本轮仅可查询"
            } else {
                ""
            };
            #[cfg(all(feature = "team", target_os = "linux"))]
            if enabled
                && self.can_write()
                && desk.can_write_work()
                && work.item.home == desk.scope
                && work.item.execution.assigned_by == Some(desk.user_id())
                && team::can_time(work, agent)
            {
                input = input.child(self.time_choice(work.item.id, cx));
            }
            input = input.child(
                div()
                    .id("attachment-preview")
                    .max_h(px(if short { 64. } else { 90. }))
                    .overflow_y_scroll()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(rgb(c.border))
                    .px(px(7.))
                    .py(px(4.))
                    .flex_none()
                    .child(
                        caption(format!(
                            "{description} · {ready} · {due} · {block}\n工作日 {} · {}{cli}",
                            desk.view.date, desk.zone
                        ))
                        .line_height(px(20.))
                        .text_color(rgb(colors().text)),
                    ),
            );
        }
        input = input.children(self.recovery_banner(cx));
        if let Some(reference) = self.quote_strip(&line, cx) {
            input = input.child(reference);
        }
        if budget.is_none() && line.len() > 4096 {
            input = input.child(
                caption(format!(
                    "{} 个 UTF-8 字节 · 请分段核对，原文未截断",
                    line.len()
                ))
                .text_color(rgb(c.amber)),
            );
        }
        input = input.child(
            self.message_editor(
                None,
                Textarea::new(&self.input)
                    .appearance(false)
                    .aria_label("会话输入")
                    .w_full()
                    .min_h(px(layout.editor_floor))
                    .max_h(px(if tight { 45. } else { 155. }))
                    .px(px(3.))
                    .py(px(2.))
                    .text_size(px(13.))
                    .line_height(px(21.45))
                    .bg(rgb(c.soft)),
                cx,
            ),
        );
        #[cfg(target_os = "linux")]
        if let Some(project) = desk.agent_project() {
            let path = project.path().display().to_string();
            let detail = format!(
                "本机项目 · {path}\n程序 · {}\n使用你的系统账号，可修改文件和联网。点击更换项目或改用受限连接。",
                project.program().display()
            );
            input = input.child(
                control("current-project")
                    .min_w_0()
                    .aria_label(detail.clone())
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(detail.clone()).build(w, cx)
                    })
                    .child(icon(Icon::Right, colors().info))
                    .child(
                        caption(format!("{} · 本机项目 · {path}", agent_label(agent)))
                            .min_w_0()
                            .flex_1()
                            .truncate(),
                    )
                    .child(caption("可改文件").text_color(rgb(colors().amber)))
                    .on_click(cx.listener(|app, _, w, cx| app.open_active_project(w, cx))),
            );
        }
        let question = cfg!(target_os = "linux") && !local && (!slash || ask);
        let restricted = question && restricted(desk);
        let hint = (question && !self.sending).then(|| {
            if let Some(state) = self.text_continuity() {
                if sharing {
                    return "本轮独立发送 · 已附工作，不起草共享计划";
                }
                let separate =
                    !self.materials.is_empty() || handoff::has_reference(prompt_text(&line));
                #[cfg(all(feature = "team", target_os = "linux"))]
                let separate = separate || !self.agents.chat.is_empty();
                let expired =
                    state == (true, false) && crate::desk::session::protocol::expired(desk);
                return text_route_hint(state, expired, separate);
            }
            question_hint(
                sharing,
                desk.accepts_focus_edits(),
                desk.agent_access().draft,
            )
        });
        let mut tools = row().min_w_0().gap(px(3.)).text_size(px(12.)).child(
            self.add_material_button("composer-materials", false, cx)
                .gap(px(4.))
                .child("材料"),
        );
        // Selected skills need room for their names and removal. Unselected
        // tools share the same row as the material and work attachment controls.
        #[cfg(all(feature = "team", target_os = "linux"))]
        let hint = if hint.is_some() && (sharing || !self.agents.chat.is_empty()) {
            let mut skills = row()
                .flex_none()
                .min_w_0()
                .gap_1()
                .child(self.skill_button(false, cx));
            if !layout.split_route && self.agents.chat.is_empty() {
                skills = skills.children(hint.map(|s| caption(s).whitespace_normal()));
            }
            input = input.child(skills);
            hint.filter(|_| layout.split_route || !self.agents.chat.is_empty())
        } else {
            if hint.is_some() {
                tools = tools.child(self.skill_button(false, cx).flex_none());
            }
            hint
        };
        if restricted || hint.is_some() {
            let mut notice = row()
                .flex_none()
                .gap(px(5.))
                .when(!layout.split_route, |bar| bar.px_1());
            let text = question_notice(
                restricted,
                hint,
                layout.split_route && !tight,
                vault_eligible(desk),
                cli_eligible(desk),
            );
            if restricted {
                notice = notice.child(icon(Icon::Lock, colors().muted));
            }
            input = input.child(
                notice.child(
                    caption(text)
                        .flex_1()
                        .min_w_0()
                        .line_height(px(18.))
                        .whitespace_normal(),
                ),
            );
        }
        if !self.materials.is_empty() {
            input = input.child(self.material_strip(short, budget, cx));
        }
        if let Some(reason) = blocked {
            input = input.child(caption(reason).text_color(rgb(colors().amber)));
        } else if !local
            && (!slash || ask)
            && desk.active_model().is_some_and(|(_, personal)| personal)
        {
            input = input.child(
                caption("沿用已有配置，发送内容可能联网、计费。").text_color(rgb(colors().amber)),
            );
        }
        let short_labels = if local {
            compact
        } else {
            layout.icon_only_work
        };
        tools = tools.child(self.disclosure(&line, short_labels, cx));
        let mut route = row()
            .flex_none()
            .min_w_0()
            .justify_end()
            .gap(px(3.))
            .text_size(px(12.));
        if layout.split_route {
            input = input.child(tools.flex_none());
        } else {
            // A long model name shrinks before the fixed attachment actions.
            let tools_width = if short_labels { 180. } else { 232. };
            route = route.child(tools.flex_1().min_w(px(tools_width)));
        }
        if question && desk.agent_project().is_none() {
            route = route.child(self.model_button(compact, cx).max_w(px(if compact {
                160.
            } else {
                255.
            })));
        }
        area.child(
            self.input_keys(input, cx)
                .child(route.child(self.recipient_menu(compact, cx)).child(send)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn text_context_is_announced_only_for_questions_that_can_join_it() {
        assert!(text_route_hint((false, false), false, false).contains("每轮独立"));
        assert!(text_route_hint((true, false), false, false).contains("本轮开始"));
        assert!(text_route_hint((true, true), false, false).contains("接续"));
        assert!(text_route_hint((true, false), true, false).contains("已结束"));
        for (active, expired) in [(true, false), (false, false), (false, true)] {
            assert!(text_route_hint((true, active), expired, true).contains("不加入"));
        }
        assert!(handoff::has_reference(prompt_text(
            "/ask > 工作交接 · 排练"
        )));
        assert!(!handoff::has_reference("a > b 或者 > 普通引文"));
    }

    #[test]
    fn retention_status_distinguishes_opt_in_from_a_live_connection() {
        assert!(continuity_status(false, false).contains("单轮"));
        assert_eq!(
            continuity_status(false, true),
            continuity_status(false, false)
        );
        assert!(continuity_status(true, false).contains("下一次"));
        assert!(continuity_status(true, true).contains("15 分钟"));
    }

    #[test]
    fn composer_uses_the_actual_message_width_and_reserves_a_separate_narrow_route() {
        let left = 254.;
        let right = 278.;
        let paper = 1440. - 224. - 9.;
        for span in [paper - left, paper - left - right, 620.] {
            let layout = ComposerLayout::new(reading_width(span), false, false);
            assert!(!layout.split_route);
            assert!((40.0..=48.).contains(&layout.editor_floor));
        }
        // A narrow center can occur in a desktop window with both sidebars.
        for span in [390., 408., 480.] {
            let layout = ComposerLayout::new(reading_width(span), true, false);
            assert!(layout.split_route);
            assert_eq!(layout.editor_floor, 30.);
        }
        assert_eq!(ComposerLayout::new(790., false, true).editor_floor, 76.);
    }

    #[test]
    fn narrow_composer_keeps_both_permission_boundaries_and_the_work_action() {
        let hint = question_hint(false, false, false);
        let text = question_notice(true, Some(hint), true, true, true);
        let (scope, permissions) = text.split_once('\n').unwrap();
        assert!(permissions.contains("Vault 与 CLI 另行授权"));
        assert!(permissions.contains("授权内容可发往模型"));
        assert!(scope.contains("受限模式"));
        assert!(!scope.contains("计划"));
        assert!(question_hint(true, false, true).contains("不起草共享计划"));
        let files = question_notice(true, None, true, true, false);
        assert!(files.contains("Vault") && !files.contains("CLI"));
        let plain = question_notice(true, Some(hint), false, false, false);
        assert!(!plain.contains("Vault") && !plain.contains("CLI") && plain.contains("发往模型"));
        assert_eq!(question_notice(false, Some(hint), true, false, false), hint);
        assert!(!question_notice(true, Some(hint), false, true, true).contains('\n'));
        for width in [294., 311., 364., 532., 594.] {
            assert!(!ComposerLayout::new(width, false, false).icon_only_work);
        }
    }

    #[test]
    fn action_labels_distinguish_notes_commands_questions_and_busy_drafts() {
        for (line, local, drafting, label) in [
            ("文字", true, false, "记录"),
            ("文字", false, false, "发送"),
            ("/ask 文字", false, false, "发送"),
            ("/edit 工作", true, true, "起草"),
            ("/done", true, true, "执行"),
            ("/btw 文字", false, false, "另问一句"),
        ] {
            assert_eq!(submit_label(line, local, drafting, false), label);
            assert_eq!(submit_label(line, local, drafting, true), "处理中");
        }
    }

    #[test]
    fn question_preview_never_offers_a_draft_for_text_or_unattached_questions() {
        for attach in [true, false] {
            for structured in [true, false] {
                for allow in [true, false] {
                    let hint = question_hint(attach, structured, allow);
                    assert_eq!(hint.contains("3 项"), attach && structured && allow);
                    assert!(hint.contains("会话"));
                }
            }
        }
    }

    #[test]
    fn local_notes_and_commands_remain_available_without_native_programs() {
        assert!(!unavailable_question("本地笔记", true));
        for cmd in ["/today", "/agent local", "/ask-other"] {
            assert!(!unavailable_question(cmd, true));
            assert!(!unavailable_question(cmd, false));
        }
        for line in ["/ask", " /ask --focus 提问"] {
            for local in [true, false] {
                assert_eq!(
                    unavailable_question(line, local),
                    !cfg!(target_os = "linux")
                );
            }
        }
        assert_eq!(
            unavailable_question("提问", false),
            !cfg!(target_os = "linux")
        );
    }

    #[test]
    fn draft_labels_only_describe_edits_that_join_the_plan() {
        for line in [
            "/time 10:00 11:00",
            "/edit 标题",
            "/due 2026-12-24",
            "/clear",
            "/unschedule",
        ] {
            assert!(draft_edit(line));
        }
        for line in [
            "/ask /edit 标题",
            "/add 工作",
            "/quick time 10:00 11:00",
            "/done",
            "/edit-more",
        ] {
            assert!(!draft_edit(line));
        }
    }

    #[test]
    fn switching_between_notes_and_agents_never_changes_slash_commands() {
        let text = "明天准备什么？";
        assert_eq!(
            routed(text, true, false).unwrap(),
            ComposerInput::Text(text.into())
        );
        assert_eq!(
            routed(text, false, false).unwrap().question(),
            Some(DeskAction::Ask {
                prompt: "明天准备什么？".into(),
                focus: false
            })
        );
        assert_eq!(
            routed(text, false, true).unwrap().question(),
            Some(DeskAction::Ask {
                prompt: "明天准备什么？".into(),
                focus: true
            })
        );
        for cmd in ["/done", " /review", "/ask test", "/ask --focus 核对"] {
            assert_eq!(
                routed(cmd, false, true).unwrap(),
                ComposerInput::Text(cmd.into())
            );
        }
        for line in ["--focus", " --focus test", "--focus\n说明", "--focus\t"] {
            assert!(routed(line, false, false).is_err());
        }
    }
    #[test]
    fn recovery_never_attaches_current_work_or_runs_a_pasted_command() {
        assert_eq!(restored("/ask --focus 建议", false), "建议");
        assert_eq!(restored("/ask --focus 建议", true), "/ask 建议");
        assert_eq!(restored("/ask --focus /done", false), "/ask /done");
        let nested = restored("/ask --focus --focus again", false);
        assert!(!Desk::shares_focus(&nested));
    }

    #[test]
    fn a_prompt_can_contain_more_than_one_flag() {
        assert_eq!(prompt_text("/ask --focus --focus again"), "--focus again");
        assert_eq!(prompt_text("/asking"), "/asking");
        assert_eq!(prompt_text("/ask hello world"), "hello world");
    }
}
