//! Verify process identity on the actual installation paths, including the
//! macOS .app sibling rule. Never enumerate or stop unrelated applications.
use super::workspace::isolated;
use crate::{output, run};
use anyhow::{Result, ensure};
use std::{
    path::Path,
    process::{Child, Command},
    thread,
    time::{Duration, Instant},
};

struct Process(Child);

impl Process {
    fn stop(mut self) -> Result<()> {
        ensure!(
            self.0.try_wait()?.is_none(),
            "process exited before shutdown"
        );
        run(Command::new("/bin/kill")
            .arg("-TERM")
            .arg(self.0.id().to_string()))?;
        // A normal exit must not race the early-exit check used for startup.
        let deadline = Instant::now() + Duration::from_secs(20);
        while self.0.try_wait()?.is_none() {
            ensure!(Instant::now() < deadline, "installed program did not stop");
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    fn wait_until(&mut self, mut ready: impl FnMut() -> Result<bool>) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !ready()? {
            ensure!(
                self.0.try_wait()?.is_none(),
                "installed program exited early"
            );
            ensure!(
                Instant::now() < deadline,
                "installed process did not reach the expected state"
            );
            thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn service(core: &Path) -> Result<()> {
    use std::{
        fs,
        os::unix::{fs::PermissionsExt, net::UnixStream},
    };
    let home = tempfile::tempdir()?;
    fs::set_permissions(home.path(), fs::Permissions::from_mode(0o700))?;
    output(isolated(home.path(), core).args(["workspace", "init", "Service"]))?;
    let mut owner = Process(isolated(home.path(), core).arg("serve").spawn()?);
    let socket = home.path().join(".mcbtodo/state/mcbtodo-daemon.sock");
    owner.wait_until(|| Ok(UnixStream::connect(&socket).is_ok()))?;
    let image = fs::read_link(format!("/proc/{}/exe", owner.0.id()))?;
    ensure!(
        image == core.canonicalize()?,
        "service image does not match installed core"
    );
    println!(
        "Verified service socket and process image {}",
        image.display()
    );
    owner.stop()
}

#[cfg(target_os = "macos")]
pub(crate) fn reopen(core: &Path, desktop: &Path) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let sample = super::History::seed(dir.path(), core)?;
    let head = || {
        output(
            isolated(&sample.home, core)
                .arg("--vault")
                .arg(&sample.source)
                .args(["workspace", "head"]),
        )
    };
    let before = head()?;
    for _ in 0..2 {
        let mut app = Process(
            isolated(&sample.home, desktop)
                .arg("--vault")
                .arg(&sample.source)
                .args(["--timezone", "UTC"])
                .spawn()?,
        );
        let pid = app.0.id().to_string();
        let mut previous = std::collections::BTreeSet::new();
        app.wait_until(|| {
            let children = Command::new("/usr/bin/pgrep")
                .args(["-P", &pid, "-x", "mcbtodo"])
                .output()?;
            if !children.status.success() {
                previous.clear();
                return Ok(false);
            }
            // One-shot probes can briefly overlap the attached core.
            let current = String::from_utf8(children.stdout)?
                .split_whitespace()
                .map(str::parse::<u32>)
                .collect::<Result<std::collections::BTreeSet<_>, _>>()?;
            for child in current.intersection(&previous) {
                let active = Command::new("/usr/sbin/lsof")
                    .args(["-a", "-p", &child.to_string(), "-d", "txt", "-t"])
                    .arg(core)
                    .output()?;
                if active.status.success()
                    && String::from_utf8(active.stdout)?.trim() == child.to_string()
                {
                    return Ok(true);
                }
            }
            previous = current;
            Ok(false)
        })?;
        app.stop()?;
        // A private pipe closes with its owner. Wait for its write lock to go away.
        let deadline = Instant::now() + Duration::from_secs(10);
        let after = loop {
            match head() {
                Ok(value) => break value,
                Err(error) if Instant::now() >= deadline => return Err(error),
                Err(_) => thread::sleep(Duration::from_millis(100)),
            }
        };
        ensure!(
            before == after,
            "opening the installed .app changed the workspace"
        );
    }
    println!("Opened and reopened the installed .app with the verified adjacent private core");
    Ok(())
}
