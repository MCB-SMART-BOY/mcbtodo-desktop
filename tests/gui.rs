//! Exercise the built program on its own X server, using an installed mcbtodo.
#![cfg(target_os = "linux")]

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use mcbtodo_client::host::{WorkspacePaths, is_workspace};
use serde_json::Value;

mod journeys;

struct Process(Child);

impl Process {
    fn stop(&mut self) -> Result<()> {
        if self.0.try_wait()?.is_none() {
            self.0.kill()?;
            self.0.wait()?;
        }
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

fn runtime_dir() -> Result<PathBuf> {
    let runtime = PathBuf::from(
        env::var_os("MCB_RUNTIME_DIR")
            .context("set MCB_RUNTIME_DIR to the absolute directory containing mcbtodo")?,
    );
    ensure!(
        runtime.is_absolute() && runtime.join("mcbtodo").is_file(),
        "invalid MCB_RUNTIME_DIR {runtime:?}"
    );
    Ok(runtime)
}

fn desktop_binary() -> Result<PathBuf> {
    let binary = env::var_os("MCB_TEST_DESKTOP_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_mcbtodo-desktop")));
    ensure!(
        binary.is_absolute() && binary.is_file(),
        "invalid desktop binary path {binary:?}"
    );
    Ok(binary)
}

#[test]
#[ignore = "requires installed Codex and OpenCode, isolated host with loopback only, Xvfb and mcbtodo"]
fn native_models() -> Result<()> {
    journeys::window::connect(&runtime_dir()?, &desktop_binary()?)
}

#[test]
#[ignore = "opt-in desktop frame measurement under Xvfb"]
fn measure_frames() -> Result<()> {
    let samples = env::var_os("MCB_FRAME_SAMPLES")
        .map(|n| n.to_string_lossy().parse::<std::num::NonZeroUsize>())
        .transpose()
        .context("MCB_FRAME_SAMPLES must be a positive integer")?
        .map_or(1, std::num::NonZeroUsize::get);
    let mut releases = vec![("current", runtime_dir()?, desktop_binary()?)];
    if let Some(dir) = env::var_os("MCB_COMPARE_DIR").map(PathBuf::from) {
        let desktop = dir.join("mcbtodo-desktop");
        ensure!(
            dir.is_absolute() && dir.join("mcbtodo").is_file() && desktop.is_file(),
            "MCB_COMPARE_DIR must be an absolute directory containing mcbtodo and mcbtodo-desktop"
        );
        releases.insert(0, ("baseline", dir, desktop));
    }

    for sample in 1..=samples {
        for (release, dir, desktop) in &releases {
            let (paint, update) = journeys::window::measure(dir, desktop)
                .with_context(|| format!("measuring {release} sample {sample}"))?;
            println!(
                "{}",
                serde_json::json!({
                    "sample": sample, "release": release,
                    "first_paint_us": paint.as_micros(),
                    "confirm_to_stable_frame_us": update.as_micros(),
                })
            );
        }
        // Alternate the first run to balance cache and startup effects.
        releases.reverse();
    }
    Ok(())
}

fn poll_for(
    label: &str,
    timeout: Duration,
    mut predicate: impl FnMut() -> Result<bool>,
) -> Result<()> {
    let end = Instant::now() + timeout;
    loop {
        if predicate()? {
            return Ok(());
        }
        ensure!(Instant::now() < end, "timed out waiting for {label}");
        thread::sleep(Duration::from_millis(25));
    }
}

fn wait_for(label: &str, ready: impl FnMut() -> Result<bool>) -> Result<()> {
    poll_for(label, Duration::from_secs(30), ready)
}

// Keep HOME short enough for the service's Unix socket path.
fn private_dir() -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new()
        .prefix(".mcb-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir_in("/tmp")?)
}

fn isolated(home: &Path, program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home)
        .env("XDG_CONFIG_HOME", home.join(".config"))
        .env("CODEX_HOME", home.join(".codex"))
        .env("LANG", "C.UTF-8")
        .env("TZ", "UTC")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null());
    // An isolated X server may need an explicit software Vulkan driver.
    // Keep the process environment private unless the test opts in.
    if let Some(driver) = env::var_os("MCB_TEST_VK_DRIVER_FILES") {
        command.env("VK_DRIVER_FILES", driver);
    }
    command
}

