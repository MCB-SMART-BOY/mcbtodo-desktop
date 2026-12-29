//! Real pointer input on a fixed viewport and UTC date. Verify each change
//! through a separate client, including gestures that must leave no write.
use super::*;

enum Source {
    Pending,
    Appointment(u32, u32),
}

fn drag(win: &Window, source: Source, to: (u32, u32), cancel: bool) -> Result<()> {
    let point = |(x, y): (u32, u32)| win.point(&x.to_string(), &y.to_string());
    let scroll = |direction| -> Result<()> {
        point((595, 520))?;
        let before = win.frame()?;
        win.xdo(&["click", "--repeat", "40", "--delay", "20", direction])?;
        win.transition(&before, "scroll week to boundary")
    };
    let from = match source {
        Source::Pending => {
            // The pending chips follow the final hour. Reach them by scrolling
            // the same viewport as the schedule.
            scroll("5")?;
            // First pending chip, just above the independent list toggle.
            (273, 763)
        }
        Source::Appointment(x, y) => (x, y),
    };
    point(from)?;
    win.xdo(&["mousedown", "1"])?;
    // Cross GPUI's drag threshold on the source and let the preview paint.
    let before = win.frame()?;
    point((from.0 + 9, from.1))?;
    win.transition(&before, &format!("drag start at {from:?}"))?;
    if matches!(source, Source::Pending) {
        // Keep the button held while scrolling back to midnight. A drop
        // must use the new clock origin, even after the source left the view.
        scroll("4")?;
    }
    let started = win.frame()?;
    point(to)?;
    // Returning to the same snapped slot keeps the existing preview.
    if from != to {
        win.transition(&started, "drag preview")?;
    }
    if cancel {
        win.key("Escape")?;
        return win.xdo(&["mouseup", "1"]);
    }
    // The committed row may be readable before the new block and undo button paint.
    let preview = win.frame()?;
    win.xdo(&["mouseup", "1"])?;
    win.transition(&preview, "drop")
}

