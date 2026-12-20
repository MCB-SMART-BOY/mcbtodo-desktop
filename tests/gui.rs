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

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn wait_for(label: &str, mut ready: impl FnMut() -> Result<bool>) -> Result<()> {
    let start = Instant::now();
    while !ready()? {
        ensure!(
            start.elapsed() < Duration::from_secs(30),
            "timed out waiting for {label}"
        );
        thread::sleep(Duration::from_millis(75));
    }
    Ok(())
}

fn isolated(home: &Path, program: &str) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home)
        .env("LANG", "C.UTF-8")
        .env("TZ", "UTC")
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null());
    command
}

struct Desktop {
    paths: WorkspacePaths,
    runtime: PathBuf,
    display: String,
    _server: Process,
}

impl Desktop {
    fn new(home: &Path) -> Result<Self> {
        let runtime = PathBuf::from(
            env::var_os("MCB_RUNTIME_DIR")
                .context("set MCB_RUNTIME_DIR to the absolute directory containing mcbtodo")?,
        );
        ensure!(
            runtime.is_absolute() && runtime.join("mcbtodo").is_file(),
            "invalid MCB_RUNTIME_DIR {runtime:?}"
        );

        // Never inherit DISPLAY or send keystrokes to a developer's own windows.
        let number = home.join("display");
        let mut server = Process(
            isolated(home, "Xvfb")
                .args([
                    "-displayfd",
                    "1",
                    "-screen",
                    "0",
                    "1280x900x24",
                    "-nolisten",
                    "tcp",
                    "-noreset",
                ])
                .stdout(fs::File::create(&number)?)
                .spawn()
                .context("starting Xvfb")?,
        );
        wait_for("private X11 display", || {
            ensure!(server.0.try_wait()?.is_none(), "Xvfb exited during startup");
            Ok(fs::read_to_string(&number)?.ends_with('\n'))
        })?;
        let display = format!(":{}", fs::read_to_string(number)?.trim().parse::<u32>()?);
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
        let binary = env::var("MCB_TEST_DESKTOP_BINARY")
            .unwrap_or_else(|_| env!("CARGO_BIN_EXE_mcbtodo-desktop").to_owned());
        ensure!(
            Path::new(&binary).is_absolute(),
            "use an absolute desktop binary path"
        );
        Ok(Process(
            isolated(home, &binary)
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
    let home = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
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

/// Drop either the write acknowledgement or its following board read. The
/// relay observes the commit via the CLI without parsing private IPC messages.
/// Hold the next connection until the window displays the expected state.
#[test]
#[ignore = "requires MCB_RUNTIME_DIR, Xvfb, xdotool, GNU timeout and Vulkan"]
fn lost_responses_do_not_leave_a_resubmittable_editor() -> Result<()> {
    for (lost_ack, status) in [(true, "待核对"), (false, "刷新中")] {
        exercise_write_recovery(lost_ack, status).with_context(|| format!("expected {status}"))?;
    }
    Ok(())
}

fn exercise_write_recovery(lost_ack: bool, status: &str) -> Result<()> {
    use std::{
        io::{self, Read, Write},
        net::Shutdown,
        os::unix::net::{UnixListener, UnixStream},
        sync::mpsc,
    };

    let home = tempfile::tempdir()?;
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o700))?;
    let app = Desktop::new(home.path())?;
    let core = app.runtime.join("mcbtodo");
    app.run(&core, &["workspace", "init", "Recovery"])?;
    let _service = Process(
        isolated(home.path(), core.to_str().unwrap())
            .arg("serve")
            .spawn()?,
    );
    let service = app.paths.socket_path();
    wait_for("isolated service", || Ok(service.try_exists()?))?;

    let client = tempfile::tempdir()?;
    fs::set_permissions(client.path(), fs::Permissions::from_mode(0o700))?;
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
            release.send(())?;
            app.focus(&window, "工作台")?;
            // The foreground editor has closed. A completion shortcut acts
            // on the single newly created item, not on its input field.
            app.xdo(&["key", "x"])?;
            wait_for("completion after recovery", || Ok(head()? == 2))?;
            let show = app.read(&["show", "once", "--json"])?;
            assert_eq!(show["rows"].as_array().unwrap().len(), 1);
            assert_eq!(show["rows"][0]["item"]["status"], "completed");
            app.xdo(&["key", "ctrl+q"])?;
            wait_for("desktop exit", || Ok(window.0.try_wait()?.is_some()))?;
            ensure!(window.0.wait()?.success(), "unexpected desktop exit");
            Ok(())
        });

        let mut committed = false;
        let mut dropped = false;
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
            let mut input = window.try_clone()?;
            let mut output = server.try_clone()?;
            input.set_read_timeout(Some(Duration::from_secs(15)))?;
            server.set_read_timeout(Some(Duration::from_secs(15)))?;
            let drop_reply = thread::scope(|streams| -> Result<bool> {
                streams.spawn(move || io::copy(&mut input, &mut output));
                let mut reply = Vec::new();
                server.read_to_end(&mut reply)?;
                let newly_committed = !committed && head()? == 1;
                let discard = !dropped && if lost_ack { newly_committed } else { committed };
                committed |= newly_committed;
                if !discard {
                    window.write_all(&reply)?;
                }
                window.shutdown(Shutdown::Both)?;
                Ok(discard)
            })?;
            if drop_reply {
                dropped = true;
                resume.recv_timeout(Duration::from_secs(30))?;
            }
        }
        ui.join().unwrap()?;
        ensure!(dropped, "test missed the intended fault");
        Ok(())
    })
}