fn private_display(home: &Path, screen: &str) -> Result<(Process, String)> {
    // Never inherit DISPLAY or send keystrokes to a developer's own windows.
    let number = tempfile::NamedTempFile::new_in(home)?;
    let mut server = Process(
        isolated(home, "Xvfb")
            .args([
                "-displayfd",
                "1",
                "-screen",
                "0",
                screen,
                "-nolisten",
                "tcp",
                "-noreset",
            ])
            .stdout(number.reopen()?)
            .spawn()
            .context("starting Xvfb")?,
    );
    wait_for("private X11 display", || {
        ensure!(server.0.try_wait()?.is_none(), "Xvfb exited during startup");
        Ok(fs::read_to_string(number.path())?.ends_with('\n'))
    })?;
    let display = format!(
        ":{}",
        fs::read_to_string(number.path())?.trim().parse::<u32>()?
    );
    Ok((server, display))
}

struct Desktop {
    paths: WorkspacePaths,
    runtime: PathBuf,
    display: String,
    _server: Process,
}

impl Desktop {
    fn new(home: &Path) -> Result<Self> {
        let runtime = runtime_dir()?;

        let (server, display) = private_display(home, "1280x900x24")?;
        Ok(Self {
            paths: WorkspacePaths::from_home(home.to_owned()),
            runtime,
            display,
            _server: server,
        })
    }

    fn open(&self, args: &[&str]) -> Result<Process> {
        self.open_at(self.paths.home_dir(), args)
    }

    fn open_at(&self, home: &Path, args: &[&str]) -> Result<Process> {
        Ok(Process(
            isolated(home, desktop_binary()?)
                .env("MCB_RUNTIME_DIR", &self.runtime)
                .env("DISPLAY", &self.display)
                .env("XDG_SESSION_TYPE", "x11")
                .args(args)
                .spawn()?,
        ))
    }

