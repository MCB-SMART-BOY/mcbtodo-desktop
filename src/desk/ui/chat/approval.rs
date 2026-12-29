//! The workbench decides each request independently. Keep all provider input
//! plain text and the decision buttons outside the scrolling details.
mod presentation;
use super::*;
use composer::stop_button;
use mcbtodo_client::desk::AgentApproval;

const RUN_APPROVAL: &str = "Codex · MCP 单项执行";

fn approval_copy(tool: &str, project: bool) -> (&'static str, &'static str) {
    match tool {
        RUN_APPROVAL => (
            "仅允许一次",
            "允许后会立即请求写入执行记录。请核对成员与工作，结果不明时查询原回执。",
        ),
        _ if project => (
            "仅允许一次",
            "本机操作可能立即修改文件或联网。停止不会撤销已生效的操作。",
        ),
        "mcbtodo · 变更确认" => ("确认写入", "确认后会立即提交到当前 Vault。"),
        "mcbtodo · 原生 CLI" => ("仅允许一次", "结果会发往模型。写入 Vault 需另行确认。"),
        "shell" | "Codex · 运行命令" => (
            "仅允许一次",
            "会运行完整命令，可能联网。写入 Vault 需另行确认。",
        ),
        _ => (
            "仅允许一次",
            "允许后会立即运行一次，可能联网。请核对全部参数。",
        ),
    }
}

#[test]
fn last_vault_approval_discloses_the_immediate_effect() {
    let (label, warning) = approval_copy("mcbtodo · 变更确认", false);
    assert_eq!(label, "确认写入");
    assert!(warning.contains("立即提交"));
    assert!(
        approval_copy("mcbtodo · 原生 CLI", false)
            .1
            .contains("另行确认")
    );
    assert!(approval_copy("shell", false).1.contains("联网"));
    let (label, warning) = approval_copy("Codex · MCP 单项执行", true);
    assert_eq!(label, "仅允许一次");
    assert!(warning.contains("立即") && warning.contains("执行") && warning.contains("回执"));
}

fn cli_label(detail: &str) -> &'static str {
    let Ok(args) = serde_json::from_str::<serde_json::Value>(detail) else {
        return "运行原生 CLI";
    };
    match args["argv"][0].as_str() {
        Some("inbox") if args["argv"][1].as_str() == Some("file") => "整理收件",
        Some("inbox")
            if args["argv"][1].as_str() == Some("--json")
                && args["argv"].as_array().is_some_and(|v| v.len() == 2) =>
        {
            "查询收件箱"
        }
        Some("inbox") => "收件箱",
        Some("add") => "新建工作",
        Some("edit") => "工作标题",
        Some("calendar") => "查询日历",
        Some("schedule" | "move" | "unschedule") => "工作排期",
        Some("due") => "截止日期",
        Some("review" | "today" | "next") => "查看安排",
        Some("why" | "depend" | "undepend") => "工作依赖",
        Some("plan") => "共享计划",
        Some("undo") => "撤销操作",
        Some("done" | "reopen") => "工作状态",
        _ => "运行原生 CLI",
    }
}

