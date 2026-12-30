//! Real desktop and provider processes, disposable settings and loopback replies.
use super::*;

pub(crate) fn connect(bin_dir: &Path, gui: &Path) -> Result<()> {
    let scratch = private_dir()?;
    let endpoint = native::replay()?;
    for name in ["codex", "opencode"] {
        let ws = Workspace::new(bin_dir, &scratch.path().join(name))?;
        let (profile, original) = native::fixture(&ws, name, &endpoint)?;
        ws.cli(&["workspace", "init", "我的工作"])?;
        let _daemon = ws.start()?;
        let head = ws.cli(&["workspace", "head"])?;
        let win = Window::open(&ws, gui, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        // Xvfb can resize before GPUI lays out the larger agenda. Wait for
        // the connection label itself at its final position below New Work.
        poll("connection link in the resized agenda", || {
            let frame = win.frame()?;
            Ok(frame.as_chunks::<240>().0[102..105]
                .iter()
                .any(|row| Window::painted(&row[122..156])))
        })?;
        win.click("790", "570")?;
        connect_existing(&win, name)?;
        let default_saved = || -> Result<bool> {
            // Paired SDK keeps the program default in the per-user pool.
            if let Some(dir) = ws.paths.config_path().parent().filter(|p| p.exists()) {
                for e in fs::read_dir(dir)?.flatten() {
                    let file = e.file_name();
                    let file = file.to_string_lossy();
                    if file.starts_with("model-services-") && file.ends_with(".json") {
                        let pool: Value = serde_json::from_slice(&fs::read(e.path())?)?;
                        if pool["existing"][name].is_string() {
                            return Ok(true);
                        }
                    }
                }
            }
            Ok(fs::read_dir(ws.paths.state_dir())?.flatten().any(|e| {
                let file = e.file_name();
                let path = file.to_string_lossy();
                path.starts_with("services-") && path.ends_with(&format!("-{name}.json"))
            }))
        };
        ensure!(!default_saved()?, "one-off connection changed the default");
        win.paste("personal-probe")?;
        let model = native::primary(name);
        send_draft(&win, "personal-probe", model)?;
        if name == "opencode" {
            let original_chat = chat(&ws)?;
            // Selection changes the next destination, never the draft or the archive.
            win.paste("personal-probe 继续")?;
            win.key("ctrl+comma")?;
            win.title("设置")?;
            win.key("Escape")?;
            win.title("会话")?;
            win.key("ctrl+shift+m")?;
            win.paste("27b")?;
            win.key("Return")?;
            win.title("会话")?;
            ensure!(
                chat(&ws)? == original_chat,
                "model selection wrote a message"
            );
            send_draft(&win, "personal-probe 继续", native::SECONDARY)?;
            let original_messages = chat(&ws)?["messages"].clone();

            // A new conversation starts disconnected. Reconnecting takes
            // the configured default, while the first keeps its own choice.
            win.key("ctrl+n")?;
            win.title("会话")?;
            win.key("ctrl+shift+m")?;
            connect_existing(&win, name)?;
            win.paste("personal-probe 新会话")?;
            send_draft(&win, "personal-probe 新会话", model)?;
            ensure!(chat(&ws)?["id"] != original_chat["id"]);
            // A non-default row in Settings also binds only this conversation.
            win.paste("personal-probe 设置")?;
            win.key("ctrl+comma")?;
            win.title("设置")?;
            win.key("ctrl+f")?;
            win.paste("27b")?;
            win.key("Return")?; // locate the model without sending or activating
            ensure!(!default_saved()?, "a settings search changed the default");
            win.click("840", "425")?;
            poll("explicitly saved default", default_saved)?;
            connect_existing(&win, name)?;
            send_draft(&win, "personal-probe 设置", native::SECONDARY)?;
            // Switch by recent identity, independent of grouping and pinned rows.
            win.key("ctrl+alt+r")?;
            win.title("会话")?;
            poll("selected original conversation", || {
                Ok(chat(&ws)?["id"] == original_chat["id"])
            })?;
            ensure!(
                chat(&ws)?["messages"] == original_messages,
                "switching back did not restore the original conversation history"
            );
            win.paste("personal-probe 切回")?;
            send_draft(&win, "personal-probe 切回", native::SECONDARY)?;
            ensure!(chat(&ws)?["id"] == original_chat["id"]);
            println!(
                "OpenCode: draft survived model selection, conversations kept independent models"
            );
        }
        ensure!(
            ws.cli(&["workspace", "head"])? == head && fs::read_to_string(&profile)? == original,
            "chat changed work or personal configuration"
        );
        let project = ws.paths.home_dir().join("Film festival");
        let config = native::project_fixture(&profile, &project, name, &endpoint)?;
        let previous = chat(&ws)?;
        win.key("ctrl+shift+o")?;
        win.title("选择项目")?;
        win.paste(project.to_str().context("project path")?)?;
        win.key("Return")?;
        win.title("核对项目")?;
        win.key("ctrl+Return")?;
        win.title("会话")?;
        ensure!(
            chat(&ws)? == previous,
            "selecting a project wrote to history"
        );
        win.paste("native-project-probe")?;
        win.key("Return")?;
        poll_for("received the project rule", Duration::from_secs(15), || {
            let archive = chat(&ws)?;
            let [.., ask, reply] = list(&archive["messages"])? else {
                return Ok(false);
            };
            Ok(ask["user"] == true
                && ask["text"] == "/ask native-project-probe"
                && reply["user"] == false
                && reply["text"]
                    .as_str()
                    .is_some_and(|s| s.ends_with("Found project rule")))
        })?;
        win.title("会话")?;
        ensure!(
            fs::read_to_string(profile)? == config && ws.cli(&["workspace", "head"])? == head,
            "native project changed the profile or shared work"
        );
        println!("{name}: loopback model read the chosen project rule");
        win.quit_with("ctrl+q")?;
        println!("{name}: desktop connected from the empty agenda and received first reply");
    }
    Ok(())
}

fn connect_existing(win: &Window, name: &str) -> Result<()> {
    win.title("设置")?;
    // The only configured provider is selected. No separate model setup.
    // Actions follow the model list. OpenCode has one more 34px row.
    win.click("1280", if name == "codex" { "391" } else { "425" })?;
    win.title("会话")
}

pub(super) fn chat(ws: &Workspace) -> Result<Value> {
    for entry in fs::read_dir(ws.paths.state_dir())? {
        let path = entry?.path();
        if path
            .file_name()
            .is_some_and(|s| s.to_string_lossy().starts_with("chats-"))
            && path.extension().is_some_and(|e| e == "json")
        {
            let mut archive: Value = serde_json::from_slice(&fs::read(path)?)?;
            return Ok(archive["entries"][0].take());
        }
    }
    Ok(Value::Null)
}

// The replay server echoes the model from the actual request. Match the
// question and its answer together so an earlier reply cannot pass the test.
fn send_draft(win: &Window, prompt: &str, model: &str) -> Result<()> {
    win.key("Return")?;
    let question = format!("/ask {prompt}");
    let answer = format!("仅限对话 · {model}");
    poll(&format!("desktop reply from {model}"), || {
        let current = chat(win.ws)?;
        let Some(messages) = current["messages"].as_array() else {
            return Ok(false);
        };
        let [.., ask, reply] = messages.as_slice() else {
            return Ok(false);
        };
        if ask["text"] != question || !current["pending"].is_null() {
            return Ok(false);
        }
        ensure!(
            ask["user"] == true
                && reply["user"] == false
                && reply["text"].as_str().is_some_and(|s| s.ends_with(&answer))
                && reply["model"] == model
                && current["last_model"]["label"] == format!("sample/{model}"),
            "expected confirmed model {model} in reply and conversation hint"
        );
        Ok(true)
    })?;
    win.title("会话")
}

#[test]
#[ignore = "requires paired runtime, Xvfb and xclip"]
fn choosing_a_project_cannot_send_a_draft_or_substitute_another_directory() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "本机项目"])?;
        let _resident = ws.start()?;
        let head = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        let draft = "留在输入框中的草稿";
        win.paste(draft)?;
        let original = chat(ws)?;
        win.key("ctrl+shift+o")?;
        win.title("选择项目")?;
        win.paste("项目目录不可用")?;
        // A focused field accepting paste and Enter can still swallow
        // ordinary typing when an overlay intercepts key-down.
        win.xdo(&["key", "--delay", "40", "End", "x", "ctrl+a", "ctrl+c"])?;
        poll("typed path and pasted text both reached the field", || {
            win.clipboard_matches("项目目录不可用x")
        })?;
        win.key("Return")?;
        win.title("请检查项目")?;
        win.key("Escape")?;
        win.title("会话")?;
        ensure!(
            chat(ws)? == original,
            "project selection changed the conversation"
        );
        win.key("Return")?;
        poll("only the original local draft was recorded", || {
            Ok(chat(ws)?["messages"].as_array().is_some_and(|messages| {
                messages
                    .iter()
                    .any(|m| m["user"] == true && m["text"] == draft)
                    && !messages.iter().any(|m| m["text"] == "项目目录不可用")
            }))
        })?;
        ensure!(ws.cli(&["workspace", "head"])? == head);
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires paired runtime, Xvfb, rustc and xclip"]
fn a_local_project_starts_in_the_reviewed_directory_only_after_send() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "影展准备"])?;
        let _resident = ws.start()?;
        let head = ws.cli(&["workspace", "head"])?;
        let home = ws.paths.home_dir();
        let project = project_peer(home)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.paste("check-project")?;
        choose_project(&win, &project)?;
        let start = home.join("thread.json");
        ensure!(
            !home.join("started").exists(),
            "selection started a process"
        );
        win.key("Return")?;
        poll("project handshake", || Ok(start.exists()))?;
        let request: Value = serde_json::from_slice(&fs::read(&start)?)?;
        ensure!(
            request["method"] == "thread/start"
                && request["params"]["cwd"] == project.to_str().unwrap()
        );
        for key in [
            "sandbox",
            "approvalPolicy",
            "config",
            "baseInstructions",
            "dynamicTools",
        ] {
            ensure!(
                request["params"].get(key).is_none(),
                "desktop overrode {key}"
            );
        }
        poll("project reply in conversation", || {
            Ok(chat(ws)?["messages"].as_array().is_some_and(|m| {
                m.last().is_some_and(|reply| {
                    reply["user"] == false
                        && reply["text"]
                            .as_str()
                            .is_some_and(|s| s.ends_with("Project verified"))
                })
            }))
        })?;
        let turn: Value = serde_json::from_slice(&fs::read(home.join("turn.json"))?)?;
        ensure!(
            turn["method"] == "turn/start"
                && turn["params"]["input"]
                    .to_string()
                    .contains("check-project")
        );
        ensure!(
            !chat(ws)?.to_string().contains("影展 演练"),
            "persisted project path"
        );
        win.title("会话")?;
        // An identical pathname must not transfer authority to a new directory.
        fs::rename(&project, home.join("previous"))?;
        fs::create_dir(&project)?;
        fs::remove_file(home.join("started"))?;
        win.paste("wrong-directory")?;
        win.key("Return")?;
        win.title("会话 · 需处理")?;
        ensure!(
            !home.join("started").exists(),
            "replaced directory launched a process"
        );
        win.key("ctrl+n")?;
        win.title("会话")?;
        win.paste("only a note")?;
        win.key("Return")?;
        poll("new conversation uses local notes", || {
            Ok(chat(ws)?["messages"]
                .as_array()
                .is_some_and(|m| m.iter().any(|line| line["text"] == "only a note")))
        })?;
        ensure!(ws.cli(&["workspace", "head"])? == head);
        win.quit_with("ctrl+q")
    })
}

