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
        win.click("64", "103")?; // Inbox in the sidebar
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
        win.click("408", "782")?; // Record in the list footer.
        win.paste("同名")?;
        // Refocusing an already active field need not repaint a single pixel.
        // Verify the original prefix and the subsequently typed suffix together.
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "408",
            "782",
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

        // Both footer buttons act on the original ID left by the lookup.
        // Opening the scheduling form must not file it until the user saves.
        let file = |schedule: bool| win.click(if schedule { "1240" } else { "1090" }, "818");
        file(true)?;
        win.paste("08:17")?;
        let _sentinel = win.set_clipboard("awaiting draft")?;
        win.xdo(&["key", "--delay", "45", "ctrl+a", "ctrl+c"])?;
        poll("unsaved start time", || win.clipboard_matches("08:17"))?;
        ensure!(
            ws.json(&["inbox"])?["cursor"] == captured["cursor"],
            "opening the schedule filed the note"
        );
        win.key("Escape")?;
        win.title("工作台")?;
        ensure!(
            ws.json(&["inbox"])?["cursor"] == captured["cursor"] && item(id)? == *second,
            "cancelling changed the original note"
        );

        // File that same row directly, without scheduling.
        file(false)?;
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

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn private_excerpt_is_local_until_confirmed_and_reopens_with_one_receipt() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "收件演练"])?;
        let _daemon = ws.start()?;
        let open = || -> Result<Window<'_>> {
            let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
            win.viewport("1360", "860")?;
            win.key("ctrl+shift+i")?;
            win.title("私人摘录")?;
            Ok(win)
        };
        let files = |prefix: &str| -> Result<Vec<PathBuf>> {
            Ok(fs::read_dir(ws.paths.state_dir())?
                .filter_map(Result::ok)
                .filter(|file| {
                    file.file_name()
                        .as_encoded_bytes()
                        .starts_with(prefix.as_bytes())
                })
                .map(|file| file.path())
                .collect())
        };
        let win = open()?;
        let head = ws.cli(&["workspace", "head"])?;
        ensure!(files("private-excerpts-")?.is_empty());
        win.click("279", "65")?;
        win.paste("Private entrance details")?;
        win.click("417", "287")?;
        win.paste("Private heading")?;
        win.click("338", "328")?;
        let local = files("private-excerpts-")?;
        ensure!(local.len() == 1);
        let private = &local[0];
        ensure!(fs::metadata(private)?.permissions().mode() & 0o777 == 0o600);
        ensure!(fs::read_to_string(private)?.contains("Private entrance details"));
        // The sidebar must dispose of any active source and return to this record.
        win.click("362", "70")?;
        win.click("77", "84")?;
        win.click("416", "530")?;
        win.paste("Confirm venue")?;
        win.click("1298", "530")?;
        ensure!(ws.cli(&["workspace", "head"])? == head);
        win.click("410", "363")?;
        poll("only the reviewed title entered work", || {
            let inbox = ws.json(&["inbox"])?;
            ensure!(!inbox.to_string().contains("Private"));
            Ok(inbox["rows"][0]["item"]["title"] == "Confirm venue"
                && inbox["cursor"]["seq"] == 1
                && fs::read_to_string(private)?.contains("\"shared\""))
        })?;
        win.key("Escape")?;
        win.quit_with("ctrl+q")?;
        let win = open()?;
        win.click("77", "84")?;
        win.click("519", "66")?;
        let exported = files("private-export-")?;
        ensure!(exported.len() == 1 && fs::read(&exported[0])? == fs::read(private)?);
        ensure!(ws.json(&["inbox"])?["cursor"]["seq"] == 1);
        win.quit_with("ctrl+q")
    })
}
