//! Real shared execution receipts, with a private X server and disposable HOME.
#![cfg(feature = "team")]
use super::*;
use chrono::Utc;
use mcbtodo_client::{
    desk::{Assignment, Desk, Performer, RunUpdate, WriteStatus},
    model::Id,
};

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn assignment_text_can_be_copied_when_the_last_work_leaves_the_scope() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "转移交接"])?;
        let _daemon = ws.start()?;
        let dest: Value = serde_json::from_str(&ws.cli(&["workspace", "scope", "接收方"])?)?;
        let home = text(&dest["created"][0])?;
        let id = ws.cli(&["add", "唯一工作", "--ids"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("F8")?;
        win.click("600", "110")?;
        win.key("F4")?;
        win.click("1180", "285")?;
        win.click("1314", "325")?;
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "1135",
            "541",
            "click",
            "1",
        ])?;
        // Keep the system selection empty until the recovery button writes it.
        let empty = win.frame()?;
        win.xdo(&["type", "--delay", "45", "SOLE456"])?;
        win.transition(&empty, "assignment entered")?;
        let filled = win.frame()?;
        ws.cli(&["workspace", "move", id.trim(), home])?;
        win.transition(&filled, "work moved out of current scope")?;
        let before = ws.cli(&["workspace", "head"])?;
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "1177",
            "836",
            "click",
            "1",
        ])?;
        poll("local assignment text", || {
            let output = win
                .tool("/usr/bin/xclip")
                .args(["-selection", "clipboard", "-out"])
                .output()?;
            Ok(output.status.success() && output.stdout == b"SOLE456")
        })?;
        win.click("1268", "836")?;
        win.click("1268", "836")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "recovery edited shared work"
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn assignment_draft_survives_selecting_another_work() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "草稿复测"])?;
        let _daemon = ws.start()?;
        ws.cli(&["add", "第一条工作"])?;
        ws.cli(&["add", "第二条工作"])?;
        let desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        let rows = &desk.view.rows;
        ensure!(rows.len() == 2);
        let first = rows[0].item.id.to_string();
        let second = rows[1].item.id.to_string();
        let read =
            |id: &str| -> Result<Value> { Ok(ws.json(&["show", id])?["rows"][0]["item"].take()) };
        let original = read(&first)?;
        let peer = read(&second)?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("F8")?;
        win.click("600", "110")?;
        win.key("F4")?;
        win.click("1180", "285")?; // Expand the executor row.
        win.click("1314", "325")?; // Assign.
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "1135",
            "541",
            "click",
            "1",
        ])?;
        win.paste("KeepDraftAAA")?;
        win.click("592", "152")?;
        // The action that previously replaced A's draft with a fresh editor
        // for B must now return to the existing editor for A.
        win.click("1314", "325")?;
        ensure!(
            read(&first)? == original && read(&second)? == peer,
            "navigation published an assignment"
        );
        win.click("1294", "613")?;
        poll("original work and unsent observer label", || {
            let result = read(&first)?;
            let assignment = &result["execution"]["assignment"];
            Ok(result["id"] == first
                && assignment["executor"] == "me"
                && assignment["observers"][0]["person"] == "KeepDraftAAA")
        })?;
        ensure!(read(&second)? == peer, "other work was modified");
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo, bubblewrap and private Xvfb; no model or connection is launched"]
fn unsaved_local_service_survives_return_escape_and_window_close() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "服务草稿"])?;
        // The editor checks executable availability but must never launch a
        // model. Keep both tabs available on machines without either CLI.
        let config = ws.paths.config_path().with_file_name("shell-agents.toml");
        let dir = config.parent().context("config directory")?;
        fs::create_dir_all(dir)?;
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        fs::write(
            &config,
            "[agents.opencode]\nprogram='/usr/bin/false'\n[agents.codex]\nprogram='/usr/bin/false'\n",
        )?;
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600))?;
        let _daemon = ws.start()?;
        let desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.native_program("opencode")?;
        let before = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("ctrl+comma")?;
        win.title("设置")?;
        win.click("328", "324")?; // Agent programs, first available local connection.
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "860",
            "273",
            "click",
            "1",
        ])?;
        win.paste("Fixture")?;
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "873",
            "429",
            "click",
            "1",
        ])?;
        win.paste("mock-model")?;
        win.key("Escape")?; // Back to the list.
        win.title("设置")?;
        win.key("Escape")?; // Leave settings with an unsaved service.
        win.title("设置")?;
        win.key("Escape")?; // Keep editing.
        // Even hidden behind another client, this draft blocks both exits.
        win.click("573", "184")?; // Codex
        win.click("1325", "827")?; // Collapse the program details.
        win.title("设置")?;
        win.key("ctrl+w")?;
        win.title("设置 · 未保存输入")?;
        win.key("Escape")?;
        win.title("设置")?;
        ensure!(desk.services("opencode")?.is_empty());
        win.click("533", "150")?; // OpenCode
        win.click("1283", "471")?; // Save without selecting this service.
        poll("explicitly saved local service", || {
            let saved = desk.services("opencode")?;
            Ok(saved.len() == 1
                && saved[0].name == "Fixture"
                && saved[0].model == "mock-model"
                && !saved[0].default)
        })?;
        // Saving clears the dirty indicator without selecting a recipient.
        win.key("Escape")?;
        win.title("设置")?;
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(ws.cli(&["workspace", "head"])? == before);
        win.quit_with("ctrl+q")?;

        // The address saved in the GUI is shared. A second client must
        // explicitly bind its own model before it has a usable service.
        let saved = desk.services("opencode")?;
        for (client, model) in [("codex", "code-model"), ("pi", "notes-model")] {
            let mut choices = desk.service_options(client)?;
            ensure!(choices.len() == 1 && desk.services(client)?.is_empty());
            let (service, peers) = choices.remove(0);
            ensure!(service.endpoint == saved[0].endpoint && service.model.is_empty());
            ensure!(peers.iter().any(|name| name == "opencode"));
            let mut draft = service.clone();
            draft.model = model.into();
            desk.save_service_binding(client, Some(&service), &draft, &peers)?;
        }
        ensure!(desk.services("opencode")? == saved);
        ensure!(desk.services("codex")?[0].model == "code-model");
        ensure!(desk.services("pi")?[0].model == "notes-model");
        ensure!(ws.cli(&["workspace", "head"])? == before);
        Ok(())
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn center_reviews_only_the_selected_work_and_attempt() -> Result<()> {
    review_pair(false)
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn center_inline_review_confirms_the_selected_pair_before_writing() -> Result<()> {
    review_pair(true)
}

fn review_pair(inline: bool) -> Result<()> {
    scenario(|ws, binary| {
        ensure!(
            std::env::var_os("MCB_SESSION").is_none(),
            "run with MCB_SESSION unset"
        );
        ws.cli(&["workspace", "init", "核对演练"])?;
        let _daemon = ws.start()?;
        let first = ws.cli(&["add", "核对交接", "--ids"])?;
        let second = ws.cli(&["add", "核对交接", "--ids"])?;
        let (first, second) = (first.trim(), second.trim());
        ensure!(first != second, "expected distinct works");
        let run = Id::new_v4();
        {
            let mut desk = Desk::open(
                &ws.paths,
                ws.paths.vault_root(),
                chrono_tz::UTC,
                Some(DATE.parse()?),
            )?;
            for id in [first, second] {
                let item = id.parse()?;
                desk.assign_work(
                    item,
                    Assignment {
                        executor: Some(Performer::Me),
                        ..Default::default()
                    },
                )?;
                desk.update_runs(vec![RunUpdate::Start {
                    item,
                    run,
                    executor: Performer::Me,
                    at: Utc::now() - chrono::Duration::minutes(1),
                }])?;
                if id == second {
                    // A separate client completes the work before execution ends.
                    ws.cli(&["done", second])?;
                    desk.refresh()?;
                }
                desk.update_runs(vec![RunUpdate::Finish {
                    item,
                    run,
                    at: Utc::now(),
                    success: true,
                    result: "已核对交接清单".into(),
                }])?;
                ensure!(
                    desk.write_status() == WriteStatus::Ready,
                    "execution write not acknowledged"
                );
            }
        }
        let work = |id: &str| -> Result<Value> {
            let mut snapshot = ws.json(&["show", id])?;
            let item = snapshot["rows"][0]["item"].take();
            ensure!(item["id"] == id, "wrong work on readback");
            Ok(item)
        };
        let untouched = work(first)?;
        let before = work(second)?;
        ensure!(
            before["execution"]["runs"][0]["status"] == "pending_review"
                && before["status"] == "completed",
            "unexpected initial work {before}"
        );
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.click("68", "726")?;
        win.xdo(&["key", "slash"])?;
        if inline {
            win.paste(&format!("工作 {second}\n执行 {run}"))?;
        } else {
            win.paste(second)?;
        }
        win.key("Return")?;
        if !inline {
            win.key("Return")?;
        }
        ensure!(
            work(first)? == untouched && work(second)? == before,
            "navigation published a write"
        );
        if inline {
            win.xdo(&[
                "mousemove",
                "--window",
                &win.window,
                "1208",
                "581",
                "click",
                "1",
            ])?;
        } else {
            win.click("1118", "610")?; // Approve from the expanded attempt.
        }
        if inline {
            win.xdo(&["type", "--delay", "45", "abc123"])?;
            win.xdo(&["key", "ctrl+a", "ctrl+c"])?;
            poll("typed review text", || {
                let output = win
                    .tool("/usr/bin/xclip")
                    .args(["-selection", "clipboard", "-out"])
                    .output()?;
                Ok(output.status.success() && output.stdout == b"abc123")
            })?;
        }
        win.paste("逐条核实交接")?;
        ensure!(
            work(second)? == before,
            "review draft was submitted before confirmation"
        );
        if inline {
            win.click("1275", "820")?;
            ensure!(
                work(second)? == before,
                "opening the final confirmation submitted the review"
            );
            win.click("1264", "830")?;
        } else {
            win.click("1298", "640")?;
        }
        poll("approval for the requested pair", || {
            let target = work(second)?;
            let attempt = &target["execution"]["runs"][0];
            Ok(target["status"] == "completed"
                && attempt["id"] == run.to_string()
                && attempt["status"] == "approved"
                && attempt["feedback"] == "逐条核实交接"
                && attempt["result"] == "已核对交接清单"
                && attempt["reviewed_by"] == attempt["started_by"])
        })?;
        ensure!(
            work(first)? == untouched,
            "same-title peer sharing the run ID was modified"
        );
        if inline {
            win.title("任务中心")?;
            // Escape must restore the workbench without discarding a draft.
            win.key("Escape")?;
        }
        win.title("工作台")?;
        win.quit_with("ctrl+q")
    })
}

fn delayed_reply_fixture(ws: &Workspace) -> Result<PathBuf> {
    let config = ws.paths.config_path().with_file_name("shell-agents.toml");
    let dir = config.parent().context("config directory")?;
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    let program = dir.join("fixture");
    fs::write(
        &program,
        r#"#!/usr/bin/bash
set -eu
dir=${0%/*}
/usr/bin/cat >> "$dir/inputs"
printf '%s\n' '{"delta":"合成"}'
while [[ ! -f "$dir/release" ]]; do /usr/bin/sleep .05; done
printf '%s\n' '{"message":"回复"}'
"#,
    )?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;
    fs::write(
        config.as_path(),
        format!(
            "[agents.fixture]\nprogram = {}\ntimeout_ms = 20000\n",
            serde_json::json!(program)
        ),
    )?;
    Ok(dir.to_owned())
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb; uses only a local reply fixture"]
fn window_only_agent_reply_requires_an_explicit_close_even_without_input() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "本窗回执"])?;
        let _daemon = ws.start()?;
        let dir = delayed_reply_fixture(ws)?;
        let mut desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.send("历史记录")?;
        let archive = chat_archive(ws)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        win.paste("/agent fixture")?;
        win.key("Return")?;
        win.title("会话")?;
        win.paste("/ask 本窗回执")?;
        win.key("Return")?;
        let inputs = dir.join("inputs");
        poll("one local fixture invocation", || Ok(inputs.exists()))?;
        // A private fixture file becomes unreadable between dispatch and
        // retirement, leaving the returned text only in the window.
        fs::write(&archive, b"unreadable test fixture")?;
        fs::write(dir.join("release"), b"")?;
        win.title("会话")?;
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.key("Escape")?;
        win.title("会话")?;
        ensure!(fs::read(&archive)? == b"unreadable test fixture");
        let sent: Value = serde_json::from_slice(&fs::read(inputs)?)?;
        ensure!(sent["prompt"] == "本窗回执", "unexpected dispatch");
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.quit_with("ctrl+d")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb; checks an unsent local fixture"]
fn background_instructions_accept_typing_and_escape_protects_the_draft() -> Result<()> {
    scenario(|ws, binary| {
        ensure!(
            std::env::var_os("MCB_SESSION").is_none(),
            "run with MCB_SESSION unset"
        );
        ws.cli(&["workspace", "init", "派发前核对"])?;
        let _daemon = ws.start()?;
        let id = ws.cli(&["add", "核对交接", "--ids"])?;
        let id = id.trim();
        let dir = delayed_reply_fixture(ws)?;
        let mut desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.assign_work(
            id.parse()?,
            Assignment {
                executor: Some(Performer::Agent("fixture".into())),
                ..Default::default()
            },
        )?;
        drop(desk);
        let before = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("F8")?;
        win.click("600", "110")?;
        win.key("F4")?;
        win.click("1176", "285")?;
        win.click("1125", "417")?;
        win.viewport("480", "380")?;
        win.click("134", "192")?;
        let empty = win.frame()?;
        win.xdo(&["type", "--delay", "50", "abc123"])?;
        win.transition(&empty, "background instruction typed without paste")?;
        win.key("Escape")?;
        win.key("Escape")?;
        // Continuing a draft must restore the caret without another click.
        win.xdo(&["type", "z"])?;
        win.xdo(&["key", "--delay", "60", "ctrl+a", "ctrl+c"])?;
        poll("background draft and caret restored", || {
            win.clipboard_matches("abc123z")
        })?;
        win.key("ctrl+q")?;
        win.title("工作台 · 未保存输入")?;
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(
            !dir.join("inputs").exists() && ws.cli(&["workspace", "head"])? == before,
            "review dispatched work"
        );
        win.key("ctrl+q")?;
        win.quit_with("ctrl+d")
    })
}

// At 1360×860 the optional context strip moves the composer, and a wrapped
// date can move the delivery action. Locate the right edge of each button
// across five rows of Window::frame. Never probe by clicking a second time.
fn question_action_y(win: &Window, rows: std::ops::Range<usize>, edge: usize) -> Result<usize> {
    let frame = win.frame()?;
    let button = rows
        .rev()
        .find(|&y| {
            (y - 2..=y + 2).all(|row| {
                let x = row * 240 + edge;
                Window::painted(&frame[x - 2..=x + 2])
            })
        })
        .context("missing action button for the timed question")?;
    Ok(button * 860 / 156)
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn timed_question_does_not_send_or_erase_the_next_draft() -> Result<()> {
    scenario(|ws, binary| {
        ensure!(
            std::env::var_os("MCB_SESSION").is_none(),
            "run with MCB_SESSION unset"
        );
        ws.cli(&["workspace", "init", "计时演练"])?;
        let _daemon = ws.start()?;
        let id = ws.cli(&["add", "核对交接", "--ids"])?;
        let id = id.trim();
        let dir = delayed_reply_fixture(ws)?;
        let mut desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.assign_work(
            id.parse()?,
            Assignment {
                executor: Some(Performer::Agent("fixture".into())),
                ..Default::default()
            },
        )?;
        drop(desk);
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        win.paste("/agent fixture")?;
        win.key("Return")?;
        win.title("会话")?;
        win.paste("/ask --focus 核对原稿")?;
        let inputs = dir.join("inputs");
        let runs = || -> Result<Value> {
            Ok(ws.json(&["show", id])?["rows"][0]["item"]["execution"]["runs"].take())
        };
        let timer = question_action_y(&win, 134..148, 227)? - 212;
        win.click("552", &timer.to_string())?;
        ensure!(
            !inputs.exists() && list(&runs()?)?.is_empty(),
            "timing started before confirmation"
        );
        win.click("622", &timer.to_string())?;
        poll("one local fixture invocation", || Ok(inputs.exists()))?;
        ensure!(
            runs()?[0]["status"] == "running",
            "dispatch before confirmed start"
        );
        // Focus the live draft using the public shortcut. If already focused,
        // a bare caret may not give a visible transition. Verify the edit below.
        win.xdo(&["key", "ctrl+l"])?;
        win.paste("/ask --focus 核对原稿")?;
        // Closing during generation must preserve the next draft and leave
        // the original dispatch active when the user chooses to keep editing.
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.key("Escape")?;
        win.title("会话 · 处理中")?;
        ensure!(
            runs()?[0]["status"] == "running",
            "cancelling window close ended the original execution"
        );
        fs::write(dir.join("release"), b"")?;
        poll("shared timed receipt", || {
            Ok(runs()?[0]["status"] == "pending_review")
        })?;
        win.title("会话")?;
        win.xdo(&["key", "--delay", "40", "End", "x", "ctrl+a", "ctrl+c"])?;
        poll(
            "new same-text draft still present after the first turn",
            || {
                let result = win
                    .tool("/usr/bin/xclip")
                    .args(["-out", "-selection", "clipboard"])
                    .output()?;
                Ok(result.status.success() && result.stdout == "/ask --focus 核对原稿x".as_bytes())
            },
        )?;
        let payload: Value = serde_json::from_slice(&fs::read(&inputs)?)?;
        ensure!(
            payload
                == serde_json::json!({"prompt":"核对原稿","date":DATE,"timezone":"UTC","focus":{"title":"核对交接","block":null,"due":null,"ready":true}}),
            "unexpected input {payload}"
        );
        let recorded = runs()?;
        let summary = text(&recorded[0]["result"])?;
        ensure!(
            list(&recorded)?.len() == 1
                && !summary.contains("合成回复")
                && !summary.contains("核对原稿"),
            "unexpected disclosure or duplicate execution"
        );
        let chat = connect::chat(ws)?;
        ensure!(
            list(&chat["messages"])?
                .iter()
                .any(|m| m["actor"] == "fixture" && m["text"] == "fixture · 合成回复"),
            "local response missing"
        );
        ensure!(
            list(&chat["messages"])?
                .iter()
                .filter(|m| m["text"] == "/ask --focus 核对原稿")
                .count()
                == 1,
            "manual second draft was sent"
        );
        // Closing with the second draft must prompt. Continue editing, then
        // explicitly remove this test-only draft before publishing an excerpt.
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.key("Escape")?;
        win.xdo(&["key", "--delay", "40", "ctrl+a", "BackSpace"])?;
        ensure!(recorded[0]["agent_delivery"] == "receipt_only");
        // Clearing the next draft collapses the work preview and changes
        // composer height. Find the receipt and its two adjacent actions
        // again, instead of reusing the old timer position.
        let mut delivery = None;
        poll("receipt with review and execution actions", || {
            let frame = win.frame()?;
            delivery = (98..130).find(|&y| {
                let row = &frame[y * 240..(y + 1) * 240];
                Window::painted(&row[92..150])
                    && Window::painted(&row[193..207])
                    && Window::painted(&row[209..222])
                    && row[154..188].iter().all(|&v| v > 230)
            });
            Ok(delivery.is_some())
        })?;
        let review = delivery.context("missing delivery action")? * 860 / 156;
        win.click("1130", &review.to_string())?;
        win.title("工作台")?;
        win.paste("已逐项核对交接清单")?;
        ensure!(runs()? == recorded, "typing a draft published it");
        let share = question_action_y(&win, 110..122, 235)?;
        win.click("1285", &share.to_string())?;
        poll("one checked summary on the original run", || {
            let current = runs()?;
            let shared = &current[0];
            Ok(list(&current)?.len() == 1
                && shared["id"] == recorded[0]["id"]
                && shared["ended"] == recorded[0]["ended"]
                && shared["agent_delivery"] == "shared"
                && shared["status"] == "pending_review"
                && shared["result"] == "已逐项核对交接清单")
        })?;
        ensure!(serde_json::from_slice::<Value>(&fs::read(&inputs)?)? == payload);
        ensure!(
            connect::chat(ws)? == chat,
            "delivery changed private messages"
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn recovery_requires_fresh_confirmation_when_device_evidence_changes() -> Result<()> {
    use mcbtodo_client::desk::BackgroundState;
    scenario(|ws, binary| {
        ensure!(
            std::env::var_os("MCB_SESSION").is_none(),
            "run with MCB_SESSION unset"
        );
        ws.cli(&["workspace", "init", "恢复演练"])?;
        let _daemon = ws.start()?;
        let id = ws.cli(&["add", "核对暂存", "--ids"])?;
        let id = id.trim();
        let item = id.parse()?;
        let run = Id::new_v4();
        let mut desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        let executor = Performer::Agent("fixture".into());
        desk.assign_work(
            item,
            Assignment {
                executor: Some(executor.clone()),
                ..Default::default()
            },
        )?;
        desk.update_runs(vec![RunUpdate::Start {
            item,
            run,
            executor,
            at: Utc::now() - chrono::Duration::minutes(1),
        }])?;
        ensure!(desk.write_status() == WriteStatus::Ready);
        let work = || -> Result<Value> { Ok(ws.json(&["show", id])?["rows"][0]["item"].take()) };
        let before = work()?;
        ensure!(before["execution"]["runs"][0]["status"] == "running");
        let rev = before["rev"].as_u64().context("missing work revision")?;
        // Simulate the private SDK worker's files in this fixture's isolated HOME.
        // No real model, credential, user session or original answer is involved.
        ws.paths.prepare_state()?;
        let c = &desk.view.cursor;
        let lock = ws.paths.state_dir().join(format!(
            "job-{}-{}-{}-{item}-{run}.lock",
            c.root,
            c.epoch,
            desk.user_id()
        ));
        let saved = lock.with_extension("result");
        ws.paths.write_state_file(&lock, b"")?;
        ws.paths
            .write_state_file(&lock.with_extension("phase"), b"finishing")?;
        ws.paths
            .write_state_file(&lock.with_extension("sent"), b"1")?;
        let at = Utc::now();
        let finish = |result| RunUpdate::Finish {
            item,
            run,
            at,
            success: true,
            result,
        };
        let mut text = "fixture · 合成\n\"清单\"\\\n".repeat(80);
        let framing = serde_json::to_vec(&finish(text.clone()))?.len();
        ensure!(framing < 4096);
        text.push_str(&"x".repeat(4096 - framing));
        let over = serde_json::to_vec(&finish(format!("{text}x")))?;
        let exact = serde_json::to_vec(&finish(text.clone()))?;
        ensure!(over.len() == 4097 && exact.len() == 4096 && text.len() < 4096);
        let error = ws
            .paths
            .write_state_file(&saved, &over)
            .expect_err("oversized state");
        ensure!(error.to_string().contains("4096 byte state limit") && !saved.try_exists()?);
        ensure!(desk.background_state(item, run)? == Some(BackgroundState::Interrupted));
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        // Xvfb can keep the old board in the top-left of the resized
        // surface. Its horizontal edge crosses y=460 and can look like a
        // stable transition. Wait for the task center label itself, testing
        // contrast along each scanline so that edge cannot count as text.
        poll("task center navigation at the resized height", || {
            let frame = win.frame()?;
            let row = 726 * 156 / 860;
            Ok(frame.as_chunks::<240>().0[row - 1..=row + 1]
                .iter()
                .any(|line| {
                    let label = &line[8..18];
                    let lo = label.iter().min().copied().unwrap_or_default();
                    let hi = label.iter().max().copied().unwrap_or_default();
                    hi.saturating_sub(lo) > 22
                }))
        })?;
        win.click("68", "726")?;
        // Synchronize on the control text, below the changing elapsed time.
        // The only evidence of a write is an independent service readback.
        let wait_for_control = |y: usize| {
            poll("recovery control", || {
                let frame = win.frame()?;
                let row = y * 156 / 860;
                let area = frame
                    .as_chunks::<240>()
                    .0
                    .iter()
                    .skip(row - 1)
                    .take(3)
                    .flat_map(|pixels| &pixels[207..221]);
                let lo = area.clone().min().copied().unwrap_or_default();
                let hi = area.max().copied().unwrap_or_default();
                Ok(hi.saturating_sub(lo) > 22)
            })
        };
        wait_for_control(455)?;
        win.click("1214", "455")?;
        ensure!(
            work()? == before,
            "opening interruption acknowledgement published a write"
        );
        let last = win.frame()?;
        // The result journal must accommodate the full UTF-8 payload and
        // JSON escaping while ordinary state stays capped at 4096 bytes.
        let mut text = "中文交付\n\"清单\"\\\n".repeat(300);
        text.push_str(&"x".repeat(8192 - text.len()));
        let encoded = serde_json::to_vec(&finish(text.clone()))?;
        ensure!(text.len() == 8192 && encoded.len() > 8192);
        let mut journal = tempfile::NamedTempFile::new_in(saved.parent().unwrap())?;
        journal.write_all(&encoded)?;
        journal.as_file().sync_all()?;
        journal.persist_noclobber(&saved)?;
        ensure!(desk.background_state(item, run)? == Some(BackgroundState::ResultSaved));
        win.transition_from(&last, 240 * 65, "new staged result")?;
        wait_for_control(439)?;
        win.click("1214", "439")?;
        ensure!(
            work()? == before,
            "changing from interruption to result kept a stale confirmation"
        );
        wait_for_control(726)?;
        win.key("Escape")?;
        wait_for_control(439)?;
        win.click("1214", "439")?;
        ensure!(
            work()? == before && saved.try_exists()?,
            "cancelling confirmation published a write"
        );
        wait_for_control(726)?;
        // A peer's unrelated write changes the last observed cursor. Do not
        // revive the old confirmation after the next successful device poll.
        let armed = win.frame()?;
        ws.cli(&["add", "另一条工作"])?;
        win.transition_from(&armed, 240 * 65, "another client's workspace update")?;
        wait_for_control(439)?;
        win.click("1214", "439")?;
        ensure!(
            work()? == before && saved.try_exists()?,
            "shared update kept a stale confirmation"
        );
        wait_for_control(726)?;
        win.click("1214", "726")?;
        poll("one verified recovery of the exact staged result", || {
            let target = work()?;
            let runs = list(&target["execution"]["runs"])?;
            Ok(runs.len() == 1
                && runs[0]["id"] == run.to_string()
                && runs[0]["status"] == "pending_review"
                && runs[0]["result"] == text
                && target["rev"].as_u64() == Some(rev + 1)
                && !saved.try_exists()?)
        })?;
        win.title("工作台")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb; no model or account"]
fn timed_question_stops_a_confirmed_run_if_launch_cannot_send() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "未发送演练"])?;
        let _daemon = ws.start()?;
        let id = ws.cli(&["add", "核对启动", "--ids"])?;
        let id = id.trim();
        let dir = delayed_reply_fixture(ws)?;
        // Permission checks pass, but a missing interpreter prevents spawn.
        fs::write(dir.join("fixture"), b"#!/missing/interpreter\nexit 1\n")?;
        let mut desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.assign_work(
            id.parse()?,
            Assignment {
                executor: Some(Performer::Agent("fixture".into())),
                ..Default::default()
            },
        )?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        win.paste("/agent fixture")?;
        win.key("Return")?;
        win.title("会话")?;
        win.paste("/ask --focus 私人问题")?;
        let timer = question_action_y(&win, 134..148, 227)? - 212;
        win.click("552", &timer.to_string())?;
        win.click("622", &timer.to_string())?;
        poll("definitely unsent run stopped without disclosure", || {
            let runs = ws.json(&["show", id])?["rows"][0]["item"]["execution"]["runs"].take();
            Ok(list(&runs)?.len() == 1
                && runs[0]["status"] == "stopped"
                && !runs[0].to_string().contains("私人问题"))
        })?;
        ensure!(!dir.join("inputs").exists());
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb; uses only a local reply fixture"]
fn long_question_updates_the_task_center_before_the_reply_arrives() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "只读刷新演练"])?;
        let _daemon = ws.start()?;
        let id = ws.cli(&["add", "其他窗口登记的执行", "--ids"])?;
        let item = id.trim().parse()?;
        let mut desk = Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.assign_work(
            item,
            Assignment {
                executor: Some(Performer::Me),
                ..Default::default()
            },
        )?;
        let dir = delayed_reply_fixture(ws)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        win.paste("/agent fixture")?;
        win.key("Return")?;
        win.title("会话")?;
        win.paste("/ask 继续生成")?;
        win.key("Return")?;
        poll("delayed question", || Ok(dir.join("inputs").exists()))?;
        win.click("68", "726")?;
        let before = win.frame()?;
        let run = Id::new_v4();
        desk.update_runs(vec![RunUpdate::Start {
            item,
            run,
            executor: Performer::Me,
            at: Utc::now(),
        }])?;
        desk.update_runs(vec![RunUpdate::Finish {
            item,
            run,
            success: true,
            at: Utc::now(),
            result: "另一窗口已交付".into(),
        }])?;
        poll(
            "center repainted from the peer's run while still generating",
            || {
                let current = win.frame()?;
                // A changed row in the overlay, excluding chat input and sidebar.
                Ok((22..34)
                    .flat_map(|y| (41..234).map(move |x| y * 240 + x))
                    .filter(|&n| before[n].abs_diff(current[n]) > 5)
                    .count()
                    > 80)
            },
        )?;
        win.title("任务中心 · 处理中")?;
        win.key("Escape")?;
        win.title("会话 · 处理中")?;
        fs::write(dir.join("release"), b"")?;
        win.title("会话")?;
        let chat = connect::chat(ws)?;
        ensure!(
            list(&chat["messages"])?
                .iter()
                .any(|m| m["text"] == "fixture · 合成回复")
        );
        ensure!(fs::read_to_string(dir.join("inputs"))?.lines().count() == 1);
        win.quit_with("ctrl+q")
    })
}
