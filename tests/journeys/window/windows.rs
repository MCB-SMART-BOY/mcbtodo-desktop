//! Drive two native windows in the same process. Xvfb has no window manager,
//! so target focus explicitly and observe page changes by X ID, not stacking.
use super::*;

pub(super) fn run(ws: &Workspace, binary: &Path) -> Result<()> {
    ws.cli(&["workspace", "init", "工作室"])?;
    let _daemon = ws.start()?;
    let created: Value = serde_json::from_str(&ws.cli(&["workspace", "scope", "设计"])?)?;
    let scope = text(&created["created"][0])?;
    let work = ws.cli(&["--scope", scope, "add", "复核原型", "--ids"])?;
    let work = work.trim();
    let head = || ws.cli(&["workspace", "head"]);
    let cursor = head()?;
    let win = Window::open(ws, binary, &[])?;
    let first = win.window.as_str();
    let windows = || visible_windows(&win.display, win.client.0.id());
    let key = |id: &str, key: &str| win.xdo(&["windowfocus", id, "key", "--delay", "30", key]);
    let title = |id: &str, state: &str| win.window_title(id, state, Some("工作室 / 设计"));

    // Opening the default Scope twice would hide a failure to inherit location.
    win.window_title(first, "工作台", Some("工作室"))?;
    win.key("ctrl+shift+s")?;
    win.key("Down")?;
    win.key("Return")?;
    title(first, "工作台")?;
    key(first, "ctrl+shift+n")?;
    let mut second = String::new();
    poll("second desktop window", || {
        let ids = windows()?;
        if ids.len() != 2 || !ids.iter().any(|id| id == first) {
            return Ok(false);
        }
        second = ids
            .into_iter()
            .find(|id| id != first)
            .context("distinct window IDs")?;
        Ok(true)
    })?;
    title(&second, "工作台")?;
    key(&second, "ctrl+l")?;
    title(&second, "会话")?;
    title(first, "工作台")?;
    key(first, "ctrl+s")?;
    title(first, "目录")?;
    title(&second, "会话")?;
    key(first, "Escape")?;
    title(first, "工作台")?;
    ensure!(head()? == cursor, "window navigation committed work");

    // Both windows must discover an external draft without navigation. Review
    // is local to the first window, while the decision must reach both.
    let plan = ws.cli(&[
        "--scope", scope, "plan", "draft", "--due", work, DATE, "--ids",
    ])?;
    let draft = head()?;
    title(first, "工作台 · 草案")?;
    title(&second, "会话 · 草案")?;
    key(first, "ctrl+p")?;
    title(first, "共享计划 · 草案")?;
    key(first, "Return")?;
    title(first, "共享计划 · 待采纳")?;
    title(&second, "会话 · 草案")?;
    // Even a new window opened during confirmation sees the existing draft.
    // It must not inherit the first window's permission to finish this review.
    key(first, "ctrl+shift+n")?;
    let mut late = String::new();
    poll("additional window during review", || {
        let ids = windows()?;
        if let Some(id) = ids.into_iter().find(|id| id != first && id != &second) {
            late = id;
            Ok(true)
        } else {
            Ok(false)
        }
    })?;
    title(&late, "工作台 · 草案")?;
    key(&late, "ctrl+w")?;
    poll("additional window closed", || Ok(windows()?.len() == 2))?;
    title(first, "共享计划 · 待采纳")?;
    ensure!(head()? == draft, "preview committed work");
    key(first, "ctrl+Return")?;
    title(first, "工作台 · 已采纳")?;
    title(&second, "会话 · 已采纳")?;
    ensure!(
        ws.json(&["--scope", scope, "plan", "show", plan.trim()])?["status"] == "applied"
            && ws.json(&["--scope", scope, "show", work])?["rows"][0]["item"]["due"] == DATE,
        "the committed plan did not update the selected work"
    );
    let committed = head()?;

    // Close the original window and continue from the same committed state.
    key(first, "ctrl+w")?;
    poll("only the second desktop window remains", || {
        Ok(windows()? == [second.as_str()])
    })?;
    title(&second, "会话 · 已采纳")?;
    key(&second, "Escape")?;
    title(&second, "工作台 · 已采纳")?;
    ensure!(
        head()? == committed,
        "closing the first window or navigating the second committed work"
    );
    win.quit_with("ctrl+q")
}

// After windowmove Xvfb can briefly return two identical frames with a
// black strip above a displaced timeline. Require the top bar to be drawn.
fn top_bar_visible(frame: &[u8]) -> bool {
    let bar = &frame[..8 * 240];
    !bar[..240].iter().all(|&pixel| pixel == 0) && Window::painted(bar)
}