fn project_peer(home: &Path) -> Result<PathBuf> {
    let project = home.join("影展 演练");
    fs::create_dir(&project)?;
    fs::write(project.join("AGENTS.md"), "synthetic-project")?;
    fs::create_dir(home.join(".codex"))?;
    fs::write(home.join(".codex/marker"), "native")?;
    let bin = home.join("bin");
    fs::create_dir(&bin)?;
    let probe = bin.join("project-probe");
    fs::write(&probe, "#!/bin/sh\nexit 0\n")?;
    fs::set_permissions(&probe, fs::Permissions::from_mode(0o700))?;
    build_fixture(include_str!("../fixtures/project.rs"), &bin.join("codex"))?;
    Ok(project)
}

fn choose_project(win: &Window, project: &Path) -> Result<()> {
    win.key("ctrl+shift+o")?;
    win.title("选择项目")?;
    win.paste(project.to_str().context("valid path")?)?;
    win.key("Return")?;
    win.title("核对项目")?;
    win.key("ctrl+Return")?;
    win.title("会话")?;
    Ok(())
}

// A bare @ opens inline suggestions. Let the asynchronous project entries
// settle, then wrap from the first suggestion to “浏览全部材料…”. A changed
// recipient can leave that as the only row, so Up need not repaint anything.
fn browse_project_materials(win: &Window, draft: &str) -> Result<()> {
    let before = win.frame()?;
    win.paste(&format!("{draft} @"))?;
    win.settled_frame(&before, 0, "project material suggestions", true)?;
    win.xdo(&["key", "--delay", "30", "Up"])?;
    win.key("Tab")
}

