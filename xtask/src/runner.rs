//! Exercise the same Bubblewrap launch as the SDK's isolated desktop agents.
//! Only an explicit CI setup step may provision a disposable hosted runner.
use anyhow::{Context, Result, ensure};
use std::{env, fs, process::Command, time::Instant};

const RESTRICTION: &str = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";
const PROFILE: &str =
    "abi <abi/4.0>,\nprofile mcbtodo-ci-bwrap /usr/bin/bwrap flags=(unconfined) {\n  userns,\n}\n";

pub(super) fn check() -> Result<()> {
    let home = tempfile::tempdir()?;
    let start = Instant::now();
    // Keep the SDK's mount layout, capability drop and network mode. The
    // inert adapter performs no I/O and inherits no account or login data.
    let output = Command::new("/usr/bin/bwrap")
        .env_clear()
        .args([
            "--unshare-all",
            "--share-net",
            "--cap-drop",
            "ALL",
            "--die-with-parent",
            "--new-session",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/bin",
            "/bin",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
            "--dir",
            "/work",
            "--chdir",
            "/work",
            "--bind",
        ])
        .arg(home.path())
        .args([
            "/home",
            "--ro-bind",
            "/usr/bin/true",
            "/agent",
            "--",
            "/agent",
        ])
        .output()
        .context("launching the Desktop Agent sandbox with /usr/bin/bwrap")?;
    eprintln!(
        "Desktop Agent sandbox probe: {} after {:?}",
        output.status,
        start.elapsed()
    );
    ensure!(
        output.status.success(),
        "Desktop Agent isolation unavailable: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(())
}

fn hosted(actions: Option<&str>, runner: Option<&str>) -> bool {
    actions == Some("true") && runner == Some("github-hosted")
}

pub(super) fn setup() -> Result<()> {
    ensure!(
        hosted(
            env::var("GITHUB_ACTIONS").ok().as_deref(),
            env::var("RUNNER_ENVIRONMENT").ok().as_deref()
        ),
        "setup-runner only provisions GitHub-hosted runners"
    );
    let Err(first) = check() else { return Ok(()) };
    eprintln!("Initial probe: {first:#}");
    // Same per-executable grant as mcbtodo's setup-runner --bubblewrap-only.
    // Never change a sysctl or replace an existing AppArmor policy.
    if !fs::read_to_string(RESTRICTION).is_ok_and(|v| v.trim() == "1") {
        return Err(first);
    }
    let tmp = tempfile::tempdir_in(env::var_os("RUNNER_TEMP").context("missing RUNNER_TEMP")?)?;
    let profile = tmp.path().join("bwrap");
    fs::write(&profile, PROFILE)?;
    crate::run(
        Command::new("sudo")
            .args(["-n", "apparmor_parser", "--add"])
            .arg(&profile),
    )?;
    check().context("Desktop Agent probe still failed after the runner's Bubblewrap grant")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn setup_excludes_local_and_self_hosted_runners() {
        assert!(hosted(Some("true"), Some("github-hosted")));
        assert!(!hosted(None, None));
        assert!(!hosted(Some("true"), Some("self-hosted")));
        assert!(!hosted(Some("false"), Some("github-hosted")));
        assert!(!hosted(None, Some("github-hosted")));
    }
}