// At 1200×780 the first item starts just below the 90px toolbar, to the
// right of the 200px sidebar. Compare its checkbox and title in our 240×156
// captures. Focus, sidebar hover and repainting the exposed bottom of the
// window must not count as observing the completion.
fn first_row(frame: &[u8]) -> Vec<u8> {
    frame.as_chunks::<240>().0[18..27]
        .iter()
        .flat_map(|line| &line[41..90])
        .copied()
        .collect()
}

fn wait_for_row_change(win: &Window<'_>, id: &str, before: &[u8], label: &str) -> Result<Vec<u8>> {
    let start = Instant::now();
    let mut previous = Vec::new();
    let mut changed = 0;
    let observed = poll_for(label, Duration::from_secs(10), || {
        let frame = win.frame_for(id)?;
        if !top_bar_visible(&frame) {
            previous.clear();
            return Ok(false);
        }
        let row = first_row(&frame);
        changed = row
            .iter()
            .zip(before)
            .filter(|(a, b)| a.abs_diff(**b) > 4)
            .count();
        let ready = changed >= 10 && Window::painted(&row) && row == previous;
        previous = row;
        Ok(ready)
    });
    let status = format!(
        "{label} after {:?}, {changed} changed pixels",
        start.elapsed()
    );
    observed.with_context(|| status.clone())?;
    eprintln!("{status}");
    Ok(previous)
}

