//! Preferences survive narrow layouts. The temporary drawer must never replace
//! the normal-width setting, or dispatch a workspace command on close.
use super::*;

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn icon_rail_survives_drawer_and_restart_without_changing_work() -> Result<()> {
    use mcbtodo_client::preferences::Preference;
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "导航演练"])?;
        let _daemon = ws.start()?;
        ws.cli(&["add", "核对海报", "--ids"])?;
        let before = ws.cli(&["workspace", "head"])?;
        let preference = Preference::Device("desktop-sidebar");
        let saved = |expected: &str| -> Result<bool> {
            Ok(preference
                .read(&ws.paths)?
                .is_some_and(|s| s.trim() == expected))
        };
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        // Both shortcuts open the settings page. Global search must return
        // to that page, not to a second preferences dialog or the workbench.
        win.key("F1")?;
        win.title("设置")?;
        win.key("ctrl+k")?;
        win.title("全局搜索")?;
        win.key("Escape")?;
        win.title("设置")?;
        win.key("Escape")?;
        win.title("工作台")?;
        win.viewport("480", "600")?;
        win.key("ctrl+comma")?;
        win.title("设置")?;
        win.key("Escape")?; // Back to the settings directory.
        win.title("设置")?;
        win.key("Escape")?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("ctrl+comma")?;
        win.title("设置")?;
        win.click("555", "211")?;
        win.key("Escape")?;
        poll("icon preference", || saved("icons"))?;
        win.click("25", "151")?;
        win.title("手账")?;
        win.viewport("600", "510")?;
        win.click("25", "484")?;
        win.key("Escape")?;
        win.title("手账")?;
        ensure!(
            saved("icons")?,
            "temporary drawer changed sidebar preference"
        );
        win.viewport("480", "380")?;
        win.key("ctrl+k")?;
        win.paste("/done")?;
        win.key("Escape")?;
        win.title("手账")?;
        win.quit_with("ctrl+q")?;

        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.click("25", "834")?; // Hide the compact rail completely.
        poll("hidden preference", || saved("hidden"))?;
        win.click("34", "824")?;
        poll("expanded preference", || saved("shown"))?;
        win.click("1290", "21")?; // Activity over the expanded rail
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "navigation changed workspace"
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn narrow_drawer_cannot_complete_work_or_confirm_a_plan() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "抽屉键盘隔离"])?;
        let _daemon = ws.start()?;
        let work = ws.cli(&["add", "抽屉下的工作", "--ids"])?;
        let work = work.trim();
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("600", "510")?;
        win.key("F8")?;
        let before = ws.cli(&["workspace", "head"])?;
        let original = ws.json(&["show", work])?["rows"][0]["item"].clone();
        win.click("25", "484")?;
        // A blocked key should NOT trigger a transition, so use raw X input.
        win.xdo(&["key", "--delay", "50", "x", "F6", "a"])?;
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before
                && ws.json(&["show", work])?["rows"][0]["item"] == original,
            "drawer dispatched a work shortcut"
        );
        let plan = ws.cli(&["plan", "draft", "--due", work, DATE, "--ids"])?;
        let draft = ws.cli(&["workspace", "head"])?;
        win.title("工作台 · 草案")?;
        win.key("ctrl+p")?;
        win.title("共享计划 · 草案")?;
        // A single-pane review must reveal each target immediately. Returning
        // restores the same draft without entering confirmation.
        win.key("F7")?;
        win.title("工作台 · 草案")?;
        win.key("F9")?;
        win.title("工作台 · 草案")?;
        win.key("Escape")?;
        win.title("共享计划 · 草案")?;
        ensure!(ws.cli(&["workspace", "head"])? == draft);
        win.key("Return")?;
        win.title("共享计划 · 待采纳")?;
        win.click("25", "484")?;
        win.xdo(&["key", "--delay", "65", "ctrl+Return"])?;
        win.key("Escape")?;
        win.title("共享计划 · 待采纳")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == draft
                && ws.json(&["plan", "show", plan.trim()])?["status"] == "draft",
            "drawer applied a hidden confirmation"
        );
        // Positive control: the exact same keystroke now applies the draft.
        win.key("ctrl+Return")?;
        win.title("工作台 · 已采纳")?;
        ensure!(ws.json(&["show", work])?["rows"][0]["item"]["due"] == DATE);
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn closing_a_window_preserves_the_editor_until_explicit_discard() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "关窗核对"])?;
        let _daemon = ws.start()?;
        let work = ws.cli(&["add", "原名", "--ids"])?;
        let work = work.trim();
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        let before = ws.cli(&["workspace", "head"])?;
        win.key("F8")?;
        win.key("e")?;
        win.paste("未提交的新标题")?;
        win.key("ctrl+w")?;
        win.title("工作台 · 未保存输入")?;
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "close sent the edit"
        );
        // The same editor and focus, without repasting or opening a new form.
        win.key("Return")?;
        poll("resumed original edit", || {
            Ok(ws.json(&["show", work])?["rows"][0]["item"]["title"] == "未提交的新标题")
        })?;
        win.title("工作台")?;
        let updated = ws.cli(&["workspace", "head"])?;
        win.key("ctrl+l")?;
        win.paste("不要发送这个草稿")?;
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.key("Escape")?;
        win.title("会话")?;
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.quit_with("ctrl+d")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == updated,
            "discard wrote the next draft"
        );
        Ok(())
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn inbox_navigation_and_cancelled_close_keep_the_unsent_note() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "收件焦点"])?;
        let _daemon = ws.start()?;
        ws.cli(&["add", "普通工作", "--ids"])?;
        ws.cli(&["inbox", "收件一", "--ids"])?;
        ws.cli(&["inbox", "收件二", "--ids"])?;
        let before = ws.json(&["inbox"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.click("64", "103")?;
        // The reader already selects the first item. Exercise both directions
        // and make sure Enter can reopen the collapsed details on another note.
        win.key("Down")?;
        win.key("Up")?;
        win.key("Escape")?;
        win.key("Down")?;
        win.key("Return")?;
        win.key("Escape")?;
        win.key("a")?;
        let note = "取消关闭后保留的收件";
        win.paste(note)?;
        win.key("ctrl+q")?;
        win.title("工作台 · 未保存输入")?;
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(
            ws.json(&["inbox"])?["cursor"] == before["cursor"],
            "read-only navigation or cancelled close wrote a note"
        );
        win.key("Return")?;
        poll("only the original inbox editor was saved", || {
            let after = ws.json(&["inbox"])?;
            let rows = list(&after["rows"])?;
            Ok(rows.len() == 3 && rows.iter().filter(|r| r["item"]["title"] == note).count() == 1)
        })?;
        win.title("工作台")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn graph_list_can_reach_an_independent_item_beyond_the_drawing() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "图与键盘"])?;
        let _daemon = ws.start()?;
        let mut ids = Vec::new();
        for i in 0..25 {
            ids.push(
                ws.cli(&["add", &format!("工作 {i:02}"), "--ids"])?
                    .trim()
                    .to_owned(),
            );
        }
        ids.sort();
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        // Make the first ID the origin of the first 24-card drawing.
        win.key("ctrl+k")?;
        win.paste(&ids[0])?;
        win.key("Return")?;
        win.key("F9")?;
        let before = ws.cli(&["workspace", "head"])?;
        win.key("i")?;
        for _ in 0..24 {
            win.xdo(&["key", "--delay", "40", "Down"])?;
        }
        win.key("Return")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "list navigation wrote workspace data"
        );
        win.key("e")?;
        win.paste("定位到第二段")?;
        win.key("Return")?;
        poll("all 25 isolated works accessible from graph", || {
            Ok(ws.json(&["show", &ids[24]])?["rows"][0]["item"]["title"] == "定位到第二段")
        })?;
        win.title("工作台")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn narrow_drawer_tab_and_enter_reach_the_selected_page() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "小窗口导航"])?;
        let _daemon = ws.start()?;
        ws.cli(&["add", "核对范围", "--ids"])?;
        let before = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("480", "380")?;
        win.click("25", "354")?;
        #[cfg(feature = "inbox")]
        win.key("Tab")?;
        win.key("Down")?;
        win.key("Return")?;
        win.title("手账")?;
        win.click("25", "354")?;
        win.key("End")?;
        win.key("Return")?;
        win.title("设置")?;
        win.key("Escape")?; // settings directory
        win.title("设置")?;
        win.key("Escape")?;
        win.title("手账")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "drawer navigation modified data"
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn lookup_can_open_the_ninth_same_name_by_keyboard_on_a_small_display() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "查找分页"])?;
        let _daemon = ws.start()?;
        let mut ids = Vec::new();
        for _ in 0..12 {
            ids.push(ws.cli(&["add", "FilmReview", "--ids"])?.trim().to_owned());
        }
        ids.sort();
        let before = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("480", "380")?;
        win.key("ctrl+k")?;
        win.paste("FilmReview")?;
        // Enter toggles coverage exactly once. The second Tab and Enter
        // expand results, leaving the existing work selected.
        for key in ["Tab", "Return", "Tab", "Return", "Escape"] {
            win.key(key)?;
        }
        win.key("ctrl+k")?;
        win.paste("FilmReview")?;
        for _ in 0..8 {
            win.key("Down")?;
        }
        win.key("Return")?;
        win.title("工作台")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "lookup modified work"
        );
        win.key("e")?;
        win.paste("已定位第九项")?;
        win.key("Return")?;
        poll("opened the exact ninth result", || {
            Ok(ws.json(&["show", &ids[8]])?["rows"][0]["item"]["title"] == "已定位第九项")
        })?;
        ensure!(ws.json(&["show", &ids[7]])?["rows"][0]["item"]["title"] == "FilmReview");
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn scope_picker_owns_end_and_enter_above_a_drawer() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "范围隔离"])?;
        let _daemon = ws.start()?;
        ws.cli(&["workspace", "scope", "设计"])?;
        ws.cli(&["workspace", "scope", "放映"])?;
        let head = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("800", "700")?;
        win.click("25", "678")?;
        // The title now opens the workspace menu. Its first action opens
        // the picker and transfers focus away from the drawer.
        win.click("132", "21")?;
        win.click("324", "338")?;
        win.xdo(&["key", "--delay", "80", "End", "Home", "Return"])?;
        win.window_title(&win.window, "工作台", Some("范围隔离"))?;
        // Starting at the root, End must select a child, never rail-settings.
        win.click("25", "678")?;
        // The direct shortcut must deliver End to the same picker.
        win.key("ctrl+shift+s")?;
        win.key("End")?;
        // Left at a leaf folds its parent. Reopen before choosing by ID.
        win.key("Left")?;
        win.key("Right")?;
        win.window_title(&win.window, "工作台", Some("范围隔离"))?;
        win.key("End")?;
        win.key("Return")?;
        poll("switched to a child scope", || {
            Ok(win
                .window_name(&win.window)?
                .contains("工作台 — 范围隔离 / "))
        })?;
        ensure!(
            head == ws.cli(&["workspace", "head"])?,
            "picker changed business data"
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn review_cannot_drop_an_unsubmitted_adjustment() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "计划输入保护"])?;
        let _daemon = ws.start()?;
        let work = ws.cli(&["add", "保留修改", "--ids"])?;
        let plan = ws.cli(&["plan", "draft", "--due", work.trim(), DATE, "--ids"])?;
        let original = ws.json(&["plan", "show", plan.trim()])?;
        let head = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台 · 草案")?;
        win.viewport("1350", "838")?;
        win.key("ctrl+p")?;
        win.title("共享计划 · 草案")?;
        win.click("992", "237")?;
        win.paste("2031-04-27")?;
        win.key("ctrl+p")?;
        win.title("共享计划 · 需处理")?;
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "1314",
            "68",
            "click",
            "1",
        ])?;
        win.key("ctrl+w")?;
        win.title("共享计划 · 未保存输入")?;
        win.key("Escape")?;
        win.xdo(&["key", "--delay", "60", "ctrl+a", "ctrl+c"])?;
        poll("restored plan field and focus", || {
            win.clipboard_matches("2031-04-27")
        })?;
        ensure!(
            head == ws.cli(&["workspace", "head"])?
                && original == ws.json(&["plan", "show", plan.trim()])?,
            "leaving the editor submitted the draft"
        );
        win.key("Escape")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires paired runtime, Xvfb and private clipboard"]