// This dialog fits the available project items. Locate its filled footer
// in the actual 1360 × 860 frame so that an extra line in the folder name
// or the appearance of a selected item does not move a click off the row.
fn project_material_footer(win: &Window) -> Result<usize> {
    let mut point = None;
    poll("project material footer", || {
        let frame = win.frame()?;
        let rows = frame.as_chunks::<240>().0;
        point = (98..135).find(|&y| {
            rows[y - 2..=y + 2].iter().all(|line| {
                line[146..154].iter().filter(|&&v| v < 188).count() >= 6 && line[156] > 215
            })
        });
        Ok(point.is_some())
    })?;
    Ok(point.context("missing material footer")? * 860 / 156)
}

fn pick_project_work(win: &Window) -> Result<()> {
    // Exactly one work item and no other materials in these fixtures.
    let row = project_material_footer(win)?
        .checked_sub(127)
        .context("missing project work row")?;
    win.click("642", &row.to_string())
}

#[test]
#[ignore = "requires paired runtime, Xvfb, rustc and xclip"]
fn a_project_only_receives_the_reviewed_work_and_stops_on_escape() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "影展分工"])?;
        let _resident = ws.start()?;
        ws.cli(&["add", "核对字幕时间轴", "--ids"])?;
        let before = ws.cli(&["workspace", "head"])?;
        let home = ws.paths.home_dir();
        let project = project_peer(home)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        choose_project(&win, &project)?;
        win.paste("/ask --focus stopped-turn")?;
        win.key("Return")?;
        let marker = home.join("running");
        poll(
            "application dispatched focused work",
            || Ok(marker.exists()),
        )?;
        win.title("会话 · 处理中")?;
        let turn: Value = serde_json::from_slice(&fs::read(home.join("turn.json"))?)?;
        let input = turn["params"]["input"].to_string();
        ensure!(input.contains("stopped-turn") && input.contains("核对字幕时间轴"));
        let pid = fs::read_to_string(home.join("started"))?.parse::<u32>()?;
        let process = PathBuf::from(format!("/proc/{pid}"));
        ensure!(process.exists(), "fixture exited before stop");
        win.key("Escape")?;
        poll("project process stopped", || Ok(!process.exists()))?;
        win.title("会话 · 需处理")?;
        ensure!(fs::read_to_string(home.join("launches"))? == "one\n");
        ensure!(ws.cli(&["workspace", "head"])? == before);
        close_unresolved(win)
    })
}

