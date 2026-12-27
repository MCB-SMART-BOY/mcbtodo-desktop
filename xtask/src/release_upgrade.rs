//! Manual, post-release checks. The normal package and publish commands never
//! fetch a previous installer or run a system transaction.
mod archive;
mod inputs;
#[cfg(any(target_os = "linux", target_os = "macos"))]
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
}

#[derive(Args)]
pub struct Options {
    #[arg(value_enum)]
    mode: Mode,
    /// Full commit of the new core release tag.
    #[arg(long)]
    core_commit: String,
    /// Full commit of the new Desktop release tag.
    #[arg(long)]
    desktop_commit: String,
    /// Published core version without a v prefix.
    #[arg(long)]
    core_version: String,
    /// Published Desktop version without a v prefix.
    #[arg(long)]
    desktop_version: String,
}

impl Options {
    pub fn run(self) -> Result<()> {
        ensure!(
            matches!(ARCH, "aarch64" | "x86_64") && matches!(OS, "linux" | "macos" | "windows"),
            "unsupported native platform {OS}-{ARCH}"
        );
        #[cfg(windows)]
        crate::windows::native_cpu(ARCH)?;
        // Re-execute only the verifier inside a private user namespace, as
        // test-upgrade does. Keep the package database and all files temporary.
        #[cfg(target_os = "linux")]
        if matches!(self.mode, Mode::Packages) && !rustix::process::geteuid().is_root() {
            use std::os::unix::process::CommandExt;
            return Err(std::process::Command::new("unshare")
                .args(["--user", "--map-root-user"])
                .arg(std::env::current_exe()?)
                .args(std::env::args_os().skip(1))
                .exec()
                .into());
        }
        let dir = tempfile::Builder::new().prefix("mcb-upgrade-").tempdir()?;
        let releases = Releases::new(&self)?;
        let [old, new] = releases.fetch(dir.path(), self.mode)?;
        match self.mode {
            Mode::Archive => archive::exercise(dir.path(), &old, &new),
            #[cfg(target_os = "linux")]
            Mode::Packages => crate::upgrade::paired(dir.path(), &old, &new),
            #[cfg(windows)]
            Mode::Msi => crate::msi_test::paired(dir.path(), &old, &new),
        }?;
        println!("Verified {:?} upgrade on {OS}-{ARCH}", self.mode);
        Ok(())
    }
}

impl Pair {
    pub(crate) fn installed(
        &self,
        core: &std::path::Path,
        desktop: &std::path::Path,
    ) -> Result<()> {
        use crate::{probe, sha256};
        use serde_json::Value;
        for (file, hash, version) in [
            (core, &self.core_hash, &self.core_version),
            (desktop, &self.desktop_hash, &self.desktop_version),
        ] {
            ensure!(
                file.symlink_metadata()?.is_file() && sha256(file)? == *hash,
                "installed bytes differ from release at {}",
                file.display()
            );
            #[cfg(target_os = "linux")]
            crate::verify_elf(file, ARCH)?;
            #[cfg(not(target_os = "linux"))]
            crate::portable::check_machine(file, OS, ARCH)?;
            let info: Value = serde_json::from_str(&probe(file, "--build-info")?)?;
            ensure!(
                (if file == core {
                    info["program"] == "mcbtodo"
                } else {
                    info["sdk"] == self.desktop_sdk
                }) && info["version"] == *version
                    && info["workspace_ipc"] == self.ipc
                    && info.get("workspace_contract").and_then(Value::as_str)
                        == self.contract.as_deref(),
                "wrong installed release identity at {}",
                file.display()
            );
        }
        if self.contract.is_some() {
            let app = crate::build_info(desktop)?;
            crate::check_core(
                core,
                app.workspace_ipc,
                Some(&app.workspace_contract),
                Some(&self.core_version),
            )?;
        }
        println!(
            "Verified installed {} + {} IPC {}",
            self.core_version, self.desktop_version, self.ipc
        );
        Ok(())
    }
}

#[cfg(windows)]
pub(crate) fn signature(path: &std::path::Path) -> Result<()> {
    let status = crate::output(
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-AuthenticodeSignature -LiteralPath $env:MCB_TEST_FILE).Status.ToString()",
            ])
            .env("MCB_TEST_FILE", path),
    )?;
    println!("Authenticode {}: {status}", path.display());
    ensure!(
        matches!(status.as_str(), "Valid" | "NotSigned"),
        "unexpected signature status: {status}"
    );
    Ok(())
}
