//! The GUI may be installed alone, alongside the core, or in a different prefix.
use super::*;
use mcbtodo_client::host::BACKUP_MANIFEST;
use std::{io::Read, os::unix::net::UnixListener};

pub(super) struct Installation {
    pub(super) portable: PathBuf,
    core: PathBuf,
    desktop: PathBuf,
}

pub(super) fn stage(scratch: &Path, bin_dir: &Path, gui: &Path) -> Result<Installation> {
    // Symlinks would make current_exe() point back into the build tree.
    let portable = scratch.join("bin");
    let core = scratch.join("Core Tools");
    let desktop = scratch.join("Desktop");
    for dir in [&portable, &core, &desktop] {
        fs::create_dir(dir)?;
    }
    for (name, source, dir) in [
        (DESKTOP, gui.to_owned(), &desktop),
        ("mcbtodo", bin_dir.join("mcbtodo"), &core),
    ] {
        let source = source.canonicalize()?;
        let target = dir.join(name);
        if fs::hard_link(&source, &target).is_err() {
            fs::copy(source, &target)?;
        }
        fs::hard_link(target, portable.join(name))?;
    }
    Ok(Installation {
        portable,
        core,
        desktop,
    })
}

pub(super) fn run(scratch: &Path, bin_dir: &Path, gui: &Path) -> Result<()> {
    let Installation {
        portable,
        core,
        desktop,
    } = stage(scratch, bin_dir, gui)?;
    let standalone = desktop.join(DESKTOP);
    let sibling = portable.join(DESKTOP);
    let ws = Workspace::new(&core, &scratch.join("split"))?;
    let untouched = || -> Result<()> {
        let root = ws.paths.vault_root();
        ensure!(
            !root.join(".mcb").try_exists()?
                && !root.join(".mcb-init").try_exists()?
                && !ws.paths.socket_path().try_exists()?,
            "setup created a workspace or started a service"
        );
        Ok(())
    };
    let win = Window::launch(&ws, &standalone, &["--agenda"])?;
    ensure!(
        !ws.paths.config_path().try_exists()? && !ws.paths.vault_root().try_exists()?,
        "shortcut initialized an empty home without consent"
    );
    win.title("首次启动")?;
    untouched()?;
    win.key("Return")?;
    win.title("首次启动")?;
    win.quit_with("ctrl+q")?;
    untouched()?;

    // No service exists. The GUI must reject an old local executable before
    // it can create a root, even when a matching sibling is available.
    let obsolete = scratch.join("obsolete");
    fs::create_dir(&obsolete)?;
    build_fixture(
        include_str!("../fixtures/probe.rs"),
        &obsolete.join("mcbtodo"),
    )?;
    // Directory markers suffice for discovery. A rejected core must never
    // receive the source path or even prepare state for a restore or upgrade.
    let backup = obsolete.join("backup");
    let old = obsolete.join("old");
    fs::create_dir(&backup)?;
    fs::write(backup.join(BACKUP_MANIFEST), "{}")?;
    fs::set_permissions(
        backup.join(BACKUP_MANIFEST),
        fs::Permissions::from_mode(0o600),
    )?;
    fs::create_dir_all(old.join(".mcb"))?;
    fs::write(
        old.join(".mcb/manifest.toml"),
        include_str!("../fixtures/upgrade.toml"),
    )?;
    for (args, title) in [
        (&["--setup"][..], "首次启动"),
        (
            &[
                "--choose",
                "--vault",
                backup.to_str().context("backup path")?,
            ],
            "恢复工作区",
        ),
        (
            &["--choose", "--vault", old.to_str().context("upgrade path")?],
            "升级工作区",
        ),
    ] {
        let win = Window::launch_with_runtime(&ws, &sibling, args, Some(&obsolete))?;
        win.title(title)?;
        win.key("Return")?;
        poll("local core contract check", || {
            ensure!(
                !obsolete.join("unexpected").try_exists()?,
                "GUI invoked the incompatible core before checking its contract"
            );
            Ok(obsolete.join("probed").try_exists()?)
        })?;
        win.title(title)?;
        win.quit_with("ctrl+q")?;
        fs::remove_file(obsolete.join("probed"))?;
        ensure!(
            !obsolete.join("unexpected").try_exists()?
                && !ws.paths.state_dir().try_exists()?
                && !ws.paths.vault_root().try_exists()?,
            "incompatible core was used for {title}"
        );
    }

    // A shortcut cannot implicitly initialize an empty Markdown home.
    let win = Window::launch_with_runtime(
        &ws,
        &standalone,
        &["--agenda", "--date", DATE, "--timezone", "UTC"],
        Some(&core),
    )?;
    ensure!(
        !ws.paths.config_path().try_exists()? && !ws.paths.vault_root().try_exists()?,
        "shortcut initialized an empty home without consent"
    );
    win.title("首次启动")?;
    untouched()?;
    win.key("Return")?;
    win.title("工作台")?;
    win.quit_with("ctrl+q")?;
    let stopped = || {
        poll("last attached window closed", || {
            Ok(!ws.paths.socket_path().try_exists()?)
        })
    };
    stopped()?;

    // Opening a named workspace with --date performs service discovery before
    // creating any GPUI window. A successful sibling fallback would be a bug.
    let blocked = scratch.join("blocked");
    fs::create_dir(&blocked)?;
    fs::write(blocked.join("mcbtodo"), b"")?;
    fs::set_permissions(blocked.join("mcbtodo"), fs::Permissions::from_mode(0o600))?;
    for (dir, expected) in [(&desktop, "找不到核心程序"), (&blocked, "执行权限")] {
        let out = ws
            .command(sibling.to_str().context("GUI path")?)
            .env("MCB_RUNTIME_DIR", dir)
            .args(["--date", DATE])
            .output()?;
        ensure!(
            !out.status.success()
                && String::from_utf8_lossy(&out.stderr).contains(expected)
                && !String::from_utf8_lossy(&out.stderr)
                    .contains(dir.to_str().context("runtime path")?),
            "explicit runtime {dir:?} was ignored or misdiagnosed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        stopped()?;
    }
    windows::completion(&ws, &ws, &standalone, Some(&core), None).context("owner completion")?;
    stopped()?;

    // Now no executable is adjacent or configured. A signed client can use
    // the existing service, but must not own its lifetime.
    let ws = Workspace::new(&core, &scratch.join("delegated"))?;
    let init: Value = serde_json::from_str(&ws.cli(&["workspace", "init", "项目"])?)?;
    let mut daemon = ws.start()?;
    let (peer, identity) = shell::account(&ws, text(&init["root"])?, "peer")?;
    let grant: Value = serde_json::from_str(&ws.cli(&[
        "grant",
        text(&identity["user"]["id"])?,
        "--rights",
        "read,write",
    ])?)?;
    windows::completion(&ws, &peer, &standalone, None, Some(text(&grant["id"])?))
        .context("delegated completion")?;
    ensure!(
        daemon.0.try_wait()?.is_none(),
        "GUI stopped the external service"
    );
    daemon.stop()?;
    if ws.paths.socket_path().try_exists()? {
        fs::remove_file(ws.paths.socket_path())?;
    }
    // Even with the core available, a named session cannot take ownership
    // of a workspace when the service disappears.
    let out = peer
        .command(sibling.to_str().context("GUI path")?)
        .args(["--date", DATE])
        .output()?;
    ensure!(
        !out.status.success()
            && String::from_utf8_lossy(&out.stderr).contains("无法连接工作区")
            && !String::from_utf8_lossy(&out.stderr)
                .contains(ws.paths.home_dir().to_str().context("fixture home")?)
            && !ws.paths.socket_path().try_exists()?,
        "signed GUI did not fail closed on service loss"
    );
    old_service(&ws, &sibling)
}

// A current binary beside the GUI must not mask a running older service.
// Model the old endpoint's first reply only, before any workspace command.
fn old_service(ws: &Workspace, gui: &Path) -> Result<()> {
    let old = mcbtodo_client::WORKSPACE_IPC - 1;
    let socket = ws.paths.socket_path();
    let listener = UnixListener::bind(&socket)?;
    listener.set_nonblocking(true)?;
    let mut gui = Process(
        ws.command(gui.to_str().context("GUI path")?)
            .args(["--date", DATE])
            .stderr(Stdio::piped())
            .spawn()?,
    );
    poll("first request to the old service", || {
        let (mut stream, _) = match listener.accept() {
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => return Ok(false),
            result => result?,
        };
        stream.set_read_timeout(Some(Duration::from_secs(3)))?;
        let mut header = [0; 4];
        stream.read_exact(&mut header)?;
        let size = u32::from_be_bytes(header) as usize;
        ensure!((1..=65536).contains(&size), "unexpected initial frame");
        stream.read_exact(&mut vec![0; size])?;
        let reply = serde_json::to_vec(&serde_json::json!({
            "protocol_version": old,
            "body": {"Err": "old service"}
        }))?;
        stream.write_all(&(reply.len() as u32).to_be_bytes())?;
        stream.write_all(&reply)?;
        Ok(true)
    })?;
    poll("GUI rejected an old service", || {
        let Some(status) = gui.0.try_wait()? else {
            return Ok(false);
        };
        let mut detail = String::new();
        gui.0
            .stderr
            .take()
            .context("desktop diagnostic")?
            .read_to_string(&mut detail)?;
        ensure!(
            !status.success()
                && detail.contains(&format!("需要 IPC {}", mcbtodo_client::WORKSPACE_IPC))
                && !detail.contains("old service"),
            "expected incompatible service diagnostic: {detail}"
        );
        Ok(true)
    })
}

#[test]
#[ignore = "requires mcbtodo and a private Xvfb display"]
fn restore_retries_damaged_backup_then_reconnects_to_the_reviewed_copy() -> Result<()> {
    let scratch = private_dir()?;
    let stage = stage(scratch.path(), &runtime_dir()?, &desktop_binary()?)?;
    let ws = Workspace::new(&stage.core, &scratch.path().join("owner"))?;
    ws.cli(&["workspace", "init", "原工作区"])?;
    ws.cli(&["workspace", "use"])?;
    ws.cli(&["workspace", "add", "保留历史"])?;
    let selection = ws.paths.state_dir().join("workspace.json");
    let initial = fs::read(&selection)?;
    let archive = scratch.path().join("archive");
    let path = archive.to_str().context("archive path")?;
    ws.cli(&["backup", path])?;
    let new = ws.paths.data_dir().join("restored-workspace");
    let database = archive.join("workspace.sqlite3");
    let saved = fs::read(&database)?;
    fs::write(&database, b"truncated")?;
    let win = Window::launch_with_runtime(
        &ws,
        &stage.desktop.join(DESKTOP),
        &["--choose", "--vault", path],
        Some(&stage.portable),
    )?;
    win.title("恢复工作区")?;
    win.key("Return")?;
    win.title("核对准备结果")?;
    ensure!(!new.try_exists()? && fs::read(&selection)? == initial);

    // Even a repaired payload must not cause Return to run a second restore
    // until the user can inspect the destination again.
    fs::write(&database, &saved)?;
    win.key("Return")?;
    win.title("恢复工作区")?;
    ensure!(!new.try_exists()? && fs::read(&selection)? == initial);
    win.key("Return")?;
    win.title("核对新工作区")?;
    let observed = ws.cli(&[
        "--vault",
        new.to_str().context("restored path")?,
        "workspace",
        "head",
    ])?;
    ensure!(fs::read(&selection)? == initial);

    // Replace only this private installation's directory entry. A protocol
    // mismatch during acceptance must not select, mutate or re-import.
    let core = stage.portable.join("mcbtodo");
    fs::remove_file(&core)?;
    build_fixture(include_str!("../fixtures/probe.rs"), &core)?;
    win.key("Return")?;
    poll("restore rechecks local core on acceptance", || {
        Ok(stage.portable.join("probed").try_exists()?)
    })?;
    win.title("核对新工作区")?;
    ensure!(!stage.portable.join("unexpected").try_exists()? && fs::read(&selection)? == initial);
    fs::remove_file(&core)?;
    fs::hard_link(stage.core.join("mcbtodo"), &core)?;
    win.key("Return")?;
    win.title("工作台")?;
    ensure!(
        ws.cli(&["workspace", "head"])? == observed
            && fs::read(&selection)? != initial
            && !ws
                .paths
                .data_dir()
                .join("restored-workspace-2")
                .try_exists()?
            && fs::read(&database)? == saved,
        "retry selected another copy or modified the archive"
    );
    win.quit_with("ctrl+q")
}