#[test]
#[ignore = "requires paired runtime, Xvfb, rustc and xclip"]
fn a_project_reselection_needs_another_material_review() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "影展材料"])?;
        let _resident = ws.start()?;
        ws.cli(&["add", "核对片序", "--ids"])?;
        let home = ws.paths.home_dir();
        let project = project_peer(home)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        choose_project(&win, &project)?;
        browse_project_materials(&win, "with-material")?;
        pick_project_work(&win)?;
        win.key("Escape")?;
        // Re-approve the prefilled directory without editing the name.
        win.key("ctrl+shift+o")?;
        win.title("选择项目")?;
        win.key("Return")?;
        win.title("核对项目")?;
        win.key("ctrl+Return")?;
        win.title("会话")?;
        win.key("Return")?;
        win.title("会话 · 需处理")?;
        ensure!(
            !home.join("started").exists(),
            "material followed a re-selected project"
        );
        browse_project_materials(&win, "with-material")?;
        let footer = project_material_footer(&win)?;
        win.click("830", &footer.to_string())?;
        win.key("Return")?;
        poll("explicitly re-approved material", || {
            Ok(home.join("turn.json").exists())
        })?;
        let turn: Value = serde_json::from_slice(&fs::read(home.join("turn.json"))?)?;
        let input = turn["params"]["input"].to_string();
        ensure!(input.contains("with-material") && input.contains("【工作 · 核对片序】"));
        win.title("会话")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires paired runtime, Xvfb, rustc and xclip"]
