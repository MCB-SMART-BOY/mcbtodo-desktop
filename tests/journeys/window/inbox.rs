//! Capture through the sidebar and file a namesake reached from another page.
use super::*;

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn inbox_lookup_files_only_the_selected_original_id() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "收件演练"])?;
        let _daemon = ws.start()?;
        let title = "同名收件scc:U";
        let work = ws.cli(&["add", title, "--ids"])?;
        let first = ws.cli(&["inbox", title, "--ids"])?;
        let (work, first) = (work.trim(), first.trim());
        let item = |id: &str| -> Result<Value> {
            let mut result = ws.json(&["show", id])?;
            let row = result["rows"][0]["item"].take();
            ensure!(row["id"] == id, "wrong identity on readback");
            Ok(row)
        };
        let untouched = (item(work)?, item(first)?);
        let before = ws.json(&["inbox"])?;
        ensure!(before["cursor"]["seq"] == 2 && before["rows"][0]["item"]["id"] == first);

        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.click("64", "68")?; // Inbox in the sidebar
        // The wide reader initially shows the only note. Collapse it first.
        // V must not enter the work list's multi-select, and Down on the
        // last note must not change the target. Enter reopens the inspector.
        win.key("Escape")?;
        win.xdo(&["key", "--delay", "40", "v", "Down"])?;
        win.key("Return")?;
        win.key("Escape")?;
        ensure!(
            ws.json(&["inbox"])?["cursor"] == before["cursor"],
            "preview wrote work"
        );
        win.click("436", "115")?; // Capture in the current scope
        win.paste("同名")?;
        // Refocusing an already active field need not repaint a single pixel.
        // Verify the original prefix and the subsequently typed suffix together.
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "1290",
            "68",
            "click",
            "1",
        ])?;
        win.paste_at_cursor("收件")?;
        // Plain characters and board key chords must stay in the capture.
        win.xdo(&["type", "--delay", "90", "scc:U"])?;
        win.title("工作台")?;
        ensure!(
            ws.json(&["inbox"])?["cursor"] == before["cursor"],
            "draft published before confirmation"
        );
        win.key("Return")?;
        poll("captured two distinct notes", || {
            Ok(list(&ws.json(&["inbox"])?["rows"])?.len() == 2)
        })?;
        win.title("工作台")?;
        let captured = ws.json(&["inbox"])?;
        let second = list(&captured["rows"])?
            .iter()
            .map(|row| &row["item"])
            .find(|row| row["id"] != first)
            .context("missing newly captured note")?;
        let id = text(&second["id"])?;
        ensure!(
            captured["cursor"]["seq"] == 3
                && second["inbox"] == true
                && second["title"] == title
                && id != work
                && id != first,
            "capture did not create one independent note"
        );

        win.key("ctrl+l")?;
        win.title("会话")?;
        let locate = |number: &str| -> Result<()> {
            win.key("ctrl+k")?;
            win.paste(number)?;
            win.key("Return")?;
            win.title("工作台")
        };
        locate(id)?;
        win.key("alt+Left")?;
        win.title("会话")?;
        locate(&id[..8])?;
        ensure!(
            ws.json(&["inbox"])?["cursor"] == captured["cursor"],
            "navigation wrote shared data"
        );

        // The ID filter leaves just the selected row. File it without scheduling.
        win.click("1090", "818")?;
        poll("filed original ID", || Ok(item(id)?["inbox"] == false))?;
        win.title("工作台")?;
        let filed = item(id)?;
        let remaining = ws.json(&["inbox"])?;
        let next = ws.cli(&["next", "--ids"])?;
        let ready = next.lines().collect::<Vec<_>>();
        ensure!(
            ready.len() == 2 && ready.contains(&work) && ready.contains(&id),
            "expected precisely the existing work and the original note ID"
        );
        ensure!(
            filed["home"] == second["home"]
                && filed["title"] == title
                && filed["status"] == "todo"
                && filed["block"].is_null()
                && remaining["cursor"]["seq"] == 4
                && remaining["cursor"]["root"] == captured["cursor"]["root"]
                && remaining["cursor"]["epoch"] == captured["cursor"]["epoch"]
                && list(&remaining["rows"])?.len() == 1
                && remaining["rows"][0]["item"]["id"] == first
                && (item(work)?, item(first)?) == untouched,
            "filing changed a namesake, copied the note, or scheduled work"
        );
        win.quit_with("ctrl+q")
    })
}
