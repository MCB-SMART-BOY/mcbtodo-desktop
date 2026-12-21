//! The workbench decides each request independently. Keep all provider input
//! plain text and the decision buttons outside the scrolling details.
mod presentation;
use super::*;
use composer::stop_button;
use mcbtodo_client::desk::AgentApproval;

fn approval_copy(tool: &str) -> (&'static str, &'static str) {
    match tool {
        "mcbtodo · 变更确认" => ("确认写入", "确认后会立即提交到当前 Vault。"),
        "mcbtodo · 原生 CLI" => ("仅允许这次", "结果会发往模型。写入 Vault 需另行确认。"),
        "shell" | "Codex · 运行命令" => (
            "仅允许这次",
            "会运行完整命令，可能联网。写入 Vault 需另行确认。",
        ),
        _ => (
            "仅允许这次",
            "允许后会立即运行一次，可能联网。请核对全部参数。",
        ),
    }
}

#[test]
fn last_vault_approval_discloses_the_immediate_effect() {
    let (label, warning) = approval_copy("mcbtodo · 变更确认");
    assert_eq!(label, "确认写入");
    assert!(warning.contains("立即提交"));
    assert!(approval_copy("mcbtodo · 原生 CLI").1.contains("另行确认"));
    assert!(approval_copy("shell").1.contains("联网"));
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
            "新时段" | "新截止" => colors().blue,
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

impl Workbench {
    pub(super) fn approval_card(
        &self,
        request: AgentApproval,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = request.id;
        let (accept, reminder) = approval_copy(&request.name);
        let write = request.name == "mcbtodo · 变更确认";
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
        let mut actions = row()
            .flex_none()
            .flex_wrap()
            .child(stop_button(cx))
            .child(div().flex_1());
        for (allow, label) in [(false, "拒绝"), (true, accept)] {
            let mut choice = outline(format!("choice-{id}-{allow}"))
                .rounded_full()
                .px_4()
                .h(px(35.))
                .child(label)
                .on_click(
                    cx.listener(move |app, event: &gpui_kit::ClickEvent, _, cx| {
                        if event.click_count() > 1 {
                            return;
                        }
                        if !app.shown.answer_agent(id, allow) {
                            app.error = Some("这项工具请求已结束，请核对当前状态。".into());
                        }
                        cx.notify();
                    }),
                );
            if allow {
                choice = primary(choice);
            }
            actions = actions.child(choice);
        }

        let accent = if write { colors().amber } else { colors().blue };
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
                .text_color(rgb(colors().blue))
                .child(icon(
                    if expanded { Icon::Down } else { Icon::Right },
                    colors().blue,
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
            body = body.child(code(tokens.as_deref().unwrap_or(&request.detail)));
            hint = hint.child(caption("在上方滚动核对完整参数").text_size(px(12.)));
        }
        column()
            .flex_none()
            .rounded(px(18.))
            .shadow_sm()
            .bg(rgb(colors().panel))
            .border_1()
            .border_color(rgb(colors().rule))
            .px_4()
            .py_2()
            .gap_1p5()
            .child(header)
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
