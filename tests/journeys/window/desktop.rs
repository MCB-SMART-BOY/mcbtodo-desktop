//! Exercise the installed desktop entry without a user bus or a prepared Vault.
use super::*;

pub(super) fn run(scratch: &Path, bin: &Path) -> Result<()> {
    let ws = Workspace::new(bin, &scratch.join("desktop"))?;
    let binary = bin.join(DESKTOP);
    let open = || Window::launch(&ws, &binary, &["--setup"]);
    let head = || -> Result<Value> { Ok(serde_json::from_str(&ws.cli(&["workspace", "head"])?)?) };
    let stopped = || {
        poll("attached daemon exit", || {
            Ok(!ws.paths.socket_path().try_exists()?)
        })
    };
    let win = open()?;
    win.title("首次启动")?;
    ensure!(
        !ws.paths.vault_root().join(".mcb").try_exists()?
            && !ws.paths.socket_path().try_exists()?,
        "created a workspace or started a service before consent"
    );
    win.viewport("1360", "860")?;
    // The temporary path can wrap on another line. Activate the primary
    // action via its default key, independent of the size of the path.
    win.key("Return")?;
    win.title("工作台")?;
    let initial = head()?;
    ensure!(
        initial["seq"] == 0 && ws.paths.socket_path().exists(),
        "expected an empty live workspace"
    );
    win.click("790", "493")?;
    win.paste("准备首次评审")?;
    win.click("836", "521")?;
    win.title("工作台")?;
    let id = ws.cli(&["show", "准备首次评审", "--ids"])?;
    let id = id.trim();
    let show = || ws.json(&["show", id]);
    let added = show()?;
    ensure!(
        added["cursor"]["seq"] == 1 && added["rows"][0]["item"]["block"].is_null(),
        "new work unexpectedly scheduled"
    );

    // No --date for the desktop command. The isolated session uses TZ=UTC.
    let date = text(&added["date"])?;
    // Keep the inspector docked while exercising the time presets.
    win.key("F8")?;
    win.click("1180", "220")?;
    // Presets edit locally. Cancel must not consume a workspace version.
    // Past hours disappear from the preset row. Choose a future date so
    // all four buttons are present even when running after 16:00 UTC.
    let probe_day = date.parse::<chrono::NaiveDate>()? + chrono::TimeDelta::days(2);
    win.paste(&format!("{probe_day} 09:00"))?;
    win.click("1242", "396")?; // 14:00
    win.click("1296", "459")?; // 90 分
    ensure!(head()?["seq"] == 1, "a preset wrote the local draft");
    // The inspector and sidebar toggles only change the layout. Reopening the editor
    // restores its local time and duration until the user cancels.
    for (x, y) in [
        ("1327", "66"),
        ("170", "826"),
        ("25", "834"),
        ("1335", "835"),
    ] {
        win.click(x, y)?;
    }
    let check_time = |expected: &str| -> Result<()> {
        win.xdo(&["key", "--delay", "60", "ctrl+a", "ctrl+c"])?;
        poll(&format!("time field {expected}"), || {
            win.clipboard_matches(expected)
        })
    };
    check_time(&format!("{probe_day} 14:00"))?;
    win.xdo(&["key", "Tab"])?;
    check_time("15:30")?;
    win.key("Escape")?;
    ensure!(
        head()?["seq"] == 1,
        "cancelled a draft but wrote a time block"
    );
    win.key("t")?;
    win.paste_at_cursor("09:30")?;
    win.xdo(&["key", "Tab"])?;
    win.paste_at_cursor("11:15")?;
    win.key("Return")?;
    win.title("工作台")?;
    poll("direct schedule", || Ok(head()?["seq"] == 2))?;
    let scheduled = show()?;
    let item = &scheduled["rows"][0]["item"];
    ensure!(
        scheduled["cursor"]["seq"] == 2
            && item["status"] == "todo"
            && item["block"]["start"] == format!("{date}T09:30:00Z")
            && item["block"]["end"] == format!("{date}T11:15:00Z"),
        "unexpected schedule {scheduled}"
    );
    win.quit_with("ctrl+q")?;
    stopped()?;

    // Only interrupt a child we explicitly started. The GUI must recover
    // from a stale endpoint without changing the root or replaying a write.
    let mut service = ws.start()?;
    let win = open()?;
    win.title("工作台")?;
    service.stop()?;
    win.title("工作台 · 重连中")?;
    // The settings route owns its key bindings. Reconnect here without
    // leaving the page, then check the original work and cursor.
    win.viewport("1360", "860")?;
    win.key("ctrl+comma")?;
    win.title("设置 · 重连中")?;
    win.click("551", "564")?;
    win.xdo(&["key", "F5"])?;
    win.title("设置")?;
    win.key("Escape")?;
    win.title("工作台")?;
    ensure!(
        head()? == scheduled["cursor"],
        "reconnect changed workspace or cursor"
    );
    win.key("e")?;
    win.paste("后续评审")?;
    win.key("Return")?;
    poll("renamed", || {
        Ok(show()?["rows"][0]["item"]["title"] == "后续评审")
    })?;
    // A CLI read can see the commit before the window has consumed its
    // receipt. Wait for the UI to accept input before the next command.
    win.title("工作台")?;
    win.key("u")?;
    poll("undid rename", || {
        Ok(show()?["rows"][0]["item"]["title"] == "准备首次评审")
    })?;
    win.title("工作台")?;
    // The work list advances by one day. Paging the week would skip seven.
    win.key("F8")?;
    win.key("Page_Down")?;
    win.key("m")?;
    win.paste("14:00")?;
    win.xdo(&["key", "Tab"])?;
    win.paste_at_cursor("15:30")?;
    win.key("Return")?;
    let tomorrow = date.parse::<chrono::NaiveDate>()?.succ_opt().unwrap();
    poll("carry forward to tomorrow", || {
        Ok(show()?["rows"][0]["item"]["block"]["start"] == format!("{tomorrow}T14:00:00Z"))
    })?;
    win.title("工作台")?;
    win.key("u")?;
    poll("restore yesterday's schedule", || {
        Ok(show()?["rows"][0]["item"]["block"] == item["block"])
    })?;
    win.title("工作台")?;
    win.xdo(&["key", "g"])?;
    win.key("g")?;
    for key in ["F6", "F7", "F9", "F8", "F4", "F4"] {
        win.key(key)?;
    }
    win.key("x")?;
    poll("desktop completion", || {
        Ok(show()?["rows"][0]["item"]["status"] == "completed")
    })?;
    let completed = show()?;
    let cursor = &completed["cursor"];
    ensure!(
        cursor["root"] == initial["root"]
            && cursor["epoch"] == initial["epoch"]
            && cursor["seq"] == 7
            && completed["rows"][0]["item"]["block"] == item["block"],
        "completion lost the original schedule or workspace"
    );
    win.quit_with("ctrl+q")?;
    stopped()?;
    let win = open()?;
    win.title("工作台")?;
    let reopened = show()?;
    ensure!(
        reopened["cursor"] == *cursor
            && reopened["rows"][0]["item"] == completed["rows"][0]["item"],
        "reopening the desktop changed committed work"
    );
    win.quit_with("ctrl+q")?;
    stopped()?;

    // After restore, both directories have the same root identity. Their
    // different epochs let the CLI prove which copy the desktop selected.
    let backup = scratch.join("backup");
    let backup = backup.to_str().context("backup path")?;
    let archive = ws.cli(&["backup", backup])?;
    let win = Window::launch(&ws, &binary, &["--choose", "--vault", backup])?;
    win.title("恢复工作区")?;
    ensure!(head()? == *cursor, "switched before confirming restore");
    win.key("Return")?;
    win.title("核对新工作区")?;
    ensure!(head()? == *cursor, "restore selected a copy before review");
    win.key("Return")?;
    win.title("工作台")?;
    let restored = head()?;
    ensure!(
        restored["root"] == cursor["root"]
            && restored["epoch"] != cursor["epoch"]
            && restored["seq"] == 8
            && show()?["rows"][0]["item"] == completed["rows"][0]["item"],
        "restore did not retain the work in a new epoch"
    );
    // Change the send key in settings. Exercise it after a full process restart.
    win.viewport("1360", "860")?;
    win.key("ctrl+comma")?;
    win.title("设置")?;
    win.key("ctrl+f")?;
    win.paste("换行")?;
    win.key("Return")?;
    win.click("1078", "300")?; // Ctrl Enter at device level
    win.click("634", "175")?; // Scope
    win.click("1001", "300")?; // override with Enter
    win.click("688", "175")?; // Conversation inherits the scope
    win.click("634", "175")?;
    win.click("922", "300")?; // remove the scope override
    win.key("ctrl+f")?;
    win.paste("工具审批")?;
    win.key("Return")?;
    win.click("1107", "466")?; // restrict work attachments for this User + Scope
    let attachments_blocked = || -> Result<bool> {
        for entry in fs::read_dir(ws.paths.state_dir())? {
            let entry = entry?;
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("agent-access-")
            {
                let rules: Value = serde_json::from_slice(&fs::read(entry.path())?)?;
                if rules["block_focus"] == true {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    };
    poll("work attachment restriction saved", attachments_blocked)?;
    win.key("ctrl+f")?;
    win.paste("没有这项设置")?;
    win.key("Escape")?; // close only the settings search
    win.title("设置")?;
    win.key("Escape")?;
    win.title("工作台")?;
    ensure!(head()? == restored, "settings changed the workspace");
    win.quit_with("ctrl+q")?;
    stopped()?;
    let original = ws.paths.vault_root();
    let source = ws.cli(&[
        "--vault",
        original.to_str().context("original path")?,
        "workspace",
        "head",
    ])?;
    ensure!(
        serde_json::from_str::<Value>(&source)? == *cursor
            && ws.cli(&["backup", "--verify", backup])? == archive,
        "restore modified the source or the archive"
    );
    let win = open()?;
    win.title("工作台")?;
    ensure!(head()? == restored, "reopened the wrong copy after restore");
    ensure!(
        attachments_blocked()?,
        "lost local restriction after restart"
    );
    win.key("ctrl+l")?;
    win.title("会话")?;
    win.viewport("1360", "860")?;
    win.paste("完成评审")?;
    // Interrupt an in-progress title edit. Enter should save the name,
    // with the unfinished multiline note still in the composer.
    win.click("334", "66")?;
    win.paste("评审记录")?;
    win.key("ctrl+comma")?;
    win.title("设置")?;
    win.key("Escape")?;
    win.title("会话")?;
    win.key("Return")?;
    poll("restored chat title editor", || {
        Ok(connect::chat(&ws)?["title"] == "评审记录")
    })?;
    let before = connect::chat(&ws)?;
    win.xdo(&["key", "Return"])?;
    win.paste_at_cursor("明天跟进")?;
    ensure!(connect::chat(&ws)? == before, "Enter submitted a draft");
    win.key("ctrl+Return")?;
    poll("Ctrl Enter sent one multiline note after restart", || {
        let chat = connect::chat(&ws)?;
        Ok(chat["messages"][0]["user"] == true
            && chat["messages"][0]["text"] == "完成评审\n明天跟进")
    })?;
    ensure!(head()? == restored, "a local note changed the workspace");
    win.quit_with("ctrl+q")?;
    stopped()
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn segmented_shift_keeps_every_row_until_confirmed() -> Result<()> {
    scenario(|ws, gui| {
        ws.cli(&["workspace", "init", "多段整体改期"])?;
        let _daemon = ws.start()?;
        let id = ws.cli(&["add", "一次阅读", "--ids"])?;
        let id = id.trim();
        let day = chrono::NaiveDate::parse_from_str(DATE, "%F")?;
        let tomorrow = day.succ_opt().unwrap();
        let later = tomorrow.succ_opt().unwrap();
        // The first destination is the second original. No intermediate
        // schedule may be observed or used to compute the second move.
        ws.cli(&[
            "--timezone",
            "UTC",
            "schedule",
            id,
            &format!("{day}T09:00"),
            "10:00",
        ])?;
        ws.cli(&[
            "--timezone",
            "UTC",
            "schedule",
            id,
            &format!("{tomorrow}T09:00"),
            "10:00",
            "--append",
        ])?;
        let get = || -> Result<Value> { Ok(ws.json(&["show", id])?["rows"][0]["item"].take()) };
        let original = get()?;
        let before = ws.cli(&["workspace", "head"])?;
        let win = Window::open(ws, gui, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        for key in ["F8", "v", "m", "Escape"] {
            win.key(key)?;
        }
        ensure!(ws.cli(&["workspace", "head"])? == before);
        win.key("m")?;
        win.key("Return")?;
        win.title("共享计划 · 草案")?;
        ensure!(get()? == original);
        let plans = ws.json(&["plan", "list"])?;
        let plan = text(&plans["plans"][0]["id"])?;
        let check = |selected: bool| -> Result<bool> {
            let draft = ws.json(&["plan", "show", plan])?;
            let rows = list(&draft["rows"])?;
            Ok(rows.len() == 2
                && rows
                    .iter()
                    .all(|r| r["id"] == id && r["selected"] == selected))
        };
        ensure!(check(true)?);
        win.key("1")?;
        poll("deselect both segments", || check(false))?;
        win.title("共享计划 · 草案")?;
        win.key("2")?;
        poll("reselect both segments", || check(true))?;
        win.title("共享计划 · 草案")?;
        win.key("Return")?;
        win.title("共享计划 · 待采纳")?;
        ensure!(get()? == original);
        win.key("ctrl+Return")?;
        win.title("工作台 · 已采纳")?;
        let moved = get()?;
        ensure!(
            moved["block"]["start"] == format!("{tomorrow}T09:00:00Z")
                && moved["extra_blocks"][0]["start"] == format!("{later}T09:00:00Z")
                && list(&moved["extra_blocks"])?.len() == 1,
            "incomplete group shift {moved}"
        );
        win.key("u")?;
        win.title("共享计划 · 待撤回")?;
        ensure!(get()? == moved);
        win.key("ctrl+Return")?;
        win.title("工作台 · 已撤回")?;
        let restored = get()?;
        ensure!(
            restored["block"] == original["block"]
                && restored["extra_blocks"] == original["extra_blocks"]
        );
        win.quit_with("ctrl+q")
    })
}

pub(super) fn decisions(ws: &Workspace, gui: &Path) -> Result<()> {
    ws.cli(&["workspace", "init", "排期"])?;
    let _daemon = ws.start()?;
    ws.cli(&["workspace", "scope", "Review"])?;
    let a = ws.cli(&["add", "Alpha", "--ids"])?;
    let b = ws.cli(&["add", "Bravo", "--ids"])?;
    let item = |id: &str| -> Result<Value> {
        Ok(ws.json(&["show", id.trim()])?["rows"][0]["item"].take())
    };
    let both_empty =
        || -> Result<bool> { Ok(item(&a)?["block"].is_null() && item(&b)?["block"].is_null()) };
    let win = Window::open(ws, gui, &["--timezone", "UTC"])?;
    win.title("工作台")?;
    // Scope navigation and a round trip through every representation must
    // never publish anything or silently change the target of the next edit.
    let original = ws.cli(&["workspace", "head"])?;
    for key in ["F8", "Down", "F7", "F9", "ctrl+shift+s", "Down", "Return"] {
        win.key(key)?;
    }
    win.title("工作台")?;
    win.key("alt+Left")?;
    win.title("工作台")?;
    for key in ["F6", "F8"] {
        win.key(key)?;
    }
    ensure!(
        ws.cli(&["workspace", "head"])? == original,
        "navigation wrote to the workspace"
    );
    // An unfinished form is bound to its scope and item, even when a
    // different scope has no work. The next Enter must still target Bravo.
    win.key("e")?;
    win.paste("Bravo updated")?;
    for key in [
        "ctrl+s", "Down", "Return", "ctrl+s", "Up", "Return", "Escape", "Return",
    ] {
        win.key(key)?;
    }
    poll("scoped edit preserved", || {
        Ok(item(&b)?["title"] == "Bravo updated" && item(&a)?["title"] == "Alpha")
    })?;
    win.title("工作台")?;
    win.key("u")?;
    poll("undo scoped edit", || Ok(item(&b)?["title"] == "Bravo"))?;
    win.title("工作台")?;
    // Restoring a location or closing an overlay never writes to the Vault.
    let unchanged = ws.cli(&["workspace", "head"])?;
    for k in [
        "space", "Down", "Escape", "F1", "Escape", "ctrl+h", "Escape", "ctrl+l",
    ] {
        win.key(k)?;
    }
    win.title("会话")?;
    win.key("alt+Left")?;
    win.title("工作台")?;
    win.key("ctrl+i")?;
    win.title("会话")?;
    win.key("ctrl+o")?;
    win.title("工作台")?;
    ensure!(
        ws.cli(&["workspace", "head"])? == unchanged,
        "browsing committed an edit"
    );
    win.key("ctrl+shift+z")?;
    poll("redo scoped edit", || {
        Ok(item(&b)?["title"] == "Bravo updated")
    })?;
    win.title("工作台")?;
    win.key("ctrl+z")?;
    poll("undo after redo", || Ok(item(&b)?["title"] == "Bravo"))?;
    win.title("工作台")?;
    win.key("Up")?;
    // Choose B first. Order must survive the preview and publish together.
    for key in [
        "Down", "v", "Up", "space", "F9", "F7", "F6", "F8", "Return", "Return",
    ] {
        win.key(key)?;
    }
    win.title("共享计划 · 草案")?;
    for key in ["F9", "F7", "F6", "F8"] {
        win.key(key)?;
        win.title("共享计划 · 草案")?;
    }
    ensure!(both_empty()?, "draft leaked into the schedule");
    win.key("Return")?;
    win.title("共享计划 · 待采纳")?;
    ensure!(both_empty()?, "review leaked into the schedule");
    win.key("ctrl+Return")?;
    win.title("工作台 · 已采纳")?;
    ensure!(
        item(&b)?["block"]["start"] == format!("{}T09:00:00Z", DATE)
            && item(&a)?["block"]["start"] == format!("{}T10:00:00Z", DATE),
        "batch schedule out of selection order"
    );
    win.key("ctrl+p")?;
    win.key("Return")?;
    win.title("共享计划 · 待撤回")?;
    win.key("ctrl+Return")?;
    win.title("工作台 · 已撤回")?;
    ensure!(both_empty()?, "batch undo left one of the two blocks");
    // Resolve focus by search, not by depending on the order after undo.
    let select = |name: &str| -> Result<()> {
        win.key("ctrl+k")?;
        win.paste(name)?;
        win.key("Return")
    };
    select("Alpha")?;
    win.key("t")?;
    win.key("Return")?;
    poll("first reservation", || Ok(!item(&a)?["block"].is_null()))?;
    // The first reservation leaves the previous plan visible. Do not open
    // search while the reservation receipt is still in flight.
    win.title("工作台 · 已撤回")?;
    select("Bravo")?;
    win.key("t")?;
    win.key("Return")?;
    // A single schedule can run alongside the first one without
    // producing a new shared plan or changing the first item.
    poll("direct parallel schedule", || {
        Ok(item(&a)?["block"] == item(&b)?["block"] && !item(&b)?["block"].is_null())
    })?;
    win.title("工作台 · 已撤回")?;
    // A local date preview is disposable. Moving and undoing the entire group
    // must never depend on which row happens to be focused the next morning.
    select("Alpha")?;
    // Dismissing the independent lookup preserves the current selection
    // without limiting the list to a one-row result.
    for key in [
        "ctrl+k", "Escape", "v", "j", "m", "Right", "Escape", "m", "Return",
    ] {
        win.key(key)?;
    }
    win.title("共享计划 · 草案")?;
    let original = item(&a)?["block"].clone();
    ensure!(
        original == item(&b)?["block"] && original["start"] == format!("{}T09:00:00Z", DATE),
        "shift applied before review"
    );
    win.key("Return")?;
    win.key("ctrl+Return")?;
    win.title("工作台 · 已采纳")?;
    let moved = item(&a)?["block"].clone();
    let next = chrono::NaiveDate::parse_from_str(DATE, "%F")?
        .succ_opt()
        .unwrap();
    ensure!(
        moved["start"] == format!("{next}T09:00:00Z") && moved == item(&b)?["block"],
        "time gap changed on shift"
    );
    win.key("Page_Down")?;
    win.key("u")?;
    win.title("共享计划 · 待撤回")?;
    ensure!(item(&b)?["block"] == moved, "undo skipped review");
    win.key("ctrl+Return")?;
    win.title("工作台 · 已撤回")?;
    ensure!(
        item(&a)?["block"] == original && item(&b)?["block"] == original,
        "undo did not restore both blocks"
    );
    win.key("ctrl+shift+z")?;
    win.title("共享计划 · 待重做")?;
    ensure!(item(&a)?["block"] == original, "redo skipped review");
    win.key("Escape")?;
    win.title("共享计划 · 草案")?;
    ensure!(item(&b)?["block"] == original, "cancel published a redo");
    win.key("Escape")?;
    win.key("ctrl+shift+z")?;
    win.title("共享计划 · 待重做")?;
    win.key("ctrl+Return")?;
    win.title("工作台 · 已采纳")?;
    ensure!(
        item(&a)?["block"] == moved && item(&b)?["block"] == moved,
        "incomplete redo"
    );
    // A clock-only replacement in a populated form uses the target date.
    select("Alpha")?;
    win.key("ctrl+shift+p")?;
    win.paste("plan +2d")?;
    win.key("Return")?;
    win.paste("12:00")?;
    win.xdo(&["key", "Tab"])?;
    win.paste_at_cursor("13:00")?;
    win.key("Return")?;
    let target = next + chrono::Days::new(2);
    poll("relative move keeps target date", || {
        Ok(item(&a)?["block"]["start"] == format!("{target}T12:00:00Z"))
    })?;
    ensure!(item(&b)?["block"] == moved, "command changed another row");
    win.quit_with("ctrl+q")
}

#[test]
#[ignore = "needs current and previous cores plus Xvfb (cargo xtask gui)"]
fn upgrade_from_previous_core_keeps_history_and_requires_fresh_authorization() -> Result<()> {
    let scratch = private_dir()?;
    let previous = PathBuf::from(
        std::env::var_os("MCB_PREVIOUS_RUNTIME_DIR")
            .context("set MCB_PREVIOUS_RUNTIME_DIR to the verified IPC 5 core directory")?,
    );
    let old = Workspace::new(&previous, scratch.path())?;
    let ws = Workspace::new(&runtime_dir()?, scratch.path())?;
    let gui = desktop_binary()?;
    let open = |args: &[&str]| Window::launch_with_runtime(&ws, &gui, args, Some(&ws.bin));
    let read = |owner: &Workspace, args: &[&str]| -> Result<Value> {
        Ok(serde_json::from_str(&owner.cli(args)?)?)
    };
    // Previous upgrades may already have selected the default output name.
    // Discover it as the source and never replace it on conversion or retry.
    let source = old.paths.data_dir().join("upgraded-workspace");
    let location = source.to_str().context("legacy workspace path")?;
    old.cli(&["--vault", location, "workspace", "init", "交接"])?;
    old.cli(&["--vault", location, "workspace", "use"])?;
    let first = old.cli(&["add", "起草", "--ids"])?;
    let final_id = old.cli(&["add", "定稿", "--after", first.trim(), "--ids"])?;
    let show = ["show", final_id.trim()];
    let item = &old.json(&show)?["rows"][0];
    ensure!(item["blocked_by"][0] == first.trim());
    let member = read(&old, &["user", "add", "甲"])?;
    let user = text(&member["id"])?;
    let grant = read(&old, &["grant", user, "--rights", "read,write"])?;
    old.cli(&["session", "open", user, "--out", "previous.ticket"])?;
    let body = "# 评审资料\n请核对中文原文。\n";
    let resource: Value =
        serde_json::from_str(&old.input(&["workspace", "resource", "put"], Some(body))?)?;
    let document = text(&resource["created"][0])?;
    let proposal = old.cli(&[
        "plan",
        "draft",
        "--due",
        first.trim(),
        "2027-04-05",
        "--ids",
    ])?;
    let preview = ["plan", "show", proposal.trim()];
    let pending = old.cli(&["workspace", "add", "核对未决提交", "--prepare"])?;
    let request: Value = serde_json::from_str(&pending)?;
    // The old caller lost its reply. Only receipt lookup can settle it.
    drop(old.input(&["workspace", "apply"], Some(&pending))?);
    let receipt = read(
        &old,
        &["workspace", "receipt", text(&request["request_id"])?],
    )?;
    let previous_plan = old.json(&preview)?;
    let before = read(&old, &["workspace", "head"])?;
    let selection = ws.paths.state_dir().join("workspace.json");
    let initial = fs::read(&selection)?;
    let manifest = source.join(".mcb/manifest.toml");
    let untouched = fs::read(&manifest)?;
    let win = open(&["--vault", source.to_str().context("source path")?])?;
    win.title("升级工作区")?;
    win.quit_with("ctrl+w")?;
    ensure!(fs::read(&selection)? == initial && fs::read(&manifest)? == untouched);
    let win = open(&["--week"])?;
    win.title("升级工作区")?;
    win.key("Return")?;
    win.title("核对新工作区")?;
    ensure!(
        fs::read(&selection)? == initial && fs::read(&manifest)? == untouched,
        "conversion selected the new epoch before confirmation"
    );
    // Cancelling review releases the source owner and keeps both copies.
    win.quit_with("ctrl+w")?;
    ensure!(read(&old, &["workspace", "head"])? == before);
    let backup = old.paths.data_dir().join("pre-upgrade-workspace");
    ensure!(
        read(
            &old,
            &[
                "--vault",
                backup.to_str().context("backup path")?,
                "workspace",
                "head"
            ]
        )? == before,
        "the original executable could not read the cold copy"
    );
    let first_copy = old
        .paths
        .data_dir()
        .join("upgraded-workspace-2/.mcb/manifest.toml");
    let first_manifest = fs::read(&first_copy)?;
    let win = open(&["--setup"])?;
    win.title("升级工作区")?;
    win.key("Return")?;
    win.title("核对新工作区")?;
    ensure!(fs::read(&selection)? == initial && fs::read(&first_copy)? == first_manifest);
    win.key("Return")?;
    win.title("工作台 · 草案")?;
    let head = read(&ws, &["workspace", "head"])?;
    ensure!(
        head["root"] == before["root"]
            && head["epoch"] != before["epoch"]
            && head["seq"] == before["seq"].as_u64().context("source seq")? + 1
            && ws.json(&show)?["rows"][0] == *item
            && fs::read(&selection)? != initial
    );
    let retained = read(
        &ws,
        &["workspace", "receipt", text(&receipt["request_id"])?],
    )?;
    ensure!(retained["commit"] == receipt["commit"] && retained["created"] == receipt["created"]);
    ensure!(ws.cli(&["workspace", "resource", "read", document])? == body);
    let draft = ws.json(&preview)?;
    ensure!(
        draft["status"] == "draft"
            && draft["id"] == previous_plan["id"]
            && draft["rows"] == previous_plan["rows"]
            && draft["proof"] != previous_plan["proof"]
    );
    ensure!(ws.input(&["workspace", "apply"], Some(&pending)).is_err());
    ensure!(read(&ws, &["workspace", "head"])? == head);
    // Before the first new write it is still safe to stop the new core and
    // reselect the untouched directory with its original program.
    win.quit_with("ctrl+q")?;
    poll("release converted service before rollback", || {
        Ok(!ws.paths.socket_path().try_exists()?)
    })?;
    let selected: Value = serde_json::from_slice(&fs::read(&selection)?)?;
    ensure!(
        Path::new(text(&selected["path"])?) == ws.paths.data_dir().join("upgraded-workspace-3")
            && fs::read(&manifest)? == untouched
            && fs::read(&first_copy)? == first_manifest,
        "retry replaced the source or the cancelled copy, or selected a different destination"
    );
    old.cli(&[
        "--vault",
        source.to_str().context("source path")?,
        "workspace",
        "use",
    ])?;
    ensure!(read(&old, &["workspace", "head"])? == before && old.json(&show)?["rows"][0] == *item);
    ws.cli(&["--vault", text(&selected["path"])?, "workspace", "use"])?;
    let win = open(&["--setup"])?;
    win.title("工作台 · 草案")?;
    ensure!(read(&ws, &["workspace", "head"])? == head);
    let grants = read(&ws, &["grants"])?;
    ensure!(
        list(&grants)?
            .iter()
            .any(|g| g["id"] == grant["id"] && g["revoked"] == true)
    );
    let sessions = read(&ws, &["session", "list"])?;
    ensure!(
        list(&sessions)?
            .iter()
            .any(|s| s["user"] == user && s["closed"] == true)
    );
    let former = ws.authenticated(scratch.path().join("previous.ticket"));
    ensure!(former.cli(&show).is_err() && read(&ws, &["workspace", "head"])? == head);
    ws.cli(&["grant", user, "--rights", "read,write"])?;
    ws.cli(&["session", "open", user, "--out", "current.ticket"])?;
    let active = ws.authenticated(scratch.path().join("current.ticket"));
    ensure!(active.json(&show)?["rows"][0] == *item && former.cli(&show).is_err());
    win.quit_with("ctrl+q")?;
    poll("converted service exit", || {
        Ok(!ws.paths.socket_path().try_exists()?)
    })?;
    let win = open(&["--setup"])?;
    win.title("工作台 · 草案")?;
    ensure!(
        read(&ws, &["workspace", "head"])?["epoch"] == head["epoch"]
            && active.json(&show)?["rows"][0] == *item
            && fs::read(&manifest)? == untouched
    );
    win.quit_with("ctrl+q")
}
