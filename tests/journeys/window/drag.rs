//! Real pointer input on a fixed viewport and UTC date. Verify each change
//! through a separate client, including gestures that must leave no write.
use super::*;

fn drag(win: &Window, from: (u32, u32), to: (u32, u32), cancel: bool) -> Result<()> {
    let point = |(x, y): (u32, u32)| {
        win.xdo(&[
            "mousemove",
            "--window",
            &win.window,
            &x.to_string(),
            &y.to_string(),
        ])
    };
    point(from)?;
    win.xdo(&["mousedown", "1"])?;
    // Cross GPUI's drag threshold on the source and let the preview paint.
    let before = win.frame()?;
    point((from.0 + 9, from.1))?;
    win.transition(&before, "drag start")?;
    let started = win.frame()?;
    point(to)?;
    win.transition(&started, "drag preview")?;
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
    // Saturday on the 8-hour grid. The first drop adds the weekly progress
    // band and refits the timeline. Target the centre of each half hour on
    // its own grid, and pick up the scheduled block well inside the card.
    let first_chip = (335, 821);
    let empty_nine = (1110, 353);
    let scheduled_card = (1110, 399);
    let (nine, later) = ((1110, 380), (1110, 490));
    let unchanged = head()?;
    drag(&win, first_chip, empty_nine, true)?;
    ensure!(head()? == unchanged, "Escape published the drag");
    drag(&win, first_chip, empty_nine, false)?;
    check_time("09:00", "10:00")?;
    win.title("工作台")?;
    drag(&win, scheduled_card, later, false)?;
    check_time("10:30", "11:30")?;
    win.title("工作台")?;
    // Use the visible undo control rather than the keyboard.
    win.click("760", "811")?;
    check_time("09:00", "10:00")?;
    win.title("工作台")?;
    // The remaining unscheduled chip slid into the first position.
    drag(&win, first_chip, nine, false)?;
    poll("second parallel drop committed", || {
        Ok(item(&b)?["block"] == item(&a)?["block"])
    })?;
    win.title("工作台")?;
    check_time("09:00", "10:00")?;
    win.quit_with("ctrl+q")
}