// Summarize the workbench's own receipts. The tool row still opens the
// entire unmodified record, including the commit, request ID and arguments.
pub(super) fn tool_line<'a>(name: &'a str, detail: &'a str) -> (&'a str, String) {
    let first = detail.lines().next().unwrap_or_default();
    match name {
        "mcbtodo · 写入回执" | "mcbtodo · 无变更" | "mcbtodo · 变更确认" | "mcbtodo · 预览" =>
        {
            let first = if name == "mcbtodo · 预览" {
                detail.lines().nth(1).unwrap_or(first)
            } else {
                first
            };
            let action = first.split_once(" · ").map_or(first, |p| p.0);
            let field = |prefix: &str| {
                detail
                    .lines()
                    .find_map(|s| s.strip_prefix(prefix))
                    .and_then(|json| serde_json::from_str::<String>(json).ok())
                    .filter(|s| !s.chars().any(char::is_control))
            };
            let caption = [
                field("工作  "),
                field("新时段  ").or_else(|| field("新截止  ")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            if !caption.is_empty() {
                return (action, caption);
            }
            (
                if name == "mcbtodo · 预览" {
                    "变更预览"
                } else {
                    "Vault 变更"
                },
                first.to_owned(),
            )
        }
        "mcbtodo · 计划回执" => ("共享计划", detail.lines().nth(1).unwrap_or(first).into()),
        "mcbtodo · 原生 CLI" => ("原生 CLI", cli_label(detail).into()),
        "mcbtodo · 日历统计" => ("日历", first.into()),
        "skill" => ("读取技能", first.into()),
        "fileChange" | "Codex · 修改文件" => (
            "文件变更",
            transcript::patch::summary(detail).unwrap_or_default(),
        ),
        "mcpToolCall" => ("MCP 工具", first.into()),
        "shell" | "commandExecution" | "bash" => (
            "Shell 命令",
            presentation::shell_hint(name, detail).unwrap_or_else(|| first.to_owned()),
        ),
        _ => (name, first.to_owned()),
    }
}

#[test]
fn receipt_row_names_the_work_and_its_new_time() {
    let detail =
        "调整工作时段 · UTC\n提交 123\n请求 456\n工作  \"核对资料\"\n新时段  \"09:30–11:00\"";
    assert_eq!(
        tool_line("mcbtodo · 写入回执", detail),
        ("调整工作时段", "核对资料 · 09:30–11:00".into())
    );
    assert_eq!(
        tool_line("shell", detail),
        ("Shell 命令", "调整工作时段 · UTC".into())
    );
    assert_eq!(
        tool_line("mcbtodo · 预览", &format!("仅预览，未提交更改\n{detail}")),
        ("调整工作时段", "核对资料 · 09:30–11:00".into())
    );
}

fn heading(request: &AgentApproval) -> &str {
    match request.name.as_str() {
        "mcbtodo · 变更确认" => "核对 Vault 变更",
        "mcbtodo · 原生 CLI" => cli_label(&request.detail),
        "shell" | "commandExecution" | "Codex · 运行命令" => "运行 Shell 命令",
        "skill" => "读取技能",
        "Codex · 修改文件" => "允许修改文件？",
        other => other,
    }
}

// Show one quoted token per argument. Preserve the complete request for
// unknown fields and stdin, and don't turn argument data into shell syntax.
fn native_args(detail: &str) -> Option<String> {
    let args: serde_json::Value = serde_json::from_str(detail).ok()?;
    let values = args["argv"].as_array()?;
    if args.as_object()?.len() != 1 || values.is_empty() || !values.iter().all(|v| v.is_string()) {
        return None;
    }
    Some(format!(
        "mcbtodo  {}",
        values
            .iter()
            .map(|v| v.to_string())
            .collect::<Vec<_>>()
            .join("  ")
    ))
}

fn plain(text: &str) -> Div {
    div()
        .flex_none()
        .text_size(px(14.))
        .line_height(px(21.))
        .text_color(rgb(colors().text))
        .child(text.to_owned())
}

fn business_fields(change: &presentation::Change<'_>) -> Div {
    let mut rows = column().gap_1p5().flex_none();
    for (name, value) in &change.fields {
        let ink = match *name {
            "时段冲突" | "同时段" => colors().subtle,
            "新时段" | "新截止" => colors().accent,
            "原时段" | "原截止" => colors().muted,
            _ => colors().text,
        };
        let mut content = plain(value).flex_1().min_w_0().text_color(rgb(ink));
        if matches!(*name, "工作" | "新时段" | "新截止") {
            content = content.font_weight(FontWeight::SEMIBOLD);
        }
        rows = rows.child(
            row()
                .items_start()
                .flex_none()
                .child(
                    caption(match *name {
                        "时段冲突" => "同时段",
                        "冲突" => "并行",
                        other => other,
                    })
                    .flex_none()
                    .w(px(60.))
                    .line_height(px(21.)),
                )
                .child(content),
        );
    }
    rows
}

fn same_request(
    turn: Id,
    active: Option<Id>,
    expected: &AgentApproval,
    current: Option<&AgentApproval>,
) -> bool {
    active == Some(turn) && current == Some(expected)
}

impl Workbench {
    pub(super) fn approval_card(
        &self,
        request: AgentApproval,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = request.id;
        let Some(turn) = self.live.as_ref().filter(|l| !l.stopping).map(|l| l.id) else {
            return caption("工具请求已结束，无法再批准。");
        };
        let (accept, reminder) = approval_copy(&request.name, self.shown.agent_project().is_some());
        let write = matches!(request.name.as_str(), "mcbtodo · 变更确认" | RUN_APPROVAL);
        let change = presentation::change(&request);
        let conflicts = change.as_ref().map_or(0, |c| {
            c.fields
                .iter()
                .filter(|f| matches!(f.0, "时段冲突" | "同时段"))
                .count()
        });
        let reminder = if conflicts == 0 {
            caption(reminder)
        } else {
            caption("允许后将并行保存，其他工作保持原样。").text_color(rgb(colors().subtle))
        };
        let expanded = self.chat_panels.expanded_write == Some(id);
        let narrow = self.viewport_width() < 760.;
        let mut actions = row()
            .gap(px(if narrow { 12. } else { 9. }))
            .flex_none()
            .flex_wrap()
            .child(stop_button(cx))
            .child(div().flex_1());
        for (allow, label) in [(false, "拒绝"), (true, accept)] {
            let expected = request.clone();
            let choice = action_button(format!("choice-{id}-{allow}"), label, allow)
                .rounded(px(6.))
                .px_4()
                .h(px(if narrow { 44. } else { 32. }))
                .on_click(
                    cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                        if event.click_count() > 1 {
                            return;
                        }
                        let live = app.live.as_ref().filter(|l| !l.stopping).map(|l| l.id);
                        if !same_request(turn, live, &expected, app.shown.agent_approval().as_ref())
                            || !app.shown.answer_agent(id, allow)
                        {
                            app.error = Some("工具请求已失效或发生变化，本次选择未生效。".into());
                        } else if let Some(live) = &mut app.live {
                            live.approval = None;
                            app.chat_panels.expanded_write = None;
                            app.notice = Some(
                                if allow {
                                    "已答复仅允许此次请求，等待实际处理结果。"
                                } else {
                                    "已拒绝此次请求，等待程序结束。"
                                }
                                .into(),
                            );
                        }
                        cx.notify();
                    }),
                );

            actions = actions.child(choice);
        }

        let accent = if write {
            colors().amber
        } else {
            colors().accent
        };
        let header = row()
            .flex_none()
            .child(
                row()
                    .size(px(28.))
                    .flex_none()
                    .rounded_full()
                    .justify_center()
                    .bg(rgb(colors().card))
                    .child(icon(Icon::Lock, accent)),
            )
            .child(
                title(
                    change
                        .as_ref()
                        .map_or_else(|| heading(&request), |c| c.action),
                )
                .min_w_0()
                .text_size(px(16.)),
            )
            .child(div().flex_1())
            .child(chip(
                agent_label(self.shown.agent_name()),
                rgb(colors().subtle),
            ));
        let mut body = column()
            .id(format!("permission-{id}"))
            .overflow_scroll()
            .max_h(px((height - 254.).clamp(72., 438.)))
            .rounded_lg()
            .bg(rgb(colors().bg))
            .px_3()
            .py_2()
            .gap_1p5();
        if let Some(project) = self.shown.agent_project() {
            body = body.child(caption(format!("启动目录 · {}", project.path().display())));
        }
        let code = |text: &str| {
            plain(text)
                .font_family("Maple Mono NF CN")
                .text_size(px(13.))
        };
        let mut hint = row().flex_none().min_w_0();
        if let Some(change) = &change {
            body = body.child(business_fields(change));
            let toggle = control(format!("review-raw-{id}"))
                .h(px(24.))
                .px_0()
                .text_size(px(13.))
                .text_color(rgb(colors().accent))
                .child(icon(
                    if expanded { Icon::Down } else { Icon::Right },
                    colors().accent,
                ))
                .child(if expanded {
                    "收起原始参数"
                } else {
                    "展开原始参数"
                })
                .on_click(
                    cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                        if event.click_count() == 1
                            && app.shown.agent_approval().is_some_and(|r| r.id == id)
                        {
                            app.chat_panels.expanded_write = (!expanded).then_some(id);
                            cx.notify();
                        }
                    }),
                );
            hint = hint.child(toggle).child(div().flex_1()).child(
                caption(if expanded {
                    "上下滚动核对参数"
                } else if height < 500. {
                    "上下滚动核对差异"
                } else {
                    change.zone
                })
                .truncate(),
            );
            if expanded {
                body = body
                    .child(caption("原始参数").flex_none().pt_1())
                    .child(code(change.raw));
            }
        } else {
            if let Some(summary) = presentation::shell_hint(&request.name, &request.detail) {
                body = body.child(plain(&summary).font_weight(FontWeight::SEMIBOLD));
            }
            let tokens = (request.name == "mcbtodo · 原生 CLI")
                .then(|| native_args(&request.detail))
                .flatten();
            let preview = (!expanded)
                .then(|| transcript::patch::codex(&request.name, &request.detail, narrow))
                .flatten();
            if let Some(diff) = preview {
                body = body.child(diff);
                let expected = request.clone();
                hint = hint.child(
                    control(format!("patch-arguments-{id}"))
                        .h(px(if narrow { 44. } else { 30. }))
                        .child(icon(Icon::Code, colors().muted))
                        .child("查看原始参数")
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let live = app.live.as_ref().filter(|l| !l.stopping).map(|l| l.id);
                            if same_request(
                                turn,
                                live,
                                &expected,
                                app.shown.agent_approval().as_ref(),
                            ) {
                                app.chat_panels.expanded_write = Some(id);
                                cx.notify();
                            }
                        })),
                );
            } else if tokens.is_some() && !expanded {
                body = body.child(code(tokens.as_deref().unwrap_or_default()));
                let request = request.clone();
                hint = hint.child(
                    control(format!("show-arguments-{id}"))
                        .child("展开完整参数")
                        .on_click(cx.listener(move |app, _, _, cx| {
                            let live = app.live.as_ref().filter(|l| !l.stopping).map(|l| l.id);
                            if same_request(
                                turn,
                                live,
                                &request,
                                app.shown.agent_approval().as_ref(),
                            ) {
                                app.chat_panels.expanded_write = Some(id);
                                cx.notify();
                            }
                        })),
                );
            } else {
                body = body.child(code(&request.detail));
                if expanded {
                    let expected = request.clone();
                    hint = hint.child(
                        control(format!("collapse-arguments-{id}"))
                            .h(px(if narrow { 44. } else { 30. }))
                            .child(icon(Icon::Down, colors().muted))
                            .child("收起原始参数")
                            .on_click(cx.listener(move |app, _, _, cx| {
                                let live = app.live.as_ref().filter(|l| !l.stopping).map(|l| l.id);
                                if same_request(
                                    turn,
                                    live,
                                    &expected,
                                    app.shown.agent_approval().as_ref(),
                                ) {
                                    app.chat_panels.expanded_write = None;
                                    cx.notify();
                                }
                            })),
                    );
                } else {
                    hint = hint.child(caption("在上方滚动核对完整参数").text_size(px(12.)));
                }
            }
        }
        column()
            .flex_none()
            .rounded(px(10.))
            .bg(rgb(colors().panel))
            .border_1()
            .border_color(rgb(colors().rule))
            .px_4()
            .py_2()
            .gap_1p5()
            .child(header)
            .child(caption(format!("请求 #{id}  ·  {}", self.shown.scope_label())).truncate())
            .child(reminder.flex_none().line_height(px(18.)))
            .child(body)
            .child(hint)
            .child(actions)
    }
}

