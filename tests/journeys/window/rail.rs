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
        win.click("167", "826")?;
        poll("icon preference", || saved("icons"))?;
        win.click("25", "114")?;
        win.title("手账")?;
        win.viewport("768", "510")?;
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
        win.click("25", "834")?; // The same lower-left toggle at every width.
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
        win.viewport("768", "510")?;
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
        win.click("64", "68")?;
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
