//! Manual, post-release checks. The normal package and publish commands never
//! run a system transaction.
mod archive;
mod inputs;
#[cfg(any(windows, test))]
mod msix;
#[cfg(target_os = "linux")]
mod runtime;
mod workspace;

use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
pub(crate) use inputs::Pair;
use inputs::Releases;
use std::env::consts::{ARCH, OS};

#[cfg(target_os = "linux")]
pub(crate) use runtime::service;
pub(crate) use workspace::History;

#[derive(Clone, Copy, Debug, ValueEnum)]
pub enum Mode {
    Archive,
    #[cfg(target_os = "linux")]
    Packages,
    #[cfg(windows)]
    Msi,
    #[cfg(windows)]
    Msix,
}

#[derive(Args)]
pub struct Options {
    #[arg(value_enum)]
    mode: Mode,
    /// Full commit of the core release tag.
    #[arg(long)]
    core_commit: String,
    /// Full commit of the Desktop release tag.
    #[arg(long)]
    desktop_commit: String,
    /// Published core version without a v prefix.
    #[arg(long)]
    core_version: String,
    /// Published Desktop version without a v prefix.
    #[arg(long)]
    desktop_version: String,
}

#[test]
fn installation_targets_match_the_official_builds() {
    for arch in ["x86_64", "aarch64"] {
        for os in ["linux", "windows"] {
            assert!(crate::check_target(os, arch).is_ok());
        }
        assert!(crate::check_target("macos", arch).is_err());
    }
    assert!(crate::check_target("linux", "arm64").is_err());
    assert!(crate::check_target("windows", "x86").is_err());
}

impl Options {
    pub fn run(self) -> Result<()> {
        crate::check_target(OS, ARCH)?;
        #[cfg(windows)]
        crate::windows::native_cpu(ARCH)?;
        #[cfg(target_os = "linux")]
        if matches!(self.mode, Mode::Packages) {
            package_namespace()?;
        }
        let dir = tempfile::Builder::new().prefix("mcb-install-").tempdir()?;
        let releases = Releases::new(&self)?;
        let pair = releases.fetch(dir.path(), self.mode)?;
        match self.mode {
            Mode::Archive => archive::exercise(dir.path(), &pair),
            #[cfg(target_os = "linux")]
            Mode::Packages => crate::upgrade::paired(dir.path(), &pair),
            #[cfg(windows)]
            Mode::Msi => crate::msi_test::paired(dir.path(), &pair),
            #[cfg(windows)]
            Mode::Msix => msix::paired(&pair),
        }?;
        println!("Verified {:?} installation on {OS}-{ARCH}", self.mode);
        Ok(())
    }
}

impl Pair {
    pub(crate) fn installed(
        &self,
        core: &std::path::Path,
        desktop: &std::path::Path,
    ) -> Result<()> {
        for (file, hash) in [(core, &self.core_hash), (desktop, &self.desktop_hash)] {
            ensure!(
                file.symlink_metadata()?.is_file() && crate::sha256(file)? == *hash,
                "installed bytes differ from release at {}",
                file.display()
            );
            #[cfg(target_os = "linux")]
            crate::verify_elf(file, ARCH)?;
            #[cfg(windows)]
            crate::portable::check_windows(file, ARCH)?;
        }
        let app = crate::build_info(desktop)?;
        ensure!(
            app == self.info,
            "installed Desktop disagrees with its release"
        );
        crate::check_core(
            core,
            app.workspace_ipc,
            &app.workspace_contract,
            Some(&self.core_version),
        )?;
        println!(
            "Verified installed {} + {} IPC {}",
            self.core_version, app.version, app.workspace_ipc
        );
        Ok(())
    }
}