fn folded_columns_can_reopen_independently_without_losing_inbox_text() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "影展排期"])?;
        let _service = ws.start()?;
        let item = ws.cli(&["add", "核对字幕", "--ids"])?;
        ws.cli(&["schedule", item.trim(), &format!("{DATE}T09:00"), "10:00"])?;
        let subject = "请先核对片尾第二行的译名";
        ws.cli(&["inbox", subject])?;
        let original = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        for key in ["ctrl+shift+b", "ctrl+alt+b", "F4"] {
            win.key(key)?;
        }
        for x in ["30", "246", "1326"] {
            win.click(x, "832")?;
        }
        // Start from the phone list. A wide-window selection would skip
        // the path which used to lose the reader after folding its list.
        win.viewport("390", "700")?;
        win.click("32", "675")?;
        win.click("70", "103")?;
        win.viewport("1066", "740")?;
        let check_reader = || -> Result<()> {
            let _previous = win.set_clipboard("尚未复制")?;
            win.point("784", "68")?;
            win.xdo(&["click", "1"])?;
            poll("selected inbox text", || win.clipboard_matches(subject))
        };
        check_reader()?;
        win.key("ctrl+shift+b")?;
        check_reader()?;
        win.click("169", "713")?;
        check_reader()?;
        ensure!(ws.cli(&["workspace", "head"])? == original);
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires paired runtime and a private Xvfb display"]
fn global_lookup_returns_to_the_active_page_without_dispatching_a_command() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "跨页搜索"])?;
        let _service = ws.start()?;
        ws.cli(&["add", "核对字幕"])?;
        let original = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        for (y, page) in [
            ("251", "我的一周"),
            ("769", "设置"),
            ("726", "任务中心"),
            ("688", "会话"),
            ("177", "手账"),
        ] {
            win.click("67", y)?;
            win.title(page)?;
            win.key("ctrl+k")?;
            win.title("全局搜索")?;
            win.paste("/done")?;
            win.key("Escape")?;
            win.title(page)?;
        }
        ensure!(ws.cli(&["workspace", "head"])? == original);
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn schedule_filters_stay_in_place_and_never_retarget_writes() -> Result<()> {
    scenario(|ws, binary| {
        let root = "日程测试";
        ws.cli(&["workspace", "init", root])?;
        let _resident = ws.start()?;
        let parent: Value = serde_json::from_str(&ws.cli(&["workspace", "scope", "光影节"])?)?;
        let parent = text(&parent["created"][0])?;
        let child: Value =
            serde_json::from_str(&ws.cli(&["workspace", "scope", "展览", "--home", parent])?)?;
        let child = text(&child["created"][0])?;
        ws.cli(&["add", "主范围"])?;
        // Make the Shift-only toggle observable in the work list too.
        ws.cli(&["--scope", parent, "add", "联系放映员"])?;
        let foreign = ws.cli(&["--scope", child, "add", "分场展览", "--ids"])?;
        ws.cli(&[
            "--scope",
            child,
            "schedule",
            foreign.trim(),
            "2026-12-29T10:00",
            "11:00",
        ])?;
        ws.cli(&[
            "--scope",
            child,
            "schedule",
            foreign.trim(),
            "2026-12-30T11:00",
            "12:00",
            "--append",
        ])?;
        let head = || ws.cli(&["workspace", "head"]);
        let original = head()?;
        let win = Window::launch(
            ws,
            binary,
            &["--date", "2026-12-29", "--timezone", "UTC", "--week"],
        )?;
        let same = || win.window_title(&win.window, "工作台", Some(root));
        same()?;
        // Park the pointer outside the timetable before the initial resize.
        // A hovered time cell or its tooltip is not a scheduled block.
        win.point("100", "320")?;
        win.viewport("1360", "860")?;
        // The two blocks are in Tuesday and Wednesday. Check both interiors
        // independently so one stale or missing block cannot pass.
        let grid = || -> Result<[Vec<u8>; 2]> {
            let frame = win.frame()?;
            let rows = &frame.as_chunks::<240>().0[31..134];
            Ok([112..131, 133..152].map(|cols| {
                rows.iter()
                    .flat_map(|row| &row[cols.clone()])
                    .copied()
                    .collect()
            }))
        };
        let initial = grid()?;
        let displayed = || -> Result<[bool; 2]> {
            let image = grid()?;
            Ok(std::array::from_fn(|i| {
                image[i]
                    .iter()
                    .zip(&initial[i])
                    .filter(|(a, b)| a.abs_diff(**b) > 4)
                    .count()
                    > 20
            }))
        };
        let has_blocks = || -> Result<bool> { Ok(displayed()? == [true; 2]) };
        win.click("274", "147")?; // Mixed root fills both lower levels.
        same()?;
        poll("grandchild blocks after checking the root", has_blocks)?;
        win.click("274", "147")?; // A checked root now hides the whole tree.
        same()?;
        win.click("415", "145")?; // Recover via the empty state.
        same()?;
        poll("grandchild blocks after showing all", has_blocks)?;
        win.click("259", "176")?; // Collapse without toggling the parent.
        same()?;
        ensure!(has_blocks()?, "folding a range hid its scheduled work");
        win.click("259", "176")?;
        same()?;
        win.point("327", "174")?;
        let before = win.frame()?;
        win.xdo(&["keydown", "Shift_L", "click", "1", "keyup", "Shift_L"])?;
        win.transition(&before, "toggle only the parent")?;
        same()?;
        ensure!(has_blocks()?, "Shift also hid the grandchild");
        win.click("327", "174")?; // Fill the now mixed parent.
        same()?;
        win.click("327", "174")?; // Clear the whole branch.
        same()?;
        poll("grandchild hidden with parent", || {
            Ok(displayed()? == [false; 2])
        })?;
        win.key("ctrl+shift+f")?;
        win.key("Down")?; // Parent.
        win.key("Left")?;
        win.key("space")?; // Include the grandchild even though folded.
        same()?;
        poll("keyboard toggle of folded parent", has_blocks)?;
        win.key("Right")?;
        win.key("Escape")?;
        same()?;
        win.click("439", "112")?; // Restore the current range via the menu.
        win.click("474", "205")?;
        same()?;
        win.key("F7")?;
        same()?;
        win.key("F8")?;
        same()?;
        win.viewport("390", "620")?;
        win.key("ctrl+shift+f")?;
        win.key("End")?;
        win.key("Return")?; // Select by ID without entering the directory.
        win.key("Escape")?;
        same()?;
        // X cannot complete a foreign preview or a previously
        // selected, now hidden root row.
        win.xdo(&["key", "x"])?;
        win.key("F6")?;
        same()?;
        ensure!(head()? == original, "filtering changed the workspace");
        win.viewport("1360", "860")?;
        win.key("a")?;
        win.paste("留在原处")?;
        win.key("Return")?;
        poll("new item in the real root", || Ok(head()? != original))?;
        same()?;
        let before: Value = serde_json::from_str(&original)?;
        let row = ws.json(&["show", "留在原处"])?;
        ensure!(row["rows"][0]["item"]["home"] == *before.get("root").context("root id")?);
        ensure!(row["rows"][0]["item"]["title"] == "留在原处");
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn schedule_preview_and_cancel_leave_only_the_explicit_pin_on_restart() -> Result<()> {
    use mcbtodo_client::preferences::Preference;
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "预览与固定"])?;
        let _resident = ws.start()?;
        let id = ws.cli(&["add", "联系场地", "--ids"])?;
        ws.cli(&["schedule", id.trim(), "2026-12-29T09:00", "10:00"])?;
        let head = ws.cli(&["workspace", "head"])?;
        let pin = Preference::Device("schedule-inspector");
        let saved = |value: &str| -> Result<bool> {
            Ok(pin.read(&ws.paths)?.is_some_and(|p| p.trim() == value))
        };
        let open = || {
            Window::launch(
                ws,
                binary,
                &["--date", "2026-12-29", "--timezone", "UTC", "--week"],
            )
        };
        let win = open()?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.click("661", "218")?; // Preview the appointment, then dismiss.
        win.key("Escape")?;
        win.click("661", "340")?; // Start at an empty slot, then cancel.
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(pin.read(&ws.paths)?.is_none(), "preview wrote a preference");
        // F4 must open the inspector here. An implicit open would close it
        // instead, making the pin unreachable at this position.
        win.key("F4")?;
        win.point("1326", "65")?;
        win.xdo(&["click", "1"])?;
        poll("persist inspector pin", || saved("pinned"))?;
        win.viewport("590", "580")?;
        win.key("F4")?;
        win.key("Escape")?;
        ensure!(saved("pinned")?, "temporary sheet removed the pin");
        win.quit_with("ctrl+q")?;

        let win = open()?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.point("1326", "65")?;
        win.xdo(&["click", "1"])?;
        poll("release inspector pin", || saved("closed"))?;
        win.key("Escape")?; // Unpinning keeps the inspector open until dismissed.
        win.quit_with("ctrl+q")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == head,
            "preview or cancel modified the workspace"
        );
        Ok(())
    })
}
