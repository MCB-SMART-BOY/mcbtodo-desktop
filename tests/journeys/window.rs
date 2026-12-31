//! Run GPUI on a private X server. Screen changes only synchronize input.
//! Read durable state back through the CLI or the local conversation archive.
mod center;
mod connect;
pub(crate) use connect::connect;
mod desktop;
mod drag;
#[cfg(feature = "inbox")]
mod inbox;
mod install;
mod journal;
#[cfg(feature = "team")]
mod rail;
mod remote;
#[cfg(feature = "vault-sources")]
mod sources;
mod windows;

use super::*;
const DESKTOP: &str = "mcbtodo-desktop";

struct Window<'a> {
    first_paint: Duration,
    ws: &'a Workspace,
    display: String,
    window: String,
    client: Process,
    _server: Process,
}

impl<'a> Window<'a> {
    fn open(ws: &'a Workspace, binary: &Path, args: &[&str]) -> Result<Self> {
        Self::launch(ws, binary, &[&["--date", DATE][..], args].concat())
    }

    fn launch(ws: &'a Workspace, binary: &Path, args: &[&str]) -> Result<Self> {
        Self::launch_with_runtime(ws, binary, args, None)
    }

    fn launch_with_runtime(
        ws: &'a Workspace,
        binary: &Path,
        args: &[&str],
        core_dir: Option<&Path>,
    ) -> Result<Self> {
        let runtime = ws.paths.home_dir().join("run");
        fs::create_dir_all(&runtime)?;
        fs::set_permissions(&runtime, fs::Permissions::from_mode(0o700))?;
        let (server, display) = private_display(ws.paths.home_dir(), "1400x900x24")?;
        // Some Xvfb builds set the framebuffer but leave the virtual output
        // at 1280×1024. Windows render at full size while pointer warps clamp
        // to x=1279. Match the output before GPUI discovers its display.
        let geometry = || -> Result<bool> {
            let output = ws
                .command("/usr/bin/xrandr")
                .env("DISPLAY", &display)
                .arg("--current")
                .output()?;
            ensure!(output.status.success(), "cannot query Xvfb output");
            let text = std::str::from_utf8(&output.stdout)?;
            Ok(text.contains("current 1400 x 900") && text.contains("1400x900+0+0"))
        };
        if !geometry()? {
            for args in [
                &[
                    "--newmode",
                    "mcb",
                    "108",
                    "1400",
                    "1424",
                    "1472",
                    "1520",
                    "900",
                    "903",
                    "909",
                    "926",
                ][..],
                &["--addmode", "screen", "mcb"],
                &["--output", "screen", "--mode", "mcb"],
            ] {
                let status = ws
                    .command("/usr/bin/xrandr")
                    .env("DISPLAY", &display)
                    .args(args)
                    .status()
                    .context("setting private Xvfb output with xrandr")?;
                ensure!(status.success(), "cannot set Xvfb output: {args:?}");
            }
        }
        ensure!(
            geometry()?,
            "Xvfb framebuffer and output must both be 1400×900"
        );
        {
            use x11rb::{
                connection::Connection,
                protocol::xproto::{AtomEnum, PropMode},
                wrapper::ConnectionExt,
            };
            let (server, screen) = x11rb::connect(Some(&display))?;
            server
                .change_property8(
                    PropMode::REPLACE,
                    server.setup().roots[screen].root,
                    AtomEnum::RESOURCE_MANAGER,
                    AtomEnum::STRING,
                    b"Xft.dpi: 96\n",
                )?
                .check()?;
        }
        let mut command = ws.command(binary.to_str().context("GUI executable path")?);
        if let Some(dir) = core_dir {
            command.env("MCB_RUNTIME_DIR", dir);
        }
        // Only the project fixture adds a user-installed program. It must
        // never fall back to an executable from the developer's real HOME.
        let bin = ws.paths.home_dir().join("bin");
        if bin.join("project-probe").is_file() {
            command
                .env(
                    "PATH",
                    std::env::join_paths([
                        bin.as_path(),
                        Path::new("/usr/bin"),
                        Path::new("/bin"),
                    ])?,
                )
                .env("MCB_VAULT_TICKET", "synthetic-not-for-child")
                .env("MCB_NATIVE_TICKET", "synthetic-not-for-child");
        }
        let start = Instant::now();
        let mut client = Process(
            command
                .env("DISPLAY", &display)
                .env("XDG_SESSION_TYPE", "x11")
                .env("XDG_CACHE_HOME", ws.paths.cache_dir())
                .env("XDG_RUNTIME_DIR", runtime)
                .args(args)
                .spawn()
                .with_context(|| format!("starting {}", binary.display()))?,
        );
        let mut window = String::new();
        // A fresh Xvfb session can spend more than five seconds initializing
        // software rendering. A failed process must still fail immediately.
        poll_for("GUI window", Duration::from_secs(30), || {
            ensure!(client.0.try_wait()?.is_none(), "GUI exited during startup");
            if let Some(id) = visible_windows(&display, client.0.id())?.into_iter().next() {
                window = id;
                return Ok(true);
            }
            Ok(false)
        })?;
        let mut gui = Self {
            first_paint: Duration::ZERO,
            ws,
            display,
            window,
            client,
            _server: server,
        };
        gui.xdo(&["windowfocus", &gui.window])?;
        // Mapping a window can precede the first software-rendered frame.
        poll_for("initial GUI paint", Duration::from_secs(30), || {
            ensure!(
                gui.client.0.try_wait()?.is_none(),
                "GUI exited before first paint"
            );
            Ok(Self::painted(&gui.frame()?))
        })?;
        gui.first_paint = start.elapsed();
        Ok(gui)
    }

    fn tool(&self, path: &str) -> Command {
        let mut c = self.ws.command(path);
        c.env("DISPLAY", &self.display);
        c
    }

    fn xdo(&self, args: &[&str]) -> Result<()> {
        let mut tool = self.tool("/usr/bin/xdotool");
        // Some XKB layouts repeat F2 at the Alt level. xdotool resolves the
        // name to Alt+F2 even with --clearmodifiers. Send the physical key
        // from this private Xvfb server's active map, without changing it.
        if let Some((last, prefix)) = args.split_last()
            && prefix.contains(&"key")
            && let Some(n @ 1..=12) = last.strip_prefix('F').and_then(|s| s.parse::<u8>().ok())
        {
            let map = self
                .tool("/usr/bin/xkbcomp")
                .args(["-xkb", &self.display, "-"])
                .output()?;
            ensure!(map.status.success(), "cannot read Xvfb keymap");
            let name = format!("<FK{n:02}>");
            let code = std::str::from_utf8(&map.stdout)?
                .lines()
                .filter_map(|line| line.split_once('='))
                .find(|(key, _)| key.trim() == name)
                .with_context(|| format!("missing {name} in Xvfb keymap"))?
                .1
                .trim()
                .trim_end_matches(';')
                .parse::<u8>()?;
            tool.args(prefix).arg(code.to_string());
        } else {
            tool.args(args);
        }
        let status = tool.status()?;
        ensure!(status.success(), "X input failed for {args:?}");
        Ok(())
    }