#[test]
fn only_host_write_reviews_have_separate_raw_fields() {
    let mut request = AgentApproval {
        id: 42,
        name: "mcbtodo · 变更确认".into(),
        detail: format!("核对排期\n{}\n原始参数\n[1,2]", "内容".repeat(500)),
    };
    assert!(presentation::change(&request).is_none());
    request.name = "shell".into();
    assert!(presentation::change(&request).is_none());
    assert_eq!(cli_label(r#"{"argv":["inbox","--json"]}"#), "查询收件箱");
    assert_eq!(
        native_args(r#"{"argv":["inbox","a b"]}"#).as_deref(),
        Some(r#"mcbtodo  "inbox"  "a b""#)
    );
    assert!(native_args(r#"{"argv":["add","--stdin"],"stdin":"body"}"#).is_none());
    assert_eq!(cli_label("inbox"), "运行原生 CLI");
}

#[test]
fn decisions_require_the_exact_live_request_even_without_reply_text() {
    let active = Id::new_v4();
    let request = AgentApproval {
        id: 7,
        name: "shell".into(),
        detail: "原参数".into(),
    };
    assert!(same_request(active, Some(active), &request, Some(&request)));
    assert!(!same_request(active, None, &request, Some(&request)));
    assert!(!same_request(
        active,
        Some(Id::new_v4()),
        &request,
        Some(&request)
    ));
    assert!(!same_request(active, Some(active), &request, None));
    for stale in [
        AgentApproval {
            id: 8,
            ..request.clone()
        },
        AgentApproval {
            name: "同名替换".into(),
            ..request.clone()
        },
        AgentApproval {
            detail: "新参数".into(),
            ..request.clone()
        },
    ] {
        assert!(!same_request(active, Some(active), &request, Some(&stale)));
    }
}