pub(super) fn run(ws: &Workspace, gui: &Path) -> Result<()> {
    ws.cli(&["workspace", "init", "日程"])?;
    let _daemon = ws.start()?;
    let a = ws.cli(&["add", "整理提纲", "--ids"])?;
    let b = ws.cli(&["add", "用户访谈", "--ids"])?;
    let head = || ws.cli(&["workspace", "head"]);
    let item = |id: &str| -> Result<Value> {
        Ok(ws.json(&["show", id.trim()])?["rows"][0]["item"].take())
    };
    let check_time = |start: &str, end: &str| {
        poll("dragged time block", || {
            let row = item(&a)?;
            Ok(row["block"]["start"] == format!("{}T{start}:00Z", DATE)
                && row["block"]["end"] == format!("{}T{end}:00Z", DATE))
        })
        .with_context(|| format!("expected {start}–{end}, got {:?}", item(&a)))
    };
    let win = Window::open(ws, gui, &["--timezone", "UTC"])?;
    win.title("工作台")?;
    win.viewport("1360", "840")?;
    win.key("ctrl+shift+b")?;
    // With day totals in the tooltip, making the first reservation no
    // longer shifts the grid. The 09:00 target must stay under the pointer.
    let nine = (1110, 663);
    let scheduled_card = Source::Appointment(1110, 672);
    let later = (nine.0, nine.1 + 84);
    let unchanged = head()?;
    drag(&win, Source::Pending, nine, true)?;
    ensure!(head()? == unchanged, "Escape published the drag");
    drag(&win, Source::Pending, nine, false)?;
    check_time("09:00", "10:00")?;
    win.title("工作台")?;
    drag(&win, scheduled_card, later, false)?;
    check_time("10:30", "11:30")?;
    win.title("工作台")?;
    // Keep the pointer on Undo through the six-second receipt timeout.
    // A stationary click should still undo, never activate the row underneath.
    win.xdo(&["mousemove", "--window", &win.window, "760", "811"])?;
    std::thread::sleep(std::time::Duration::from_millis(7400));
    win.xdo(&["click", "1"])?;
    check_time("09:00", "10:00")?;
    win.title("工作台")?;
    // The remaining unscheduled chip slid into the first position.
    drag(&win, Source::Pending, nine, false)?;
    poll("second parallel drop committed", || {
        Ok(item(&b)?["block"] == item(&a)?["block"])
    })?;
    win.title("工作台")?;
    check_time("09:00", "10:00")?;
    win.quit_with("ctrl+q")
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn calendar_grabs_keep_the_original_minutes_and_leave_deadlines_alone() -> Result<()> {
    scenario(|ws, gui| {
        ws.cli(&["workspace", "init", "日程"])?;
        let _daemon = ws.start()?;
        let title = "跨日彩排";
        let added = ws.cli(&["add", title, "--ids"])?;
        let id = added.trim();
        ws.cli(&["schedule", id, "2026-12-19T23:15", "2026-12-20T01:15"])?;
        ws.cli(&["due", id, "2026-12-21"])?;
        let head = || ws.cli(&["workspace", "head"]);
        let item = || -> Result<Value> { Ok(ws.json(&["show", id])?["rows"][0]["item"].take()) };
        let before = head()?;
        let old = item()?;
        let win = Window::open(ws, gui, &["--timezone", "UTC", "--week"])?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.key("F4")?; // Dock the inspector for the measured drag coordinates.
        win.key("ctrl+shift+b")?;
        // The Sunday continuation is a handle on the whole appointment.
        drag(&win, Source::Appointment(1026, 186), (1026, 186), false)?;
        win.title("工作台")?;
        ensure!(
            head()? == before && item()? == old,
            "same week slot changed the block"
        );
        win.key("F7")?;
        drag(&win, Source::Appointment(1026, 420), (982, 420), false)?;
        win.title("工作台")?;
        ensure!(
            head()? == before && item()? == old,
            "same month cell changed the block"
        );
        // A diamond indicates the due date. Moving it must not move the time.
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "284",
            "534",
            "mousedown",
            "1",
        ])?;
        win.xdo(&["mousemove", "--window", &win.window, "294", "534"])?;
        win.frame()?;
        win.xdo(&["mousemove", "--window", &win.window, "423", "534"])?;
        win.frame()?;
        win.xdo(&["mouseup", "1"])?;
        win.key("F6")?;
        win.title("工作台")?;
        ensure!(
            head()? == before && item()? == old,
            "dragging a deadline moved the time"
        );
        // Moving down one half-hour from the middle of the continuation
        // keeps the original quarter hour and the two-hour duration.
        drag(&win, Source::Appointment(1026, 186), (1026, 214), false)?;
        poll("one half-hour displacement", || {
            let after = item()?;
            Ok(after["block"]["start"] == "2026-12-19T23:45:00Z"
                && after["block"]["end"] == "2026-12-20T01:45:00Z"
                && after["due"] == old["due"])
        })?;
        win.title("工作台")?;
        win.key("u")?;
        poll("undo week displacement", || {
            Ok(item()?["block"] == old["block"])
        })?;
        win.title("工作台")?;
        win.key("F7")?;
        drag(&win, Source::Appointment(1026, 420), (892, 420), false)?;
        poll("one-day displacement from the continuation", || {
            let after = item()?;
            Ok(after["block"]["start"] == "2026-12-18T23:15:00Z"
                && after["block"]["end"] == "2026-12-19T01:15:00Z"
                && after["due"] == old["due"])
        })?;
        win.title("工作台")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn segments_editor_continuation_drag_undo_and_completion_keep_one_id() -> Result<()> {
    scenario(|ws, gui| {
        ws.cli(&["workspace", "init", "分段排期"])?;
        let _daemon = ws.start()?;
        let added = ws.cli(&["add", "一份报告", "--ids"])?;
        let id = added.trim();
        ws.cli(&["schedule", id, "2026-12-19T12:00", "13:00"])?;
        let item = || -> Result<Value> { Ok(ws.json(&["show", id])?["rows"][0]["item"].take()) };
        let original = item()?;
        let win = Window::open(ws, gui, &["--timezone", "UTC", "--week"])?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.key("F8")?;
        win.key("shift+t")?;
        win.paste("2026-12-19 23:15")?;
        win.xdo(&["key", "Tab"])?;
        win.paste("2026-12-20 01:15")?;
        win.key("Return")?;
        poll("append second interval", || {
            let row = item()?;
            Ok(row["extra_blocks"][0]["start"] == "2026-12-19T23:15:00Z"
                && row["block"] == original["block"])
        })?;
        win.quit_with("ctrl+q")?;
        let win = Window::open(ws, gui, &["--timezone", "UTC", "--week"])?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.key("F4")?; // Dock the inspector for the measured drag coordinates.
        win.key("ctrl+shift+b")?;
        drag(&win, Source::Appointment(1026, 186), (1026, 214), false)?;
        poll("move only second interval", || {
            let row = item()?;
            Ok(row["extra_blocks"][0]["start"] == "2026-12-19T23:45:00Z"
                && row["extra_blocks"][0]["end"] == "2026-12-20T01:45:00Z"
                && row["block"] == original["block"])
        })?;
        win.title("工作台")?;
        win.key("u")?;
        poll("undo second interval only", || {
            Ok(item()?["extra_blocks"][0]["start"] == "2026-12-19T23:15:00Z")
        })?;
        // Reopen to reset the scroll position after revealing the late start.
        win.quit_with("ctrl+q")?;
        let win = Window::open(ws, gui, &["--timezone", "UTC", "--week"])?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.key("F4")?; // Dock the inspector for the measured drag coordinates.
        win.key("ctrl+shift+b")?;
        win.click("1026", "186")?;
        win.title("工作台")?;
        win.key("n")?;
        poll("remove only the selected continuation", || {
            let row = item()?;
            Ok(row.get("extra_blocks").is_none() && row["block"] == original["block"])
        })?;
        win.title("工作台")?;
        win.key("u")?;
        poll("restore removed interval", || {
            Ok(item()?["extra_blocks"][0]["start"] == "2026-12-19T23:15:00Z")
        })?;
        win.title("工作台")?;
        win.key("x")?;
        poll("complete one item with both intervals", || {
            let row = item()?;
            Ok(row["status"] == "completed"
                && row["id"] == id
                && row["extra_blocks"].as_array().is_some_and(|v| v.len() == 1)
                && row["block"] == original["block"])
        })?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn drafting_moves_the_selected_second_interval_only_after_approval() -> Result<()> {
    scenario(|ws, gui| {
        ws.cli(&["workspace", "init", "排期草案"])?;
        let _daemon = ws.start()?;
        let added = ws.cli(&["add", "两次阅读", "--ids"])?;
        let id = added.trim();
        ws.cli(&["schedule", id, "2027-01-05T09:00", "10:00"])?;
        ws.cli(&["schedule", id, "2027-01-07T14:00", "15:00", "--append"])?;
        let item = || -> Result<Value> { Ok(ws.json(&["show", id])?["rows"][0]["item"].take()) };
        let original = item()?;
        let win = Window::launch(
            ws,
            gui,
            &["--date", "2027-01-07", "--timezone", "UTC", "--week"],
        )?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("ctrl+l")?;
        win.title("会话")?;
        win.paste("/new")?;
        win.key("Return")?;
        win.title("会话")?;
        win.xdo(&["key", "Escape"])?;
        win.xdo(&["key", "F6"])?;
        win.title("工作台")?;
        win.key("F4")?; // Dock the inspector for the measured drag coordinates.
        win.key("ctrl+shift+b")?;
        win.frame()?;
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            "653",
            "501",
            "click",
            "1",
        ])?;
        win.key("t")?;
        win.paste("16:00")?;
        win.xdo(&["key", "Tab"])?;
        win.paste("17:00")?;
        win.key("Return")?;
        poll("a draft was created without changing the work", || {
            ensure!(item()? == original, "drafting wrote to the actual schedule");
            Ok(list(&ws.json(&["plan", "list"])?["plans"])?.len() == 1)
        })?;
        let plans = ws.json(&["plan", "list"])?;
        let plan = text(&plans["plans"][0]["id"])?;
        let read = || ws.json(&["plan", "show", plan]);
        let proposed = read()?;
        let edit = &proposed["rows"][0]["edit"];
        ensure!(proposed["status"] == "draft" && proposed["rows"][0]["id"] == id);
        ensure!(text(&edit["replace"]["start"])?.starts_with("2027-01-07T14:00"));
        ensure!(text(&edit["start"])?.starts_with("2027-01-07T16:00"));
        ws.cli(&["plan", "apply", plan, "--proof", text(&proposed["proof"])?])?;
        let moved = item()?;
        ensure!(
            moved["block"] == original["block"]
                && moved["extra_blocks"][0]["start"] == "2027-01-07T16:00:00Z"
        );
        ws.cli(&["plan", "undo", plan, "--proof", text(&read()?["proof"])?])?;
        let undone = item()?;
        ensure!(
            undone["block"] == original["block"]
                && undone["extra_blocks"] == original["extra_blocks"]
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn graph_double_click_preserves_the_target_and_opens_its_schedule() -> Result<()> {
    scenario(|ws, gui| {
        ws.cli(&["workspace", "init", "图与日程"])?;
        let _service = ws.start()?;
        let first = ws.cli(&["add", "放映", "--ids"])?;
        let next = ws.cli(&["add", "访谈", "--ids"])?;
        ws.cli(&["schedule", first.trim(), "2026-12-19T09:00", "10:00"])?;
        ws.cli(&["depend", next.trim(), first.trim()])?;
        let before = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, gui, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "840")?;
        win.key("ctrl+k")?;
        win.paste(first.trim())?;
        win.key("Return")?;
        // Enter the canvas with the pointer over the paper so the hover
        // toolbar is drawn before the first click.
        win.point("620", "675")?;
        win.key("F9")?;
        // F9 opens the scope overview. Enter opens the selected work's cards.
        win.key("Return")?;
        // Compare the cards, excluding the toolbar and any tooltips.
        let cards = || -> Result<Vec<u8>> {
            Ok(win.frame()?.as_chunks::<240>().0[22..122]
                .iter()
                .flat_map(|row| row[62..158].iter().copied())
                .collect())
        };
        let original = cards()?;
        win.click("924", "805")?;
        ensure!(
            cards()? != original,
            "zoom in did not enlarge the dependency cards"
        );
        win.click("839", "805")?;
        ensure!(
            cards()? == original,
            "zoom out did not restore the dependency cards"
        );
        let open_node = |y| -> Result<()> {
            let old = win.frame()?;
            win.xdo(&[
                "mousemove",
                "--window",
                &win.window,
                "648",
                y,
                "click",
                "--repeat",
                "2",
                "--delay",
                "140",
                "1",
            ])?;
            win.transition(&old, "open dependency node")
        };
        let check_selection = |title| -> Result<()> {
            win.key("e")?;
            win.xdo(&["key", "--delay", "60", "ctrl+a", "ctrl+c"])?;
            poll("selected work title", || win.clipboard_matches(title))?;
            win.key("Escape")
        };
        // The upper node has no time. The second click must still land
        // on it after the first click changes the selection.
        open_node("215")?;
        check_selection("访谈")?;
        win.key("alt+Left")?;
        // Back restores the selection while the original work stays centered.
        check_selection("访谈")?;
        open_node("395")?;
        check_selection("放映")?;
        win.title("工作台")?;
        // Only the week offers creation at an empty point on the time grid.
        win.click("773", "588")?;
        win.xdo(&["key", "--delay", "55", "q", "w", "z", "ctrl+a", "ctrl+c"])?;
        poll("calendar slot editor", || win.clipboard_matches("qwz"))?;
        win.key("Escape")?;
        win.key("alt+Left")?;
        check_selection("放映")?;
        win.key("i")?;
        // Reach the second row at the far right, beyond the intrinsic
        // width of its text. Enter explicitly centers the selected work.
        win.click("1028", "218")?;
        check_selection("访谈")?;
        win.key("Return")?;
        // Only after recentering is the scheduled prerequisite at the top.
        win.click("648", "215")?;
        check_selection("放映")?;
        ensure!(
            ws.cli(&["workspace", "head"])? == before,
            "inspecting dependencies changed work"
        );
        win.quit_with("ctrl+q")
    })
}
