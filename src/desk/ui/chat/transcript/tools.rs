//! Contiguous grouping adapted from e-agent b5b6c93,
//! crates/e-native-ui/src/content/activity.rs (group_len).
//! Copyright (c) 2026 Koiro(gloridifice), MIT. See THIRD-PARTY-NOTICES.md.
use super::*;

// Never bury a write receipt, ambiguity, a command with no verified exit
// status, or any unfinished / failed request among routine steps.
fn routine(t: &Tool) -> bool {
    t.status == "completed"
        && !t.name.starts_with("mcbtodo · ")
        && !matches!(
            t.name.as_str(),
            "shell"
                | "commandExecution"
                | "bash"
                | "fileChange"
                | "Codex · 修改文件"
                | "Codex · MCP 单项执行"
        )
}
fn group_len(tools: &[Tool]) -> usize {
    let Some(first) = tools.first() else { return 0 };
    if !routine(first) {
        return 1;
    }
    1 + tools[1..]
        .iter()
        .take(31)
        .take_while(|t| routine(t))
        .count()
}
impl Workbench {
    pub(super) fn tool_blocks(&self, i: usize, tools: &[Tool], cx: &mut Context<Self>) -> Vec<Div> {
        let mut blocks = Vec::new();
        let group = !self.chat_details && !self.chat_options.expand_tools;
        let mut start = 0;
        while start < tools.len() {
            let count = if group { group_len(&tools[start..]) } else { 1 };
            let mut show = true;
            if count > 1 {
                let key = (i, tools[start].id.clone());
                show = self.chat_panels.transcript.groups.contains(&key);
                let id = self.shown.conversation_id();
                let scope = self.shown.scope;
                let button = control(format!("tool-group-{i}-{start}"))
                    .h(px(if self.viewport_width() < 600. {
                        44.
                    } else {
                        35.
                    }))
                    .px_2()
                    .gap_1p5()
                    .child(icon(Icon::Command, colors().muted))
                    .child(caption(format!("已完成 {count} 个步骤")))
                    .child(icon(
                        if show { Icon::Down } else { Icon::Right },
                        colors().muted,
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.read_denied
                            || app.shown.scope != scope
                            || app.shown.conversation_id() != id
                        {
                            return;
                        }
                        let groups = &mut app.chat_panels.transcript.groups;
                        if !groups.remove(&key) {
                            groups.insert(key.clone());
                        }
                        cx.notify()
                    }));
                blocks.push(row().child(button));
            }
            if show {
                for (k, t) in tools[start..start + count].iter().enumerate() {
                    blocks.push(self.tool_activity(i, start + k, t, cx));
                }
            }
            start += count;
        }
        blocks
    }

    fn tool_activity(&self, i: usize, index: usize, tool: &Tool, cx: &mut Context<Self>) -> Div {
        let (label, color, symbol) = tool_status(&tool.name, &tool.status);
        let key = (self.shown.conversation_id(), i, tool.id.clone());
        let scope = self.shown.scope;
        let open = self.chat_details
            || (self.chat_options.expand_tools ^ self.tool_overrides.contains(&key));
        let (name, summary) = if self.chat_details {
            (tool.name.as_str(), String::new())
        } else {
            approval::tool_line(&tool.name, &tool.detail)
        };
        let mut header = control(format!("tool-row-{i}-{index}"))
            .h(px(if self.viewport_width() < 600. {
                44.
            } else {
                35.
            }))
            .w_full()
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
        if !self.chat_details && !tool.detail.is_empty() {
            header = header
                .child(icon(
                    if open { Icon::Down } else { Icon::Right },
                    colors().muted,
                ))
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.read_denied
                        || app.shown.conversation_id() != key.0
                        || app.shown.scope != scope
                    {
                        return;
                    }
                    if !app.tool_overrides.remove(&key) {
                        app.tool_overrides.insert(key.clone());
                    }
                    app.chat_panels.transcript.preview = Some((i, key.2.clone()));
                    cx.notify()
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
        if open && !tool.detail.is_empty() {
            section = section.child(output(format!("tool-output-{i}-{index}"), tool));
        }
        section
    }

    pub(in crate::desk::ui::chat) fn transcript_detail(
        &self,
        _cx: &mut Context<Self>,
    ) -> Option<Div> {
        if self.read_denied || self.page != Page::Chat {
            return None;
        }
        let state = &self.chat_panels.transcript;
        let tool = state
            .preview
            .as_ref()
            .and_then(|(i, id)| {
                let m = if *i < self.shown.messages.len() {
                    self.shown.messages.get(*i)
                } else if *i == self.shown.messages.len() + 1 {
                    self.live.as_ref()?.message.as_ref()
                } else {
                    None
                };
                m?.tools.iter().find(|t| t.id == *id)
            })
            .or_else(|| {
                self.live
                    .as_ref()?
                    .message
                    .as_ref()?
                    .tools
                    .iter()
                    .rev()
                    .find(|t| !t.detail.is_empty())
            })?;
        let (label, ink, _) = tool_status(&tool.name, &tool.status);
        Some(
            // The outer context rail scrolls. Let it measure the actual height
            // of the preview; shrinking this column overlaps the work and
            // plan rows below it when the rail already contains disclosures.
            column()
                .flex_none()
                .w_full()
                .gap_1p5()
                .child(
                    row()
                        .flex_none()
                        .min_w_0()
                        .child(
                            caption(approval::tool_line(&tool.name, &tool.detail).0.to_owned())
                                .min_w_0()
                                .flex_1()
                                .truncate(),
                        )
                        .child(caption(label).text_color(rgb(ink))),
                )
                .child(output("chat-tool-preview".into(), tool)),
        )
    }
}

fn output(key: String, tool: &Tool) -> Stateful<Div> {
    let mut box_ = column()
        .id(key)
        .flex_none()
        .overflow_scroll()
        .max_h(px(196.))
        .px_2()
        .pb_2()
        .gap_1()
        .text_size(px(13.))
        .line_height(px(20.))
        .font_family("Maple Mono NF CN");
    if let Some(preview) = super::patch::codex(&tool.name, &tool.detail, true) {
        box_ = box_
            .child(preview)
            .child(caption("原始参数"))
            .child(tool.detail.clone());
    } else if let Some(lines) = super::patch::unified(&tool.detail) {
        box_ = box_.child(lines);
    } else {
        box_ = box_.child(tool.detail.clone());
    }
    box_
}

#[test]
fn never_hide_failed_pending_writes_or_unknown_outcomes() {
    let mut tools = vec![
        Tool {
            id: "i".into(),
            name: "read".into(),
            status: "completed".into(),
            detail: String::new()
        };
        43
    ];
    assert_eq!(group_len(&tools), 32);
    for status in [
        "failed",
        "pending",
        "unknown",
        "denied",
        "rejected",
        "cancelled",
        "running",
        "custom",
    ] {
        tools[2].status = status.into();
        assert_eq!(group_len(&tools), 2, "{status}");
        assert_eq!(group_len(&tools[2..]), 1);
    }
    tools[2].status = "completed".into();
    for name in [
        "mcbtodo · 写入回执",
        "Codex · 修改文件",
        "mcbtodo · 预览",
        "shell",
        "commandExecution",
        "fileChange",
    ] {
        tools[2].name = name.into();
        assert_eq!(group_len(&tools), 2, "{name}");
    }
    assert_eq!(group_len(&[]), 0);
}