    fn viewport(&self, width: &str, height: &str) -> Result<()> {
        let before = self.frame()?;
        self.xdo(&[
            "windowmove",
            &self.window,
            "0",
            "0",
            "windowsize",
            &self.window,
            width,
            height,
        ])?;
        self.settled_frame(&before, 0, "fixed desktop viewport", true)
    }

    fn point(&self, x: &str, y: &str) -> Result<()> {
        self.xdo(&["mousemove", "--window", &self.window, x, y])?;
        // A clipped warp can hit a neighbouring write action.
        use x11rb::protocol::xproto::ConnectionExt;
        let (server, _) = x11rb::connect(Some(&self.display))?;
        let point = server.query_pointer(self.window.parse()?)?.reply()?;
        ensure!(
            point.same_screen
                && point.win_x == x.parse::<i16>()?
                && point.win_y == y.parse::<i16>()?,
            "pointer clipped at {},{} instead of {x},{y}",
            point.win_x,
            point.win_y
        );
        Ok(())
    }

    fn click(&self, x: &str, y: &str) -> Result<()> {
        self.point(x, y)?;
        let before = self.frame()?;
        self.xdo(&["click", "1"])?;
        self.transition(&before, &format!("click at {x},{y}"))
    }

    fn painted(pixels: &[u8]) -> bool {
        let min = pixels.iter().copied().min().unwrap_or_default();
        let max = pixels.iter().copied().max().unwrap_or_default();
        max.saturating_sub(min) > 40
    }

    fn frame(&self) -> Result<Vec<u8>> {
        self.frame_for(&self.window)
    }

    fn frame_for(&self, window: &str) -> Result<Vec<u8>> {
        // ImageMagick may wait for a pointer pick when a crashed window
        // disappears. Keep captures bounded, even during error reporting.
        let mut data = tempfile::tempfile()?;
        let mut capture = Process(
            self.tool("/usr/bin/import")
                .args([
                    "-window", window, "-resize", "240x156!", "-depth", "8", "gray:-",
                ])
                .stdout(data.try_clone()?)
                .spawn()?,
        );
        poll("window capture", || {
            let Some(status) = capture.0.try_wait()? else {
                return Ok(false);
            };
            ensure!(status.success(), "window capture failed: {status}");
            Ok(true)
        })?;
        std::io::Seek::rewind(&mut data)?;
        let mut pixels = Vec::new();
        std::io::Read::read_to_end(&mut data, &mut pixels)?;
        ensure!(pixels.len() == 240 * 156, "incomplete window capture");
        Ok(pixels)
    }

    fn key(&self, key: &str) -> Result<()> {
        let before = self.frame()?;
        self.xdo(&["key", "--delay", "30", key])?;
        self.transition(&before, key)
    }

    fn title(&self, state: &str) -> Result<()> {
        self.window_title(&self.window, state, None)
    }

    fn window_name(&self, window: &str) -> Result<String> {
        let out = self
            .tool("/usr/bin/xdotool")
            .args(["getwindowname", window])
            .output()?;
        ensure!(out.status.success(), "GUI window {window} disappeared");
        Ok(String::from_utf8(out.stdout)?)
    }

    fn window_title(&self, window: &str, state: &str, scope: Option<&str>) -> Result<()> {
        let mut actual = String::new();
        let expected = format!("mcbtodo · {state}");
        poll(&format!("window title {expected}"), || {
            actual = self.window_name(window)?;
            // Setup screens have no Scope. Never use a prefix match here:
            // a draft, busy or disconnected title must not pass as ready.
            Ok(match actual.trim().split_once(" — ") {
                Some((title, path)) => {
                    title == expected && !path.is_empty() && scope.is_none_or(|s| s == path)
                }
                None => scope.is_none() && actual.trim() == expected,
            })
        })
        .with_context(|| {
            format!(
                "window {window}: expected {expected} in {scope:?}, saw {}",
                actual.trim()
            )
        })
    }

    fn transition(&self, before: &[u8], cause: &str) -> Result<()> {
        self.transition_from(before, 0, cause)
    }

    fn transition_from(&self, before: &[u8], offset: usize, cause: &str) -> Result<()> {
        self.settled_frame(before, offset, cause, false)
    }

    fn settled_frame(
        &self,
        before: &[u8],
        offset: usize,
        cause: &str,
        resizing: bool,
    ) -> Result<()> {
        // Demand a visible transition, then wait for any async UI redraw.
        // Ignore a blinking text caret. No reference bitmap is persisted.
        let mut last = None;
        let mut stable_since = Instant::now();
        let label = format!("GPUI transition after {cause}");
        poll_for(&label, Duration::from_secs(10), || {
            let frame = self.frame()?;
            // Xvfb may show a cleared surface for several frames during resize.
            // Never send a coordinate-based click into that transient surface.
            // Xvfb can also retain a cropped or black-padded copy of the
            // old surface. Require a painted far corner and a stable layout
            // over several refreshes before targeting any resized controls.
            if !Self::painted(&frame)
                || (resizing
                    && frame.as_chunks::<240>().0[149..153]
                        .iter()
                        .all(|row| row[232..237].iter().all(|p| *p == 0)))
            {
                last = None;
                return Ok(false);
            }
            let changed = |a: &[u8], b: &[u8]| {
                a.iter()
                    .zip(b)
                    .filter(|(x, y)| x.abs_diff(**y) > 4)
                    .take(10)
                    .count()
                    >= 10
            };
            let done = changed(&before[offset..], &frame[offset..])
                && last.as_deref().is_some_and(|old| !changed(old, &frame));
            if !done {
                stable_since = Instant::now();
            }
            last = Some(frame);
            Ok(done && (!resizing || stable_since.elapsed() >= Duration::from_millis(150)))
        })
    }

    fn paste(&self, value: &str) -> Result<()> {
        self.xdo(&["key", "ctrl+a"])?;
        self.paste_at_cursor(value)
    }

    fn clipboard_matches(&self, value: &str) -> Result<bool> {
        let out = self
            .tool("/usr/bin/xclip")
            .args(["-out", "-selection", "clipboard"])
            .output()?;
        Ok(out.status.success() && out.stdout == value.as_bytes())
    }

    fn set_clipboard(&self, value: &str) -> Result<Process> {
        // Keep the clipboard owner in the foreground, scoped to our display.
        let mut owner = Process(
            self.tool("/usr/bin/xclip")
                .args(["-quiet", "-in", "-selection", "clipboard"])
                .stdin(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?,
        );
        owner
            .0
            .stdin
            .take()
            .context("clipboard input")?
            .write_all(value.as_bytes())?;
        poll("private clipboard", || self.clipboard_matches(value))?;
        Ok(owner)
    }

    fn paste_at_cursor(&self, value: &str) -> Result<()> {
        // The X11 selection owner must outlive the asynchronous paste request.
        // An xdotool success only means the key events were sent.
        let _owner = self.set_clipboard(value)?;
        let before = self.frame()?;
        self.xdo(&["key", "--delay", "45", "ctrl+v"])?;
        self.transition(&before, "paste")
            .with_context(|| format!("GUI input {value:?}"))
    }

    fn check_item(&self, id: &str, label: &str, check: impl Fn(&Value) -> bool) -> Result<()> {
        poll(label, || Ok(check(&self.ws.show(id)?)))
            .with_context(|| format!("expected {label}, got {:?}", self.ws.show(id)))
    }

    fn close(self) -> Result<()> {
        self.quit_with("q")
    }

    fn quit_with(mut self, key: &str) -> Result<()> {
        self.xdo(&["key", key])?;
        poll_for("GUI exit", Duration::from_secs(15), || {
            let Some(status) = self.client.0.try_wait()? else {
                return Ok(false);
            };
            ensure!(status.success(), "desktop process {status}");
            Ok(true)
        })
    }
}

fn visible_windows(display: &str, pid: u32) -> Result<Vec<String>> {
    use x11rb::connection::Connection;
    use x11rb::errors::ReplyError;
    use x11rb::protocol::ErrorKind;
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt, MapState};