fn project_rejects_a_changed_material_even_when_the_title_is_restored() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "影展材料"])?;
        let _resident = ws.start()?;
        let id = ws.cli(&["add", "核对片序", "--ids"])?;
        let id = id.trim();
        let home = ws.paths.home_dir();
        let project = project_peer(home)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        choose_project(&win, &project)?;
        browse_project_materials(&win, "stale-material")?;
        pick_project_work(&win)?;
        for name in ["复核全部初选候选影片和未完成片序记录", "核对片序"] {
            let before = win.frame()?;
            ws.cli(&["edit", id, name])?;
            win.transition(&before, "focused work title changed in another client")?;
        }
        win.key("Escape")?;
        // The title and selected excerpt match again, but the revision differs.
        win.title("会话")?;
        win.key("Return")?;
        win.title("会话 · 需处理")?;
        ensure!(
            !home.join("started").exists(),
            "dispatched a different revision"
        );
        Ok(())
    })
}

// A provider may have acted before a stop or rejection. An unresolved
// receipt must block immediate exit, even with an empty editor.
fn close_unresolved(win: Window<'_>) -> Result<()> {
    win.key("ctrl+q")?;
    win.title("会话 · 未保存输入")?;
    win.quit_with("ctrl+d")
}

// Window::frame downsamples the 1360 × 860 window to 240 × 156. Look
// for the filled ~100 × 32 primary control with light margins on each
// side and the separate two-character decline label to its left.
fn approval_pair(frame: &[u8], decline: bool) -> Option<(usize, usize)> {
    let rows = frame.as_chunks::<240>().0;
    for y in (96..146).rev() {
        let band = &rows[y - 2..=y + 2];
        for x in 138..220 {
            if band.iter().all(|row| {
                row[x - 10] > 215
                    && row[x + 10] > 215
                    && row[x - 8..=x + 8].iter().filter(|&&v| v < 210).count() >= 15
            }) && band.iter().any(|row| Window::painted(&row[x - 19..x - 13]))
            {
                let center = if decline { x - 16 } else { x };
                return Some((center * 1360 / 240, y * 860 / 156));
            }
        }
    }
    None
}

#[test]
#[ignore = "requires paired runtime, Xvfb, rustc and xclip"]
fn project_approval_reaches_only_the_current_request() -> Result<()> {
    for expected in ["decline", "accept"] {
        scenario(|ws, binary| {
            ws.cli(&["workspace", "init", "审批演练"])?;
            let _resident = ws.start()?;
            let home = ws.paths.home_dir();
            let project = project_peer(home)?;
            let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
            win.title("会话")?;
            win.viewport("1360", "860")?;
            choose_project(&win, &project)?;
            win.paste("approve-turn")?;
            win.key("Return")?;
            win.title("会话 · 处理中")?;
            if expected == "decline" {
                // Back closes one layer at a time. It must not fall through
                // to stop the turn while a question is waiting for approval.
                win.key("ctrl+shift+f")?;
                win.key("ctrl+f")?;
                win.key("Escape")?;
                win.key("Escape")?;
                win.title("会话 · 处理中")?;
                win.key("F4")?;
                win.key("Escape")?;
                win.title("会话 · 处理中")?;
            }
            // The project path wraps, and the context pane can be pinned or
            // hidden. Require both adjacent actions in the live light frame.
            let mut point = None;
            poll("visible single-use approval and decline", || {
                point = approval_pair(&win.frame()?, expected == "decline");
                Ok(point.is_some())
            })?;
            let (x, y) = point.context("approval buttons disappeared")?;
            let receipt = home.join("decision");
            win.title("会话 · 处理中")?;
            ensure!(!receipt.exists());
            win.click(&x.to_string(), &y.to_string())?;
            poll("approval reached program", || Ok(receipt.exists()))?;
            let message: Value = serde_json::from_slice(&fs::read(receipt)?)?;
            ensure!(message["id"] == 7 && message["result"]["decision"] == expected);
            if expected == "decline" {
                win.title("会话 · 需处理")?;
                close_unresolved(win)
            } else {
                win.title("会话")?;
                win.quit_with("ctrl+q")
            }
        })?;
    }
    Ok(())
}