    fn run(&self, program: &Path, args: &[&str]) -> Result<Vec<u8>> {
        let out = isolated(self.paths.home_dir(), "timeout")
            .env("DISPLAY", &self.display)
            .args(["--kill-after=2s", "30s"])
            .arg(program)
            .args(args)
            .output()?;
        ensure!(
            out.status.success(),
            "{program:?} {args:?} exited with {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        Ok(out.stdout)
    }

    fn xdo(&self, args: &[&str]) -> Result<()> {
        self.run(Path::new("xdotool"), args)?;
        Ok(())
    }

    fn focus(&self, desktop: &Process, page: &str) -> Result<()> {
        // Search matches legacy WM_NAME. Read the UTF-8 title separately.
        let id = self.run(
            Path::new("xdotool"),
            &[
                "search",
                "--sync",
                "--onlyvisible",
                "--all",
                "--pid",
                &desktop.0.id().to_string(),
                "--name",
                "^mcbtodo",
            ],
        )?;
        let id = std::str::from_utf8(&id)?.trim();
        self.xdo(&["windowfocus", "--sync", id])?;
        let expected = format!("mcbtodo · {page}");
        let mut title = String::new();
        wait_for(&expected, || {
            title = String::from_utf8(self.run(Path::new("xdotool"), &["getwindowname", id])?)?;
            Ok(title.trim().split(" — ").next() == Some(expected.as_str()))
        })
        .with_context(|| format!("last window title was {title:?}"))
    }

    fn read(&self, args: &[&str]) -> Result<Value> {
        ensure!(
            self.paths.socket_path().try_exists()?,
            "desktop service is not running"
        );
        let stdout = self.run(&self.runtime.join("mcbtodo"), args)?;
        Ok(serde_json::from_slice(&stdout)?)
    }

    fn close(&self, mut desktop: Process) -> Result<()> {
        // A CLI read can observe a commit before the window receives its reply.
        self.focus(&desktop, "工作台")?;
        self.xdo(&["key", "ctrl+q"])?;
        wait_for("desktop and attached service to exit", || {
            let Some(status) = desktop.0.try_wait()? else {
                return Ok(false);
            };
            ensure!(status.success(), "desktop exited with {status}");
            Ok(!self.paths.socket_path().try_exists()?)
        })
    }
}

#[test]
#[ignore = "requires MCB_RUNTIME_DIR, Xvfb, xdotool, GNU timeout and Vulkan"]
fn creates_completes_and_reopens_work() -> Result<()> {
    let home = private_dir()?;
    let app = Desktop::new(home.path())?;
    let head = || app.read(&["workspace", "head"]);
    let show = || app.read(&["show", "smoke", "--json"]);
    let board = "工作台";

    let first = app.open(&["--setup"])?;
    app.focus(&first, "首次启动")?;
    assert!(!is_workspace(&app.paths.vault_root())?);
    assert!(!app.paths.socket_path().try_exists()?);
    app.xdo(&["key", "Return"])?;
    app.focus(&first, board)?;
    assert!(is_workspace(&app.paths.vault_root())?);
    let empty = head()?;
    assert_eq!(empty["seq"], 0);

    app.xdo(&["key", "--delay", "80", "a"])?;
    app.xdo(&["type", "--delay", "50", "smoke"])?;
    app.xdo(&["key", "Return"])?;
    wait_for("creation", || Ok(head()?["seq"] == 1))?;
    let created = show()?;
    let item = &created["rows"][0]["item"];
    assert!(!item["id"].is_null());
    assert_eq!(item["title"], "smoke");
    assert_eq!(item["status"], "todo");
    app.close(first)?;

    let second = app.open(&[])?;
    app.focus(&second, board)?;
    assert_eq!(head()?, created["cursor"]);
    // A calendar opened without its inspector cannot act on a hidden item.
    app.xdo(&["key", "--delay", "100", "x", "F8"])?;
    assert_eq!(head()?, created["cursor"]);
    app.xdo(&["key", "x"])?;
    wait_for("completion", || Ok(head()?["seq"] == 2))?;
    let completed = show()?;
    assert_eq!(completed["rows"][0]["item"]["id"], item["id"]);
    assert_eq!(completed["rows"][0]["item"]["status"], "completed");
    assert_eq!(completed["cursor"]["root"], empty["root"]);
    assert_eq!(completed["cursor"]["epoch"], empty["epoch"]);
    app.close(second)?;

    let third = app.open(&[])?;
    app.focus(&third, board)?;
    let reopened = show()?;
    assert_eq!(reopened["cursor"], completed["cursor"]);
    assert_eq!(reopened["rows"][0]["item"], completed["rows"][0]["item"]);
    app.close(third)
}

/// Drop either the write acknowledgement or the read responses after the
/// commit until the window acknowledges the interruption. A directory poll
/// can arrive before the board read. Don't block that read behind the poll.
/// The CLI observes commits. Count synthetic submissions separately so a
/// duplicate dispatch with the same idempotency key also fails this test.
#[test]
#[ignore = "requires MCB_RUNTIME_DIR, Xvfb, xdotool, GNU timeout and Vulkan"]
fn lost_responses_do_not_leave_a_resubmittable_editor() -> Result<()> {
    for (lost_ack, status) in [(true, "待核对"), (false, "刷新中")] {
        exercise_write_recovery(lost_ack, false, status)
            .with_context(|| format!("expected {status}"))?;
    }
    Ok(())
}

#[test]
#[ignore = "requires MCB_RUNTIME_DIR, Xvfb, xdotool, GNU timeout and Vulkan"]
fn restarting_after_a_lost_ack_only_queries_the_original_receipt() -> Result<()> {
    exercise_write_recovery(true, true, "待核对")
}

// This fixture sends only small, single-frame calls. Deserialize the operation
// alone. Never retain the envelope, login, titles or message bytes in test output.
#[derive(Default)]
struct Dispatches {
    edits: usize,
    first: Option<String>,
    original_lookups: usize,
}

impl Dispatches {
    fn observe(&mut self, frame: &[u8]) -> Result<()> {
        #[derive(serde::Deserialize)]
        struct Envelope {
            body: Call,
        }
        #[derive(serde::Deserialize)]
        struct Call {
            operation: Value,
        }
        let op = serde_json::from_slice::<Envelope>(frame)?.body.operation;
        let command = op.pointer("/scoped/operation").unwrap_or(&op);
        if let Some(id) = command
            .pointer("/daily/request/request_id")
            .or_else(|| command.pointer("/work/request_id"))
            .or_else(|| command.pointer("/apply/request_id"))
            .and_then(Value::as_str)
        {
            self.edits += 1;
            self.first.get_or_insert_with(|| id.to_owned());
        } else if let Some(id) = command
            .pointer("/receipt/request_id")
            .and_then(Value::as_str)
        {
            ensure!(self.first.as_deref() == Some(id), "unexpected receipt key");
            self.original_lookups += 1;
        }
        Ok(())
    }
}

fn exercise_write_recovery(lost_ack: bool, restart: bool, status: &str) -> Result<()> {
    use std::{
        io::{self, Read, Write},
        net::Shutdown,
        os::unix::net::{UnixListener, UnixStream},
        sync::mpsc,
    };

    let home = private_dir()?;
    let app = Desktop::new(home.path())?;
    let core = app.runtime.join("mcbtodo");
    app.run(&core, &["workspace", "init", "Recovery"])?;
    let _service = Process(isolated(home.path(), &core).arg("serve").spawn()?);
    let service = app.paths.socket_path();
    wait_for("isolated service", || Ok(service.try_exists()?))?;

    let client = private_dir()?;
    let relay = WorkspacePaths::from_home(client.path().into());
    relay.prepare_state()?;
    let endpoint = relay.socket_path();
    fs::copy(
        service.with_extension("owner"),
        endpoint.with_extension("owner"),
    )?;
    let listener = UnixListener::bind(&endpoint)?;
    listener.set_nonblocking(true)?;
    let head = || Ok::<_, anyhow::Error>(app.read(&["workspace", "head"])?["seq"].clone());
    thread::scope(|scope| -> Result<()> {
        let (release, resume) = mpsc::channel();
        let (drained, ready) = mpsc::channel();
        let app = &app;
        let ui = scope.spawn(move || -> Result<()> {
            let root = app.paths.vault_root();
            let mut window = app.open_at(client.path(), &["--vault", root.to_str().unwrap()])?;
            app.focus(&window, "工作台")?;
            app.xdo(&["key", "--delay", "80", "a"])?;
            app.xdo(&["type", "--delay", "50", "once"])?;
            app.xdo(&["key", "Return"])?;
            app.focus(&window, &format!("工作台 · {status}"))?;
            assert_eq!(head()?, 1);
            if restart {
                window.stop()?;
            }
            release.send(())?;
            if restart {
                ready.recv_timeout(Duration::from_secs(30))?;
                window = app.open_at(client.path(), &["--vault", root.to_str().unwrap()])?;
            }
            app.focus(&window, "工作台")?;
            // The foreground editor has closed. A completion shortcut acts
            // on the single newly created item, not on its input field.
            app.xdo(&["key", "--delay", "100", "F8", "x"])?;
            wait_for("completion after recovery", || Ok(head()? == 2))?;
            // The relay is holding the completion reply. Observe both sides of
            // the busy transition before trying to close the window.
            app.focus(&window, "工作台 · 处理中")?;
            release.send(())?;
            app.focus(&window, "工作台")?;
            let show = app.read(&["show", "once", "--json"])?;
            assert_eq!(show["rows"].as_array().unwrap().len(), 1);
            assert_eq!(show["rows"][0]["item"]["status"], "completed");
            app.xdo(&["key", "ctrl+q"])?;
            wait_for("desktop exit", || Ok(window.0.try_wait()?.is_some()))?;
            ensure!(window.0.wait()?.success(), "unexpected desktop exit");
            Ok(())
        });

        let mut dispatches = Dispatches::default();
        let mut committed = false;
        let mut dropped = false;
        let mut completion_held = false;
        let mut recovering = false;
        while !ui.is_finished() {
            let (mut window, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let mut server = UnixStream::connect(&service)?;
            window.set_read_timeout(Some(Duration::from_secs(15)))?;
            let mut size = [0; 4];
            window.read_exact(&mut size)?;
            let len = u32::from_be_bytes(size);
            ensure!(
                (1..=65536).contains(&len),
                "expected one small synthetic call"
            );
            let mut body = vec![0; len as usize];
            window.read_exact(&mut body)?;
            dispatches.observe(&body)?;
            server.write_all(&size)?;
            server.write_all(&body)?;
            server.set_read_timeout(Some(Duration::from_secs(15)))?;
            let drop_reply = {
                let mut reply = Vec::new();
                server.read_to_end(&mut reply)?;
                // Status may have changed while waiting for this connection.
                if dropped && !recovering && resume.try_recv().is_ok() {
                    recovering = true;
                }
                if recovering && !completion_held && head()? == 2 {
                    completion_held = true;
                    resume.recv_timeout(Duration::from_secs(30))?;
                }
                let newly_committed = !committed && head()? == 1;
                let discard = !recovering && if lost_ack { newly_committed } else { committed };
                committed |= newly_committed;
                if !discard {
                    window.write_all(&reply)?;
                }
                window.shutdown(Shutdown::Both)?;
                discard
            };
            dropped |= drop_reply;
            if drop_reply && lost_ack {
                // A lost acknowledgement has a unique commit boundary.
                // Keep its reconciliation request pending until observed.
                resume.recv_timeout(Duration::from_secs(30))?;
                if restart {
                    // The old process has exited. Count all its queued writes,
                    // but only a lookup from the new process proves recovery.
                    loop {
                        let mut closed = match listener.accept() {
                            Ok((closed, _)) => closed,
                            Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                            Err(e) => return Err(e.into()),
                        };
                        let mut frame = Vec::new();
                        closed.read_to_end(&mut frame)?;
                        if !frame.is_empty() {
                            dispatches.observe(frame.get(4..).context("short frame")?)?;
                        }
                    }
                    assert_eq!(dispatches.edits, 1);
                    dispatches.original_lookups = 0;
                    drained.send(())?;
                }
                recovering = true;
            }
        }
        ui.join().unwrap()?;
        ensure!(dropped, "test missed the intended fault");
        ensure!(completion_held, "test missed the completion reply");
        assert_eq!(dispatches.edits, 2, "one addition and one completion");
        assert_eq!(dispatches.original_lookups > 0, lost_ack);
        Ok(())
    })
}