    // Xvfb runs without a window manager. Each GPUI window is a direct
    // child of the root. xdotool search can crash if a window closes
    // between QueryTree and GetProperty. Only ignore that window's BadWindow.
    let (conn, screen) = x11rb::connect(Some(display))?;
    let root = conn.setup().roots[screen].root;
    let property = conn.intern_atom(false, b"_NET_WM_PID")?.reply()?.atom;
    let mut ids = Vec::new();
    for id in conn.query_tree(root)?.reply()?.children {
        let visible = || -> std::result::Result<bool, ReplyError> {
            if conn.get_window_attributes(id)?.reply()?.map_state != MapState::VIEWABLE {
                return Ok(false);
            }
            let owner = conn
                .get_property(false, id, property, AtomEnum::CARDINAL, 0, 1)?
                .reply()?;
            Ok(owner
                .value32()
                .is_some_and(|mut values| values.next() == Some(pid)))
        };
        match visible() {
            Ok(true) => ids.push(id.to_string()),
            Ok(false) => {}
            Err(ReplyError::X11Error(e))
                if e.error_kind == ErrorKind::Window && e.bad_value == id => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(ids)
}

/// Includes input and capture overhead, excluding Xvfb startup and CLI checks.
pub(crate) fn measure(dir: &Path, desktop: &Path) -> Result<(Duration, Duration)> {
    let home = private_dir()?;
    let ws = Workspace::new(dir, home.path())?;
    ws.cli(&["workspace", "init", "Demo"])?;
    let mut daemon = ws.start()?;
    let a = ws.cli(&["add", "Draft", "--ids"])?;
    let b = ws.cli(&["add", "Check", "--after", a.trim(), "--ids"])?;
    let win = Window::open(&ws, desktop, &["--timezone", "UTC"])?;
    win.title("工作台")?;
    win.key("F8")?;
    win.key("x")?;
    let before = win.frame()?;
    let start = Instant::now();
    win.xdo(&["key", "--delay", "30", "Return"])?;
    win.transition(&before, "confirm completion")?;
    let update = start.elapsed();
    let done = ws.json(&["show", a.trim()])?;
    let next = ws.cli(&["next", "--ids"])?;
    ensure!(
        done["rows"][0]["item"]["id"] == a.trim()
            && done["rows"][0]["item"]["status"] == "completed"
            && next.trim() == b.trim(),
        "completion was not visible to the CLI: {done} / {next}"
    );
    let paint = win.first_paint;
    win.quit_with("ctrl+q")?;
    daemon.stop()?;
    Ok((paint, update))
}

fn single_root(ws: &Workspace, gui_binary: &Path) -> Result<()> {
    ws.cli(&["workspace", "init", "排期"])?;
    let mut daemon = ws.start()?;
    let scope: Value = serde_json::from_str(&ws.cli(&["workspace", "scope", "设计"])?)?;
    let design = text(&scope["created"][0])?;
    let work = ws.cli(&["add", "撰写", "--ids"])?;
    let work = work.trim();
    let next = ws.cli(&["add", "发布", "--after", work, "--ids"])?;
    let next = next.trim();
    let win = Window::open(ws, gui_binary, &["--timezone", "UTC"])?;
    // A relationship jump must consume the whole chord. A stray D would
    // open the deadline field and prevent the return trip to the same work.
    win.key("F9")?;
    win.xdo(&["key", "g"])?;
    win.key("r")?;
    win.key("ctrl+o")?;
    win.key("F6")?;
    win.key("ctrl+l")?;
    win.paste("/to")?;
    win.key("Tab")?;
    win.key("Return")?;
    win.title("会话")?;
    win.key("Escape")?;
    win.title("工作台")?;
    let mut agent = mcp::Session::handshake(ws)?;
    let board = agent.call("daily_workbench", serde_json::json!({"date":DATE}))?;
    let revision = &board["view"]["cursor"]["digest"];
    let screen = win.frame()?;
    let draft = agent.call(
        "daily_plan_draft",
        serde_json::json!({"edits":[
            {"action":"schedule","id":work,"expected_revision":revision,"start":"2026-12-19T10:00","end":"11:00"},
            {"action":"due","id":next,"expected_revision":revision,"date":"2026-12-20"}
        ]}),
    )?;
    win.transition(&screen, "incoming MCP draft")?;
    win.title("工作台 · 草案")?;
    let plan = text(&draft["id"])?;
    let read = || ws.json(&["plan", "show", plan]);
    let send = |line: &str| {
        win.paste(line)?;
        win.key("Return")
            .with_context(|| format!("GUI command {line}"))
    };
    win.key("c")?;
    win.title("会话 · 草案")?;
    win.paste("/toggle 2")?;
    win.key("Escape")?;
    win.key("ctrl+l")?;
    win.key("Return")?;
    poll("partial selection", || {
        Ok(read()?["rows"][1]["selected"] == false)
    })?;
    // The daemon can expose the new revision before the window has consumed
    // the reply. Wait for both before editing the next row or asking for review.
    win.title("会话 · 草案")?;
    send("/set 1 2026-12-19T13:00 14:00")?;
    poll("new time in draft", || {
        Ok(read()?["rows"][0]["edit"]["start"] == "2026-12-19T13:00")
    })
    .with_context(|| format!("expected updated time, got {:?}", read()))?;
    win.title("会话 · 草案")?;
    send("/review")?;
    win.title("会话 · 待采纳")?;
    win.key("ctrl+p")?;
    win.title("共享计划 · 待采纳")?;
    win.key("ctrl+l")?;
    win.title("会话 · 待采纳")?;
    ensure!(
        read()?["status"] == "draft"
            && ws.json(&["show", work])?["rows"][0]["item"]["block"].is_null(),
        "preview published a change"
    );
    ws.cli(&["edit", work, "复核"])?;
    // A caret blink or delayed scroll can change the frame while a review
    // still holds the old proof. Wait for the actual revocation.
    win.title("会话 · 草案")?;
    send("/confirm")?;
    win.title("会话 · 需处理")?;
    ensure!(read()?["status"] == "draft", "GUI used stale approval");
    send("/review")?;
    win.title("会话 · 待采纳")?;
    send("/confirm")?;
    win.title("会话 · 已采纳")?;
    poll("GUI published the selected change", || {
        Ok(read()?["status"] == "applied"
            && ws.json(&["show", work])?["rows"][0]["item"]["block"]["start"]
                == "2026-12-19T13:00:00Z"
            && ws.json(&["show", next])?["rows"][0]["item"]["due"].is_null())
    })?;
    daemon.stop()?;
    if ws.paths.socket_path().try_exists()? {
        fs::remove_file(ws.paths.socket_path())?;
    }
    // A listening socket does not mean the chat accepted the new service.
    // Observe both sides of reconnect, then verify the composer contents.
    win.title("会话 · 重连中")?;
    let _restarted = ws.start()?;
    win.xdo(&["key", "F5"])?;
    win.title("会话 · 已采纳")?;
    win.xdo(&[
        "key", "--delay", "40", "ctrl+a", "slash", "r", "e", "v", "i", "e", "w", "ctrl+a", "ctrl+c",
    ])?;
    poll("review command after reconnect", || {
        let out = win
            .tool("/usr/bin/xclip")
            .args(["-out", "-selection", "clipboard"])
            .output()?;
        Ok(out.status.success() && out.stdout == b"/review")
    })?;
    win.xdo(&["key", "Right"])?;
    win.key("Return")?;
    win.title("会话 · 待撤回")?;
    send("/confirm")?;
    win.title("会话 · 已撤回")?;
    poll("GUI undid across daemon restart", || {
        Ok(read()?["status"] == "undone"
            && ws.json(&["show", work])?["rows"][0]["item"]["block"].is_null())
    })?;
    send("/done")?;
    poll("GUI completion unlocked the dependent", || {
        Ok(ws.cli(&["next", "--ids"])?.trim() == next)
    })?;
    let audit: Value = serde_json::from_str(&ws.cli(&["audit"])?)?;
    let receipt = list(&audit)?.last().context("chat completion receipt")?;
    ensure!(
        receipt["actor"]["input"] == "sdk"
            && receipt["completed"] == serde_json::json!([work])
            && receipt["unlocked"] == serde_json::json!([next]),
        "chat and button did not use the same SDK completion"
    );
    let current = agent.call("daily_workbench", serde_json::json!({"date":DATE}))?;
    ensure!(
        current["view"] == ws.json(&["workbench", "--date", DATE])?,
        "MCP and CLI did not converge after the GUI completed the work"
    );
    agent.finish()?;
    // Switching from the picker must not submit or overwrite an unfinished
    // line. Restore the original input only in the scope where it was typed.
    win.paste("/add 根范围草稿")?;
    win.key("ctrl+s")?;
    win.key("Down")?;
    win.key("Return")?;
    win.paste("/add 设计草稿")?;
    win.key("ctrl+s")?;
    win.key("Up")?;
    win.key("Return")?;
    win.key("Return")?;
    poll("root input restored", || {
        Ok(ws.json(&["workbench", "--date", DATE])?["rows"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|r| r["item"]["title"] == "根范围草稿")))
    })?;
    win.key("ctrl+s")?;
    win.key("Down")?;
    win.key("Return")?;
    // The root write advanced the workspace, so the first Enter must
    // retain the old input and request a fresh acknowledgement.
    win.key("Return")?;
    let scope = Some("排期 / 设计");
    win.window_title(&win.window, "会话 · 需处理", scope)?;
    let rows = ws.json(&["workbench", "--date", DATE])?;
    ensure!(
        !list(&rows["rows"])?
            .iter()
            .any(|r| r["item"]["title"] == "设计草稿"),
        "stale scope input published without review"
    );
    win.key("Return")?;
    poll("scoped input restored", || {
        let rows = ws.json(&["workbench", "--date", DATE])?;
        Ok(list(&rows["rows"])?
            .iter()
            .any(|r| r["item"]["title"] == "设计草稿" && r["item"]["home"] == design))
    })?;
    // The CLI sees the commit before the window necessarily receives its
    // reply. Closing during a pending write is intentionally rejected.
    win.window_title(&win.window, "会话", scope)?;
    win.quit_with("ctrl+q")
}

fn append(path: &Path, note: &str) -> Result<()> {
    writeln!(fs::OpenOptions::new().append(true).open(path)?, "\n{note}")?;
    Ok(())
}

fn edits(ws: &Workspace, gui_binary: &Path) -> Result<()> {
    let _daemon = ws.init_ui()?;
    let win = Window::open(ws, gui_binary, &["--agenda"])?;
    win.key("a")?;
    win.paste("测试编辑时取消")?;
    win.key("Escape")?;
    ensure!(
        ws.cli(&["next", "--ids"])?.is_empty(),
        "cancelled edit persisted"
    );
    win.key("a")?;
    win.paste("编写交付说明")?;
    win.key("Return")?;
    let first = ws.cli(&["show", "编写交付说明", "--ids"])?;
    let a = first.trim();
    win.check_item(a, "new work", |v| {
        v["item"]["status"] == "todo" && v["blocks"] == serde_json::json!([])
    })?;
    win.key("f")?;
    win.paste("提交复核")?;
    win.key("Return")?;
    let child = ws.cli(&["show", "提交复核", "--ids"])?;
    let b = child.trim();
    win.check_item(b, "blocked follow-up", |v| {
        v["item"]["blocked"] == true && v["prerequisites"][0]["id"] == a
    })?;
    win.key("Escape")?;
    win.key("d")?;
    win.paste("2026-12-20")?;
    win.key("Return")?;
    win.check_item(a, "due date", |v| {
        v["item"]["deadline"]["value"] == "2026-12-20"
    })?;
    win.key("s")?;
    win.key("Return")?;
    ensure!(
        list(&ws.show(a)?["blocks"])?.is_empty(),
        "preview changed the schedule"
    );
    win.key("Return")?;
    win.check_item(a, "new block", |v| {
        v["blocks"][0]["when"]["start"] == "2026-12-19T09:00:00+08:00"
    })?;
    win.key("m")?;
    win.paste("2026-12-19 09:30")?;
    win.key("Return")?;
    ensure!(
        ws.show(a)?["blocks"][0]["when"]["start"] == "2026-12-19T09:00:00+08:00",
        "move preview changed the block"
    );
    win.key("Return")?;
    win.check_item(a, "moved block", |v| {
        v["blocks"][0]["when"]["start"] == "2026-12-19T09:30:00+08:00"
    })?;
    win.key("x")?;
    win.key("Return")?;
    win.check_item(a, "completion", |v| v["item"]["status"] == "completed")?;
    win.check_item(b, "unlocked work", |v| v["item"]["blocked"] == false)?;
    win.key("o")?;
    win.key("Return")?;
    win.check_item(b, "reblocked work", |v| v["item"]["blocked"] == true)?;
    win.key("c")?;
    win.paste("整理发布记录")?;
    win.key("Return")?;
    poll("note in inbox", || {
        Ok(ws.json(&["inbox"])?["items"][0]["title"] == "整理发布记录")
    })?;
    win.key("Return")?;
    win.key("Return")?;
    poll("filed inbox item", || {
        Ok(list(&ws.json(&["inbox"])?["items"])?.is_empty())
    })?;
    ensure!(
        ws.json(&["show", "整理发布记录"])?["data"]["item"]["status"] == "todo",
        "inbox filing"
    );
    win.close()
}

fn resume(ws: &Workspace, gui_binary: &Path) -> Result<()> {
    let mut daemon = ws.init_ui()?;
    let id = ws.cli(&["add", "整理评审结论", "--ids"])?;
    let id = id.trim();
    let prerequisite = ws.cli(&["add", "核对会议记录", "--ids"])?;
    ws.cli(&["due", id, "2026-12-18"])?;
    ws.cli(&["schedule", id, "2026-12-18T09:30", "10:45"])?;
    let win = Window::open(ws, gui_binary, &["--review"])?;
    win.title("工作详情")?;
    win.key("m")?;
    win.key("Return")?;
    win.title("确认修改")?;
    ensure!(
        ws.show(id)?["blocks"][0]["when"]["start"] == "2026-12-18T09:30:00+08:00",
        "early publication"
    );
    win.key("Return")?;
    win.check_item(id, "carryover", |v| {
        v["blocks"][0]["when"]["start"] == "2026-12-19T09:30:00+08:00"
            && v["blocks"][0]["when"]["end"] == "2026-12-19T10:45:00+08:00"
            && v["item"]["deadline"]["value"] == "2026-12-18"
    })?;
    win.title("工作详情")?;
    win.key("n")?;
    win.title("编辑")?;
    win.key("Return")?;
    win.check_item(id, "removed schedule", |v| {
        v["blocks"] == serde_json::json!([])
    })?;
    // A separate client can already see the write while the desktop is
    // still fetching its new revision. Restart only after that read.
    win.title("工作详情")?;
    daemon.stop()?;
    let _restarted = ws.start()?;
    // Reconnect directly. A read for the service probe can finish before
    // the window has an editable target again. Send the shortcut only once.
    let before = win.frame()?;
    win.title("工作详情")?;
    win.xdo(&["key", "--delay", "30", "ctrl+z"])?;
    win.title("确认撤回")?;
    win.transition(&before, "ctrl+z")?;
    ensure!(
        ws.show(id)?["blocks"] == serde_json::json!([]),
        "undo before confirmation"
    );
    win.key("Return")?;
    win.check_item(id, "restored schedule", |v| {
        v["blocks"][0]["when"]["start"] == "2026-12-19T09:30:00+08:00"
    })?;
    win.title("工作详情")?;
    win.key("b")?;
    win.paste("核对会议记录")?;
    win.key("Return")?;
    win.title("确认修改")?;
    ensure!(
        list(&ws.show(id)?["prerequisites"])?.is_empty(),
        "early dependency write"
    );
    win.key("Return")?;
    win.check_item(id, "blocked", |v| {
        v["item"]["blocked"] == true && v["prerequisites"][0]["id"] == prerequisite.trim()
    })?;
    win.title("工作详情")?;
    win.key("F9")?;
    win.title("工作详情")?;
    win.key("shift+b")?;
    win.key("Return")?;
    win.title("确认修改")?;
    win.key("Return")?;
    win.check_item(id, "unblocked", |v| v["item"]["blocked"] == false)?;
    win.title("工作详情")?;
    win.key("e")?;
    win.paste("已过期的标题")?;
    let file = ws.unit(id)?;
    append(&file, "An external addition.")?;
    let expected = fs::read(&file)?;
    win.key("Return")?;
    win.title("请检查")?;
    win.key("Escape")?;
    win.title("工作详情")?;
    // Follow the stale edit prompt: refresh and reselect this exact item.
    // Search reads fresh details independently, so the pre-refresh
    // details title cannot be mistaken for permission to close the window.
    win.xdo(&["key", "r"])?;
    win.key("ctrl+k")?;
    win.title("全局搜索")?;
    win.paste(&format!("#{id}"))?;
    win.key("Return")?;
    win.title("工作详情")?;
    ensure!(
        fs::read(&file)? == expected,
        "stale GUI edit overwrote external addition"
    );
    win.close()
}

fn plans(ws: &Workspace, gui_binary: &Path) -> Result<()> {
    let mut daemon = ws.init_ui()?;
    let board = Board::seed(ws)?;
    let win = Window::open(ws, gui_binary, &[])?;
    // The initial paint can still be the asynchronous workspace refresh.
    win.title("工作区")?;
    // GPUI sets the title before presenting the frame. Use the exact
    // open/closed state so a late details paint cannot mask Escape.
    win.xdo(&["key", "Return"])?;
    win.title("工作详情")?;
    win.xdo(&["key", "Escape"])?;
    win.title("工作区")?;
    win.key("p")?;
    win.key("e")?;
    win.paste("10:30")?;
    win.xdo(&["key", "Tab"])?;
    win.paste("11:15")?;
    win.key("Return")?;
    let current = || ws.json(&["plan", "show", &board.plan]);
    poll("edited plan without conflict", || {
        Ok(list(&current()?["conflicts"])?.is_empty())
    })?;
    win.key("j")?;
    win.key("j")?;
    win.key("space")?;
    ensure!(
        current()?["rows"][2]["selected"] == false,
        "third row still selected"
    );
    win.key("Return")?;
    ensure!(board.check(ws, "draft")?, "preview committed changes");
    win.key("ctrl+Return")?;
    poll("GUI applied plan", || board.check(ws, "applied"))?;
    daemon.stop()?;
    let _restarted = ws.start()?;
    win.key("p")?;
    win.key("u")?;
    win.key("ctrl+Return")?;
    poll("GUI undid plan", || board.check(ws, "undone"))?;
    win.key("z")?;
    win.key("Return")?;
    let plans = ws.json(&["plan", "list"])?;
    let plan = list(&plans["plans"])?
        .iter()
        .find(|p| p["source"] == "GUI")
        .context("GUI-created draft")?;
    let id = text(&plan["id"])?;
    let read = || ws.json(&["plan", "show", id]);
    ensure!(
        read()?["rows"][0]["id"] == board.report,
        "incorrect GUI selection"
    );
    win.key("a")?;
    win.paste("校对数据")?;
    win.xdo(&["key", "Tab"])?;
    win.paste("16:30")?;
    win.xdo(&["key", "Tab"])?;
    win.paste("17:00")?;
    win.key("Return")?;
    ensure!(
        list(&read()?["rows"])?.len() == 2,
        "GUI did not append a row"
    );
    win.key("Return")?;
    ws.cli(&[
        "plan",
        "revise",
        id,
        "--proof",
        text(&read()?["proof"])?,
        "--only",
        "1",
    ])?;
    win.key("ctrl+Return")?;
    ensure!(
        read()?["status"] == "draft" && read()?["rows"][1]["selected"] == false,
        "stale confirmation overwrote new revision"
    );
    win.key("r")?;
    win.key("Return")?;
    let file = ws.unit(&board.report)?;
    append(&file, "Changed after preview.")?;
    let expected = fs::read(&file)?;
    win.key("ctrl+Return")?;
    win.key("r")?;
    ensure!(
        read()?["status"] == "draft" && !list(&read()?["issues"])?.is_empty(),
        "external edit missed"
    );
    win.key("space")?;
    win.key("j")?;
    win.key("space")?;
    win.key("Return")?;
    win.key("ctrl+Return")?;
    poll("partial re-approval", || Ok(read()?["status"] == "applied"))?;
    ensure!(
        fs::read(file)? == expected
            && ws.show(&board.check)?["blocks"][0]["when"]["start"] == "2026-12-19T16:30:00+08:00",
        "partial re-approval lost external edit"
    );
    win.close()
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn multiline_document_keeps_the_caret_visible_after_resizing() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "放映检查"])?;
        let _daemon = ws.start()?;
        let win = Window::open(ws, binary, &[])?;
        win.key("ctrl+s")?;
        win.title("目录")?;
        win.key("m")?;
        let lines = (1..=24)
            .map(|n| format!("第 {n:02} 行  影展交接与放映检查。"))
            .collect::<Vec<_>>()
            .join("\n");
        win.paste(&lines)?;
        for (width, height) in [
            ("480", "380"),
            ("768", "510"),
            ("1350", "838"),
            ("480", "380"),
        ] {
            win.viewport(width, height)?;
        }
        win.key("ctrl+Home")?;
        win.key("ctrl+End")?;
        let before = win.frame()?;
        win.xdo(&["type", "--delay", "40", "ENDVERIFIED"])?;
        // The visible end of the document must repaint, beyond a blinking
        // caret. A successful CLI read alone also passes when typing offscreen.
        poll("last line repainted after typing", || {
            let frame = win.frame()?;
            // The scrollbar itself fades after scrolling. Compare only
            // the text region of frame_for's 240 by 156 grayscale sample.
            let (old_rows, _) = before.as_chunks::<240>();
            let (new_rows, _) = frame.as_chunks::<240>();
            Ok(old_rows
                .iter()
                .zip(new_rows)
                .skip(40)
                .take(63)
                .flat_map(|(a, b)| a[40..208].iter().zip(&b[40..208]))
                .filter(|(a, b)| a.abs_diff(**b) > 12)
                .count()
                > 40)
        })?;
        win.key("ctrl+Return")?;
        let expected = format!("{lines}ENDVERIFIED");
        poll("single saved revision includes the visible suffix", || {
            let state: Value = serde_json::from_str(&ws.cli(&["workspace", "show"])?)?;
            let Some(doc) = list(&state["resources"])?.first() else {
                return Ok(false);
            };
            Ok(state["cursor"]["seq"] == 1
                && ws.cli(&["workspace", "resource", "read", text(&doc["id"])?])? == expected)
        })?;
        win.title("目录")?;
        win.quit_with("ctrl+q")
    })
}