// Both windows start at the same cursor. The second observes the new state
// using its own GUI query, independently of the first window's receipt.
pub(super) fn completion(
    ws: &Workspace,
    viewer: &Workspace,
    binary: &Path,
    runtime: Option<&Path>,
    grant: Option<&str>,
) -> Result<()> {
    let query = |args: &[&str]| -> Result<Value> { Ok(serde_json::from_str(&ws.cli(args)?)?) };
    let identity: Value = serde_json::from_str(&viewer.cli(&["whoami"])?)?;
    let a = ws.cli(&["add", "撰写报告", "--ids"])?;
    let a = a.trim();
    let restricted = grant.is_some();
    // The local manager also acts through a concrete grant in IPC 9. Check
    // its identity independently of the completion receipt, just as for
    // the member's explicitly issued read/write grant.
    let grants = query(&["grants"])?;
    let expected_rights = if restricted {
        serde_json::json!(["read", "write"])
    } else {
        serde_json::json!(["manage"])
    };
    let mut eligible = list(&grants)?.iter().filter(|row| {
        row["revoked"] == false
            && row["user"] == identity["user"]["id"]
            && row["scope"] == identity["scope"]
            && row["rights"] == expected_rights
    });
    let expected = text(&eligible.next().context("missing fixture grant")?["id"])?;
    ensure!(
        eligible.next().is_none()
            && grant.is_none_or(|id| id == expected)
            && identity["user"]["owner"] == !restricted
            && identity["session"].is_string() == restricted,
        "unexpected fixture identity or grant"
    );
    let b = if restricted {
        let child = query(&["workspace", "scope", "私有"])?;
        ws.cli(&[
            "add",
            "内部复核",
            "--after",
            a,
            "--to",
            text(&child["created"][0])?,
            "--ids",
        ])?
    } else {
        ws.cli(&["add", "内部复核", "--after", a, "--ids"])?
    };
    let b = b.trim();
    let before = query(&["workspace", "head"])?;
    let win = Window::launch_with_runtime(viewer, binary, &["--date", DATE], runtime)?;
    win.title("工作台")?;
    // Keep the second window's first row visible above the raised first
    // window. Xvfb need not preserve obscured window contents.
    win.viewport("1360", "740")?;
    win.xdo(&["windowmove", &win.window, "0", "160"])?;
    ensure!(
        viewer.cli(&["next", "--ids"])?.trim() == a,
        "wrong initial work"
    );
    win.xdo(&["key", "ctrl+shift+n"])?;
    let mut second = String::new();
    let windows = || visible_windows(&win.display, win.client.0.id());
    poll("second workbench", || {
        let ids = windows()?;
        if let Some(id) = ids.into_iter().find(|id| id != &win.window) {
            second = id;
            return Ok(true);
        }
        Ok(false)
    })?;
    win.window_title(&second, "工作台", None)?;
    win.xdo(&[
        "windowmove",
        &second,
        "0",
        "0",
        "windowraise",
        &second,
        "windowfocus",
        "--sync",
        &second,
        "mousemove",
        "2",
        "2",
    ])?;
    // Two identical frames immediately after F8 can still be the timeline.
    // Observe that layout first, then require the switch to the Work list.
    let mut initial = Vec::new();
    poll("second workbench painted", || {
        let frame = win.frame_for(&second)?;
        let stable = frame == initial && top_bar_visible(&frame);
        initial = frame;
        Ok(stable)
    })?;
    win.xdo(&["key", "F8"])?;
    let pending = wait_for_row_change(
        &win,
        &second,
        &first_row(&initial),
        "second window entered Work list",
    )?;
    // The first window completes the same work, as owner or delegated member.
    win.xdo(&["windowraise", &win.window, "windowfocus", &win.window])?;
    win.key("F8")?;
    let start = Instant::now();
    win.key("x")?;
    poll("owner CLI saw the newly eligible work", || {
        Ok(ws.cli(&["next", "--ids"])?.trim() == b)
    })?;
    eprintln!(
        "completion visible to owner CLI after {:?}, restricted={restricted}",
        start.elapsed()
    );
    win.title("工作台")?;
    win.xdo(&["key", "ctrl+w"])?;
    poll(
        "first window closed",
        || Ok(windows()? == [second.as_str()]),
    )?;
    ensure!(
        ws.paths.socket_path().try_exists()?,
        "closing the first window stopped the service"
    );
    let mut win = win;
    win.window = second;
    win.xdo(&["windowfocus", "--sync", &win.window])?;
    // CLI visibility doesn't mean this window has refreshed yet. Wait for
    // its rows to change before starting a draft bound to its current cursor.
    wait_for_row_change(
        &win,
        &win.window,
        &pending,
        "second window work list updated",
    )?;
    win.title("工作台")?;
    win.key("ctrl+l")?;
    win.title("会话")?;
    // A changed frame cannot prove the X11 paste reached the composer.
    // Type the ASCII command and copy it back on this fresh private display.
    // Only the application can put /next on the clipboard here.
    eprintln!("starting /next after {:?}", start.elapsed());
    win.xdo(&[
        "key", "--delay", "40", "slash", "n", "e", "x", "t", "ctrl+a", "ctrl+c",
    ])?;
    poll("second window composer contains /next", || {
        let out = win
            .tool("/usr/bin/xclip")
            .args(["-out", "-selection", "clipboard"])
            .output()?;
        Ok(out.status.success() && out.stdout == b"/next")
    })?;
    win.xdo(&["key", "Right"])?;
    let submitted = Instant::now();
    win.key("Return")?;
    let mut count = 0;
    poll("second window answered /next", || {
        let chat = connect::chat(viewer)?;
        count = chat["messages"].as_array().map_or(0, Vec::len);
        Ok(chat["messages"][1]["user"] == false)
    })
    .with_context(|| {
        format!(
            "window {:?}, {count} archived messages after {:?}",
            win.window_name(&win.window),
            submitted.elapsed()
        )
    })?;
    eprintln!(
        "second window answered /next after {:?}",
        submitted.elapsed()
    );
    win.title("会话")?;
    let chat = connect::chat(viewer)?;
    let messages = list(&chat["messages"])?;
    ensure!(
        messages.len() == 2 && messages[0]["text"] == "/next",
        "button polluted the conversation"
    );
    let reply = text(&messages[1]["text"])?;
    let visible = viewer.cli(&["next", "--ids"])?;
    if restricted {
        ensure!(
            visible.is_empty()
                && reply.contains("暂无")
                && !chat.to_string().contains("内部复核")
                && !chat.to_string().contains(b),
            "restricted GUI exposed private work"
        );
    } else {
        ensure!(
            visible.trim() == b && reply.contains("内部复核") && !reply.contains("撰写报告"),
            "second window missed the newly eligible work: {reply}"
        );
    }
    let audit = query(&["audit"])?;
    let receipt = list(&audit)?.last().context("completion receipt")?;
    ensure!(
        receipt["cursor"]["seq"].as_u64() == before["seq"].as_u64().map(|seq| seq + 1)
            && receipt["completed"] == serde_json::json!([a])
            && receipt["unlocked"] == serde_json::json!([b])
            && receipt["actor"]["user"] == identity["user"]["id"]
            && receipt["actor"]["session"] == identity["session"]
            && receipt["actor"]["scope"] == identity["scope"]
            && receipt["actor"]["grant"] == expected
            && receipt["actor"]["input"] == "sdk",
        "expected one SDK completion with the original identity, got {receipt}"
    );
    if let Some(grant) = grant {
        ws.cli(&["revoke", grant])?;
        poll("revoked GUI no longer shows the scope", || {
            Ok(win.window_name(&win.window)?.trim() == "mcbtodo · 会话 · 无访问权限")
        })?;
        ensure!(
            connect::chat(viewer)? == chat,
            "revocation changed the local conversation"
        );
    }
    win.quit_with("ctrl+q")
}
