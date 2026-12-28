//! Verify the installed Linux service without stopping unrelated processes.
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