fn environment(ws: &Workspace, binary: &Path) -> Result<()> {
    ws.cli(&["workspace", "init", "研究室"])?;
    let _daemon = ws.start()?;
    let snapshot =
        || -> Result<Value> { Ok(serde_json::from_str(&ws.cli(&["workspace", "show"])?)?) };
    let win = Window::open(ws, binary, &[])?;
    win.key("ctrl+s")?;
    win.title("目录")?;
    let markdown = "# 研究室\n\n核对同一对象在多个集合中的身份。";
    for (key, value, seq) in [("n", "验证集", 1), ("m", markdown, 2)] {
        win.key(key)?;
        win.paste(value)?;
        win.key("ctrl+Return")?;
        poll("Scope edit published", || {
            Ok(snapshot()?["cursor"]["seq"] == seq)
        })?;
        win.title("目录")?;
    }
    let state = snapshot()?;
    let root = &state["cursor"]["root"];
    ensure!(
        list(&state["scopes"])?
            .iter()
            .any(|s| s["home"] == *root && s["name"] == "验证集"),
        "missing child Scope"
    );
    let doc = &state["resources"][0];
    let id = text(&doc["id"])?;
    ensure!(
        doc["home"] == *root
            && doc["media"] == "text/markdown"
            && list(&state["relations"])?
                .iter()
                .any(|r| r["kind"] == "describes" && r["source"] == *root && r["target"] == id)
            && ws.cli(&["workspace", "resource", "read", id])? == markdown,
        "wrong Markdown revision or scope description"
    );
    for key in ["F2", "2", "3", "F2", "ctrl+l"] {
        win.key(key)?;
    }
    let send = |win: &Window, line: &str| -> Result<()> {
        win.title("会话")?;
        win.paste(line)?;
        win.key("Return")?;
        win.title("会话")
    };
    send(&win, "/notes")?;
    win.key("ctrl+n")?;
    send(&win, "/chat-title 交付复核")?;
    win.quit_with("ctrl+q")?;

    // The reopened GUI must be able to select the first thread by position.
    // Read the resulting order via a separate shell, without parsing local files.
    let win = Window::open(ws, binary, &["--chat"])?;
    send(&win, "/switch 2")?;
    send(&win, "/chat-title 范围核对")?;
    win.quit_with("ctrl+q")?;
    let shell: Value = serde_json::from_str(&ws.input(&["shell"], Some("/sessions\n/exit\n"))?)?;
    let threads = text(&shell["message"])?;
    ensure!(
        threads.lines().count() == 2
            && threads.starts_with("1 · 范围核对 · 2 条")
            && threads.contains("2 · 交付复核 · 0 条"),
        "unexpected reopened conversations: {threads}"
    );
    ensure!(
        snapshot()? == state,
        "browsing or reopening changed the workspace"
    );
    Ok(())
}