// Re-exec only this verifier, never Cargo. Use the same per-executable
// Bubblewrap grant as setup-runner. The only writable installation roots
// are temporary and the process needs the network for public downloads.
#[cfg(target_os = "linux")]
fn package_namespace() -> Result<()> {
    use anyhow::Context;
    use std::{env, fs, os::unix::process::CommandExt, process::Command};

    if rustix::process::geteuid().is_root() {
        let mapping = fs::read_to_string("/proc/self/uid_map")?;
        ensure!(
            mapped_user(&mapping),
            "package tests require a private user namespace; run as an ordinary user"
        );
        println!(
            "Verified private package user namespace: {}",
            mapping.trim()
        );
        return Ok(());
    }

    let error = Command::new("/usr/bin/bwrap")
        .env_clear()
        .args(["--unshare-all", "--share-net", "--uid", "0", "--gid", "0"])
        .args(["--die-with-parent", "--new-session", "--cap-drop", "ALL"])
        // dpkg and rpm chroot into their separate temporary package roots.
        .args(["--cap-add", "CAP_SYS_CHROOT"])
        .args(["--ro-bind", "/usr", "/usr"])
        .args(["--ro-bind", "/etc", "/etc"])
        .args(["--ro-bind-try", "/nix/store", "/nix/store"])
        .args([
            "--ro-bind-try",
            "/run/systemd/resolve",
            "/run/systemd/resolve",
        ])
        .args(["--symlink", "usr/bin", "/bin"])
        .args(["--symlink", "usr/sbin", "/sbin"])
        .args(["--symlink", "usr/lib", "/lib"])
        .args(["--symlink", "usr/lib64", "/lib64"])
        .args(["--dev", "/dev", "--proc", "/proc"])
        .args(["--tmpfs", "/tmp", "--dir", "/var/tmp", "--dir", "/tmp/home"])
        .args(["--chdir", "/tmp", "--setenv", "HOME", "/tmp/home"])
        .args([
            "--setenv",
            "PATH",
            "/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin",
        ])
        .arg("--ro-bind")
        .arg(env::current_exe()?)
        .args(["/verifier", "--", "/verifier"])
        .args(env::args_os().skip(1))
        .exec();
    Err(error).context("launching the release package test with /usr/bin/bwrap")
}

#[cfg(target_os = "linux")]
fn mapped_user(map: &str) -> bool {
    let mut fields = map.split_whitespace();
    fields.next() == Some("0")
        && fields
            .next()
            .and_then(|s| s.parse::<u32>().ok())
            .is_some_and(|id| id > 0)
        && fields.next() == Some("1")
        && fields.next().is_none()
}

// A parent pwsh can export its own PSModulePath to Windows PowerShell.
// Use the system engine with its matching built-in modules for both checks.
#[cfg(windows)]
pub(crate) fn powershell(script: &str) -> Result<std::process::Command> {
    use anyhow::Context;
    let root =
        std::path::PathBuf::from(std::env::var_os("SystemRoot").context("missing SystemRoot")?);
    ensure!(root.is_absolute(), "expected absolute SystemRoot");
    let home = root.join(r"System32\WindowsPowerShell\v1.0");
    let mut command = std::process::Command::new(home.join("powershell.exe"));
    command.env("PSModulePath", home.join("Modules")).args([
        "-NoLogo",
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        script,
    ]);
    Ok(command)
}

#[cfg(any(windows, test))]
fn check_signature(status: &str) -> Result<()> {
    ensure!(
        matches!(status, "Valid" | "NotSigned"),
        "unexpected signature status: {status}"
    );
    Ok(())
}

#[cfg(windows)]
pub(crate) fn signature(path: &std::path::Path) -> Result<()> {
    let status = crate::output(
        powershell(r#"$ErrorActionPreference = 'Stop'
Import-Module "$PSHOME\Modules\Microsoft.PowerShell.Security\Microsoft.PowerShell.Security.psd1" -ErrorAction Stop
(Get-AuthenticodeSignature -LiteralPath $env:MCB_TEST_FILE -ErrorAction Stop).Status.ToString()"#)?
            .env("MCB_TEST_FILE", path),
    )?;
    println!("Authenticode {}: {status}", path.display());
    check_signature(&status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn packages_require_one_non_root_user_mapped_to_namespace_root() {
        assert!(mapped_user("         0       1001          1\n"));
        for invalid in [
            "0 0 4294967295",
            "0 0 1",
            "0 1001 2",
            "1 1001 1",
            "0 1001 1\n1 1002 1",
            "",
        ] {
            assert!(!mapped_user(invalid), "{invalid}");
        }
    }

    #[test]
    fn authenticode_requires_an_explicit_accepted_result() {
        for status in ["Valid", "NotSigned"] {
            check_signature(status).unwrap();
        }
        for status in [
            "",
            "UnknownError",
            "HashMismatch",
            "NotTrusted",
            "Valid\nNotSigned",
        ] {
            assert!(check_signature(status).is_err(), "{status}");
        }
    }
}