#[test]
#[ignore = "requires paired runtime, Xvfb, rustc and xclip"]
fn changed_project_cannot_receive_a_previous_attachment() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "两个项目"])?;
        let _resident = ws.start()?;
        ws.cli(&["add", "核对片序", "--ids"])?;
        let home = ws.paths.home_dir();
        let project = project_peer(home)?;
        let other = home.join("未授权的第二份项目");
        fs::create_dir(&other)?;
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.viewport("1360", "860")?;
        choose_project(&win, &project)?;
        browse_project_materials(&win, "with-material")?;
        pick_project_work(&win)?;
        win.key("Escape")?;
        choose_project(&win, &other)?;
        win.key("Return")?;
        win.title("会话 · 需处理")?;
        ensure!(
            !home.join("started").exists(),
            "a different project received the original material"
        );
        Ok(())
    })
}

#[cfg(feature = "vault-sources")]
#[test]
#[ignore = "requires paired runtime, Xvfb, xclip and isolated loopback"]
fn search_sends_only_checked_sources_once_and_hands_off_a_draft() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "核对影展"])?;
        let _service = ws.start()?;
        ws.cli(&["add", "票数 37 SelectedProof"])?;
        ws.cli(&["add", "票数 55 OmittedProof"])?;
        let before = ws.cli(&["workspace", "head"])?;
        let report = sources::agent(ws)?;
        let win = sources::launch(ws, binary)?;
        let history = chat(ws)?;
        win.key("ctrl+k")?;
        win.paste("SelectedProof")?;
        for key in ["Tab", "Return", "Tab", "Tab", "Return"] {
            win.key(key)?;
        }
        ensure!(
            report.peek_from(&mut [0]).is_err(),
            "local lookup or preview invoked the program"
        );
        // Explicitly focus Confirm. A plain Enter on opening has no submit action.
        win.xdo(&["key", "Return"])?;
        win.key("Tab")?;
        win.key("Tab")?;
        ensure!(
            report.peek_from(&mut [0]).is_err(),
            "program called before confirmation"
        );
        win.key("Return")?;
        poll("single checked call", || {
            Ok(report.peek_from(&mut [0]).is_ok())
        })?;
        let mut bytes = [0; 65536];
        let n = report.recv(&mut bytes)?;
        let payload: Value = serde_json::from_slice(&bytes[..n])?;
        let prompt = text(&payload["prompt"])?;
        ensure!(
            payload["focus"].is_null()
                && prompt.contains("票数 37 SelectedProof")
                && !prompt.contains("OmittedProof")
        );
        for key in ["Tab", "Tab", "Tab", "Return"] {
            win.key(key)?;
        }
        win.title("会话")?;
        ensure!(
            chat(ws)? == history,
            "read-only reply was added to the conversation"
        );
        ensure!(
            report.peek_from(&mut [0]).is_err(),
            "handoff repeated the question"
        );
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "search changed shared work"
        );
        win.xdo(&["key", "--delay", "45", "ctrl+a", "ctrl+c"])?;
        poll("the reviewed reply is only a draft", || {
            win.clipboard_matches("搜索问题\nSelectedProof\n\n只读回答\n已核对本次提问\n\n参考来源\n[1] 票数 37 SelectedProof\n")
        })?;
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.quit_with("ctrl+d")
    })
}