fn chat_archive(ws: &Workspace) -> Result<PathBuf> {
    fs::read_dir(ws.paths.state_dir())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|f| f.to_string_lossy().starts_with("chats-"))
                && p.extension().is_some_and(|f| f == "json")
        })
        .context("private chat archive")
}

#[test]
#[ignore = "requires mcbtodo and private Xvfb"]
fn local_note_stays_editable_if_the_archive_fails_during_submission() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "本机记录"])?;
        let _daemon = ws.start()?;
        let mut desk = mcbtodo_client::desk::Desk::open(
            &ws.paths,
            ws.paths.vault_root(),
            chrono_tz::UTC,
            Some(DATE.parse()?),
        )?;
        desk.send("历史记录")?;
        let archive = chat_archive(ws)?;
        let backup = archive.with_extension("saved");
        let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
        win.title("会话")?;
        win.paste("交接草稿")?;
        // Interrupt the private archive after editing, before saving the turn.
        fs::rename(&archive, &backup)?;
        fs::create_dir(&archive)?;
        win.key("Return")?;
        win.title("会话")?;
        win.xdo(&["key", "--delay", "40", "End", "x", "ctrl+a", "ctrl+c"])?;
        poll("local note remains editable and can be copied", || {
            let result = win
                .tool("/usr/bin/xclip")
                .args(["-out", "-selection", "clipboard"])
                .output()?;
            Ok(result.status.success() && result.stdout == "交接草稿x".as_bytes())
        })?;
        fs::remove_dir(&archive)?;
        let history = fs::read(&backup)?;
        fs::rename(&backup, &archive)?;
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.key("Escape")?;
        win.title("会话")?;
        win.key("ctrl+q")?;
        win.title("会话 · 未保存输入")?;
        win.quit_with("ctrl+d")?;
        ensure!(
            fs::read(&archive)? == history,
            "discard altered the saved archive"
        );
        Ok(())
    })
}

fn scenario(run: impl FnOnce(&Workspace, &Path) -> Result<()>) -> Result<()> {
    let scratch = private_dir()?;
    run(
        &Workspace::new(&runtime_dir()?, scratch.path())?,
        &desktop_binary()?,
    )
}

fn markdown(run: impl FnOnce(&Workspace, &Path) -> Result<()>) -> Result<()> {
    scenario(|ws, gui| {
        run(ws, gui)?;
        ws.cli(&["validate"])?;
        Ok(())
    })
}

fn named_writer(ws: &Workspace, gui_binary: &Path) -> Result<()> {
    shell::interactive(ws, |peer| {
        let win = Window::open(peer, gui_binary, &["--chat", "--timezone", "UTC"])?;
        win.paste("/agent writer")?;
        win.key("Return")?;
        win.title("会话")?;
        win.paste("/ask --focus rewrite")?;
        win.key("Return")?;
        win.title("会话 · 草案")?;
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn split_install_and_service_discovery() -> Result<()> {
    let scratch = private_dir()?;
    install::run(scratch.path(), &runtime_dir()?, &desktop_binary()?)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn shared_workspace_in_independent_windows() -> Result<()> {
    scenario(windows::run)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn drag_preview_move_cancel_and_overlap() -> Result<()> {
    scenario(drag::run)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn scope_navigation_and_conversations() -> Result<()> {
    scenario(environment)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn journal_revisions_and_linked_work() -> Result<()> {
    scenario(journal::run)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn batch_decisions_and_atomic_undo() -> Result<()> {
    scenario(desktop::decisions)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn first_launch_service_loss_restore_and_reopen() -> Result<()> {
    let scratch = private_dir()?;
    let staged = install::stage(scratch.path(), &runtime_dir()?, &desktop_binary()?)?;
    desktop::run(scratch.path(), &staged.portable)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn named_shell_agent_draft() -> Result<()> {
    scenario(named_writer)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn scope_mcp_conflict_restart_and_undo() -> Result<()> {
    scenario(single_root)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn markdown_edits() -> Result<()> {
    markdown(edits)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn markdown_calendar_switches_views_without_modifying_the_selected_block() -> Result<()> {
    markdown(|ws, binary| {
        let _daemon = ws.init_ui()?;
        let id = ws.cli(&["add", "跨视图定位", "--ids"])?;
        let id = id.trim();
        ws.cli(&["schedule", id, "2026-12-19T09:15", "10:30"])?;
        let before = ws.show(id)?;
        let win = Window::open(ws, binary, &["--markdown"])?;
        win.viewport("1350", "838")?;
        win.key("F7")?;
        win.title("工作详情")?;
        for key in ["ctrl+3", "ctrl+1", "ctrl+2"] {
            win.key(key)?;
            win.title("工作详情")?;
        }
        // Compare the seven day labels across real history traversals. The
        // viewport excludes the toolbar hover state and the live clock.
        let days = || -> Result<Vec<u8>> {
            Ok(win.frame()?.as_chunks::<240>().0[18..25]
                .iter()
                .flat_map(|row| row[90..231].iter().copied())
                .collect())
        };
        let week = days()?;
        win.click("563", "65")?;
        let next = days()?;
        ensure!(week != next, "week navigation left the same date labels");
        for (key, expected) in [
            ("alt+Left", &week),
            ("alt+Right", &next),
            ("alt+Left", &week),
        ] {
            win.key(key)?;
            poll("calendar date labels after history navigation", || {
                Ok(&days()? == expected)
            })?;
        }
        win.title("工作详情")?;
        win.viewport("480", "380")?;
        win.key("F4")?;
        win.key("Escape")?;
        win.key("ctrl+3")?;
        win.key("ctrl+2")?;
        win.key("e")?;
        win.title("编辑")?;
        win.key("Escape")?;
        win.title("工作详情")?;
        win.quit_with("ctrl+q")?;
        ensure!(ws.show(id)? == before, "calendar browsing changed the work");
        Ok(())
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn markdown_sidebar_search_and_history() -> Result<()> {
    markdown(|ws, binary| {
        let _daemon = ws.init_ui()?;
        let first = ws.cli(&["add", "核对清单", "--ids"])?;
        let second = ws.cli(&["add", "核对清单", "--ids"])?;
        let (first, second) = (first.trim(), second.trim());
        let win = Window::open(ws, binary, &["--markdown"])?;
        win.viewport("1200", "760")?;
        // The same rail entry works as a labelled button and as an icon.
        win.click("55", "214")?;
        win.title("工作详情")?;
        win.key("ctrl+k")?;
        win.title("全局搜索")?;
        win.xdo(&["type", "--delay", "25", "qiwax"])?;
        win.title("全局搜索")?;
        win.key("Escape")?;
        win.title("工作详情")?;
        win.key("w")?;
        win.click("600", "21")?;
        win.paste(&format!("#{second}"))?;
        win.key("Return")?;
        win.title("工作详情")?;
        win.key("alt+Left")?;
        win.key("alt+Right")?;
        win.title("工作详情")?;
        win.viewport("480", "380")?;
        win.key("F4")?;
        win.key("Escape")?;
        win.key("e")?;
        win.title("编辑")?;
        win.paste("核对清单 · 第二项")?;
        win.key("Return")?;
        win.check_item(second, "searched item", |v| {
            v["item"]["title"] == "核对清单 · 第二项"
        })?;
        ensure!(ws.show(first)?["item"]["title"] == "核对清单");
        win.viewport("780", "620")?;
        win.key("w")?;
        win.click("25", "166")?;
        win.title("工作详情")?;
        win.viewport("480", "380")?;
        win.key("w")?;
        win.click("28", "344")?;
        win.click("56", "214")?;
        win.title("工作详情")?;
        win.close()
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn reminder_close_restores_the_edit_and_confirmation() -> Result<()> {
    markdown(|ws, binary| {
        let _daemon = ws.init_ui()?;
        let win = Window::open(ws, binary, &["--markdown"])?;
        win.key("ctrl+r")?;
        win.title("提醒")?;
        win.key("a")?;
        win.paste("保留这一条未提交的提醒")?;
        win.key("ctrl+w")?;
        win.title("关闭确认")?;
        win.key("Escape")?;
        win.title("提醒")?;
        // Only a non-empty restored title and a valid instant can enter review.
        win.key("Return")?;
        win.title("核对提醒")?;
        win.key("ctrl+q")?;
        win.title("关闭确认")?;
        win.key("Escape")?;
        win.title("核对提醒")?;
        win.key("Escape")?;
        win.key("Return")?;
        win.title("核对提醒")?;
        win.key("ctrl+w")?;
        win.title("关闭确认")?;
        win.quit_with("ctrl+d")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn markdown_resume() -> Result<()> {
    markdown(resume)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn markdown_plans() -> Result<()> {
    markdown(plans)
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn lookup_preserves_chat_drafts_and_opens_the_exact_namesake() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "查找演练"])?;
        let _service = ws.start()?;
        let first = ws.cli(&["add", "同名工作", "--ids"])?;
        let second = ws.cli(&["add", "同名工作", "--ids"])?;
        let (first, second) = (first.trim(), second.trim());
        ensure!(first != second, "expected two work identities");
        let head = || ws.cli(&["workspace", "head"]);
        let reference = head()?;
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.title("工作台")?;
        win.viewport("1360", "860")?;
        win.key("ctrl+l")?;
        win.title("会话")?;
        win.paste("保留原草稿")?;
        for q in ["/done", "/ask --focus", "--focus"] {
            win.key("ctrl+k")?;
            win.paste(q)?;
            // No matching object. Enter cannot invoke a command or change
            // the recipient, attachments or draft of the original thread.
            win.xdo(&["key", "Return"])?;
            win.key("Escape")?;
            win.title("会话")?;
        }
        win.key("ctrl+k")?;
        win.paste(second)?;
        win.key("Return")?;
        win.title("工作台")?;
        win.key("alt+Left")?;
        win.title("会话")?;
        ensure!(
            head()? == reference,
            "lookup or navigation published a write"
        );
        win.key("Return")?;
        poll("only the preserved local note was recorded", || {
            let chat = connect::chat(ws)?;
            Ok(chat["messages"][0]["text"] == "保留原草稿" && chat["messages"][0]["user"] == true)
        })?;
        ensure!(
            head()? == reference,
            "recording a private note wrote shared work"
        );
        win.key("ctrl+k")?;
        win.paste(second)?;
        win.key("Return")?;
        win.title("工作台")?;
        win.key("x")?;
        poll("complete only the exact namesake", || {
            Ok(ws.json(&["show", second])?["rows"][0]["item"]["status"] == "completed")
        })?;
        ensure!(
            ws.json(&["show", first])?["rows"][0]["item"]["status"] == "todo",
            "wrong same-title work was completed"
        );
        win.quit_with("ctrl+q")
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn weekly_groups_work_without_changing_the_active_scope_or_deadlines() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "工作室"])?;
        let _resident = ws.start()?;
        let make = |name: &str| -> Result<String> {
            let created: Value = serde_json::from_str(&ws.cli(&["workspace", "scope", name])?)?;
            Ok(text(&created["created"][0])?.to_owned())
        };
        let course = make("课程")?;
        let project = make("校园影展")?;
        let report = ws.cli(&["--scope", &course, "add", "撰写课堂报告", "--ids"])?;
        let poster = ws.cli(&["--scope", &project, "add", "确认海报设计", "--ids"])?;
        let head = ws.cli(&["workspace", "head"])?;
        let week: Value = serde_json::from_str(&ws.cli(&["week", "--date", DATE])?)?;
        let rows = week["rows"].as_array().context("week")?;
        ensure!(rows.len() == 2 && rows.iter().all(|r| r["due"].is_null()));
        ensure!(
            rows.iter().any(|r| r["id"] == report.trim())
                && rows.iter().any(|r| r["id"] == poster.trim())
        );
        let win = Window::open(ws, binary, &["--timezone", "UTC"])?;
        win.viewport("1360", "860")?;
        win.key("ctrl+shift+w")?;
        let capture = |name: &str| -> Result<()> {
            if let Some(dir) = std::env::var_os("MCB_WEEK_CAPTURE") {
                std::thread::sleep(Duration::from_millis(380));
                ensure!(
                    win.tool("/usr/bin/import")
                        .args(["-window", &win.window])
                        .arg(Path::new(&dir).join(name))
                        .status()?
                        .success()
                );
            }
            Ok(())
        };
        // The 1040 px paper is centered beside the rail. The toolbar
        // shrinks after the first choice. Find the title and deadline text
        // on the same painted row before each click, including after a fold.
        let row_y = |rows: std::ops::Range<usize>| -> Result<usize> {
            let mut at = None;
            poll("weekly work and deadline on the same row", || {
                let frame = win.frame()?;
                let lines = frame.as_chunks::<240>().0;
                at = rows.clone().find(|&y| {
                    Window::painted(&lines[y][71..93]) && Window::painted(&lines[y][212..227])
                });
                Ok(at.is_some())
            })?;
            Ok((at.context("missing weekly row")? * 860 + 430) / 156)
        };
        win.window_title(&win.window, "我的一周", Some("工作室"))?;
        let top = row_y(38..46)?;
        capture("week.png")?;
        // Open and close the first home scope, without navigating.
        win.click("909", &top.to_string())?;
        win.click("909", &top.to_string())?;
        // Only the disclosure arrow toggles the group. Its label is separate.
        win.click("302", "200")?;
        poll("unscheduled work is folded", || {
            let frame = win.frame()?;
            Ok(frame.as_chunks::<240>().0[38..55]
                .iter()
                .all(|line| !Window::painted(&line[212..227])))
        })?;
        win.click("302", "200")?;
        let top = row_y(38..46)?;
        win.click("1240", &top.to_string())?;
        capture("week-a.png")?;
        win.click("398", &(top + 33).to_string())?; // Monday
        win.click("1240", &row_y(38..46)?.to_string())?; // Close the expanded target row.
        let bottom = row_y(46..55)?;
        win.click("1240", &bottom.to_string())?;
        win.click("485", &(bottom + 33).to_string())?; // Tuesday
        capture("week-b.png")?;
        win.click("356", "823")?;
        capture("groups.png")?;
        win.window_title(&win.window, "我的一周", Some("工作室"))?;
        ensure!(ws.cli(&["workspace", "head"])? == head);
        // The first group's save button is centered below its summary.
        win.click("787", "261")?;
        win.title("共享计划 · 草案")?;
        capture("week-drafted.png")?;
        let (first, second) = if course < project {
            (&course, &project)
        } else {
            (&project, &course)
        };
        let plans = |scope: &str| ws.json(&["--scope", scope, "plan", "list"]);
        let saved = plans(first)?;
        ensure!(
            list(&saved["plans"])?.len() == 1 && list(&plans(second)?["plans"])?.is_empty(),
            "unexpected target"
        );
        let preview = ws.json(&[
            "--scope",
            first,
            "plan",
            "show",
            text(&saved["plans"][0]["id"])?,
        ])?;
        ensure!(
            preview["rows"][0]["id"]
                == if first == &course {
                    report.trim()
                } else {
                    poster.trim()
                }
        );
        // With no blocks or deadlines, the two Chinese titles sort report
        // then poster. Scope grouping, independently, follows scope UUIDs.
        let due = if first == &course {
            "2026-12-14"
        } else {
            "2026-12-15"
        };
        ensure!(
            list(&preview["rows"])?.len() == 1
                && preview["rows"][0]["edit"]["action"] == "due"
                && preview["rows"][0]["edit"]["date"] == due,
            "the grouped draft did not retain its selected deadline"
        );
        let after = ws.json(&["week", "--date", DATE])?;
        ensure!(after["rows"] == week["rows"], "draft should not apply");
        win.key("ctrl+shift+w")?;
        capture("week-remaining.png")?;
        win.key("Escape")?;
        win.quit_with("ctrl+q")
    })
}
