//! Exercise real libalpm transactions without installing anything on the host.
use std::{
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use tempfile::TempDir;
use walkdir::WalkDir;

use crate::{
    build_info, check_core, output, run, sha256,
    system::{BIN, ENTRY, ICON, NAME, REQUIRES, desktop_hashes},
};

const CORE: &str = "usr/bin/mcbtodo";
const UNIT: &str = "usr/lib/systemd/user/mcbtodo-daemon.service";
const VERSION: &str = "usr/share/doc/mcbtodo/version";

struct Package {
    path: PathBuf,
    name: String,
    version: String,
}

impl Package {
    fn read(path: &Path) -> Result<Self> {
        let path = path.canonicalize()?;
        let line = output(
            Command::new("pacman")
                .env("LC_ALL", "C")
                .arg("-Qp")
                .arg(&path),
        )?;
        let (name, version) = line
            .split_once(' ')
            .context("missing local package version")?;
        Ok(Self {
            path,
            name: name.into(),
            version: version.into(),
        })
    }

    fn upstream(&self) -> Result<&str> {
        Ok(self
            .version
            .rsplit_once('-')
            .context("expected version-release")?
            .0)
    }

    fn check_upgrade(&self, previous: &Self, expected: &str) -> Result<()> {
        ensure!(
            self.name == expected || self.name == format!("{expected}-bin"),
            "unexpected package {}",
            self.name
        );
        ensure!(
            self.name == previous.name
                && output(
                    Command::new("vercmp")
                        .arg(&self.version)
                        .arg(&previous.version)
                )? == "1",
            "expected two increasing versions of {}",
            self.name
        );
        Ok(())
    }
}

// A path supplied by the caller can never become the transaction root.
struct Sandbox {
    work: TempDir,
    root: PathBuf,
}

impl Sandbox {
    fn new() -> Result<Self> {
        let work = tempfile::tempdir()?;
        let root = work.path().join("root");
        fs::create_dir(work.path().join("home"))?;
        fs::create_dir_all(root.join("var/cache/pacman/pkg"))?;
        let db = root.join("var/lib/pacman/local");
        fs::create_dir_all(&db)?;
        // Include the actual runtime dependencies, excluding any host mcbtodo packages.
        let local = Path::new("/var/lib/pacman/local");
        for entry in WalkDir::new(local)
            .min_depth(1)
            .into_iter()
            .filter_entry(|entry| {
                entry.depth() != 1
                    || !entry
                        .file_name()
                        .as_encoded_bytes()
                        .starts_with(b"mcbtodo-")
            })
        {
            let entry = entry?;
            let dest = db.join(entry.path().strip_prefix(local)?);
            if entry.file_type().is_dir() {
                fs::create_dir(dest)?;
            } else {
                ensure!(
                    entry.file_type().is_file(),
                    "unexpected pacman metadata type"
                );
                fs::copy(entry.path(), dest)?;
            }
        }
        fs::write(
            work.path().join("pacman.conf"),
            "[options]\nArchitecture = auto\nLocalFileSigLevel = Never\n",
        )?;
        Ok(Self { work, root })
    }

    fn command(&self, exe: impl AsRef<OsStr>) -> Command {
        let mut cmd = Command::new(exe);
        cmd.current_dir(&self.root)
            .env("LC_ALL", "C")
            .env("HOME", self.work.path().join("home"))
            .env_remove("MCB_SESSION")
            .env_remove("MCB_VAULT")
            .env_remove("MCB_RUNTIME_DIR");
        cmd
    }

    fn transaction(&self, op: &str, target: impl AsRef<OsStr>) -> Command {
        let mut cmd = self.command("fakeroot");
        cmd.args(["--", "pacman", "--root"])
            .arg(&self.root)
            .arg("--dbpath")
            .arg(self.root.join("var/lib/pacman"))
            .arg("--logfile")
            .arg(self.work.path().join("log"))
            .arg("--config")
            .arg(self.work.path().join("pacman.conf"))
            .args(["--noconfirm", "--noscriptlet", op])
            .arg(target);
        cmd
    }

    fn reject(&self, op: &str, target: impl AsRef<OsStr>) -> Result<()> {
        let result = self.transaction(op, target).output()?;
        let log = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        ensure!(
            !result.status.success() && log.contains("mcbtodo-workspace-ipc-"),
            "expected rejection of an incompatible core dependency: {log}"
        );
        Ok(())
    }

    fn core_hashes(&self) -> Result<[String; 3]> {
        Ok([
            sha256(&self.root.join(CORE))?,
            sha256(&self.root.join(UNIT))?,
            sha256(&self.root.join(VERSION))?,
        ])
    }

    fn absent(&self, paths: &[&str]) -> Result<()> {
        for path in paths {
            let file = self.root.join(path);
            ensure!(
                !file.try_exists()? && !file.is_symlink(),
                "unexpected installed file: {path}"
            );
        }
        Ok(())
    }

    fn check_desktop(&self, app: &Package, core: &Package) -> Result<()> {
        ensure!(
            self.root.join(ENTRY).is_file() && self.root.join(ICON).is_file(),
            "missing desktop launcher or icon"
        );
        let info = build_info(&self.root.join(BIN))?;
        let req: serde_json::Value = serde_json::from_slice(&fs::read(self.root.join(REQUIRES))?)?;
        check_core(
            &self.root.join(CORE),
            info.workspace_ipc,
            Some(&info.workspace_contract),
            Some(core.upstream()?),
        )?;
        ensure!(
            info.version == app.upstream()? && req == info.requirements(),
            "installed desktop disagrees with package requirements"
        );
        Ok(())
    }
}

pub fn upgrade(old: &Path, core: &Path, first: &Path, next: &Path, next_core: &Path) -> Result<()> {
    ensure!(
        !rustix::process::geteuid().is_root(),
        "run aur-upgrade as an ordinary user"
    );
    let old = Package::read(old)?;
    let core = Package::read(core)?;
    let first = Package::read(first)?;
    let next = Package::read(next)?;
    let updated = Package::read(next_core)?;
    core.check_upgrade(&old, "mcbtodo")?;
    updated.check_upgrade(&core, "mcbtodo")?;
    next.check_upgrade(&first, NAME)?;

    let sandbox = Sandbox::new()?;
    sandbox.reject("-U", &first.path)?;
    run(&mut sandbox.transaction("-U", &old.path))?;
    sandbox.reject("-U", &first.path)?;
    run(&mut sandbox.transaction("-U", &core.path))?;
    sandbox.absent(&[BIN, ENTRY, ICON])?;
    let vault = sandbox.work.path().join("home/vault");
    let workspace = |args: &[&str]| {
        output(
            sandbox
                .command(CORE)
                .arg("--vault")
                .arg(&vault)
                .arg("workspace")
                .args(args),
        )
    };
    workspace(&["init", "Regression"])?;
    let head = workspace(&["head"])?;
    let install_desktop = |app: &Package, runtime: &Package| -> Result<()> {
        let hashes = sandbox.core_hashes()?;
        run(&mut sandbox.transaction("-U", &app.path))?;
        ensure!(
            sandbox.core_hashes()? == hashes && workspace(&["head"])? == head,
            "desktop installation changed core files or workspace"
        );
        sandbox.check_desktop(app, runtime)?;
        sandbox.reject("-R", &runtime.name)?;
        sandbox.reject("-U", &old.path)?;
        Ok(())
    };
    install_desktop(&first, &core)?;
    let desktop = desktop_hashes(&sandbox.root)?;
    let before = sandbox.core_hashes()?;
    run(&mut sandbox.transaction("-U", &updated.path))?;
    sandbox.check_desktop(&first, &updated)?;
    let hashes = sandbox.core_hashes()?;
    ensure!(hashes[0] != before[0], "core executable was not upgraded");
    ensure!(
        desktop == desktop_hashes(&sandbox.root)? && workspace(&["head"])? == head,
        "core upgrade changed the desktop payload or workspace"
    );
    install_desktop(&next, &updated)?;
    run(&mut sandbox.transaction("-R", &next.name))?;
    sandbox.absent(&[BIN, ENTRY, ICON, "usr/share/doc/mcbtodo-desktop"])?;
    ensure!(
        sandbox.core_hashes()? == hashes && workspace(&["head"])? == head,
        "desktop removal changed core files or workspace"
    );
    output(sandbox.command(CORE).args(["serve", "--help"]))?;
    run(&mut sandbox.transaction("-R", &updated.name))?;
    ensure!(vault.is_dir(), "uninstall lost workspace");
    sandbox.absent(&[CORE, UNIT, VERSION])
}

/// Unlike aur-upgrade, start with the two real IPC 9 packages already installed.
pub fn pair_upgrade(
    old_core: &Path,
    old_desktop: &Path,
    core: &Path,
    desktop: &Path,
) -> Result<()> {
    ensure!(
        !rustix::process::geteuid().is_root(),
        "run aur-pair-upgrade as an ordinary user"
    );
    let old_core = Package::read(old_core)?;
    let old_desktop = Package::read(old_desktop)?;
    let core = Package::read(core)?;
    let desktop = Package::read(desktop)?;
    core.check_upgrade(&old_core, "mcbtodo")?;
    desktop.check_upgrade(&old_desktop, NAME)?;
    ensure!(
        old_core.upstream()? == "0.10.1" && old_desktop.upstream()? == "0.11.4",
        "expected the last IPC 9 releases"
    );
    let sandbox = Sandbox::new()?;
    let files = || Ok::<_, anyhow::Error>((sandbox.core_hashes()?, desktop_hashes(&sandbox.root)?));
    let runtime = sandbox.root.join(CORE);
    let gui = sandbox.root.join(BIN);
    run(sandbox
        .transaction("-U", &old_core.path)
        .arg(&old_desktop.path))?;
    for (path, version) in [
        (&runtime, old_core.upstream()?),
        (&gui, old_desktop.upstream()?),
    ] {
        let info: serde_json::Value = serde_json::from_str(&crate::probe(path, "--build-info")?)?;
        ensure!(
            info["workspace_ipc"] == 9 && info["version"] == version,
            "wrong previous Arch package payload"
        );
    }
    crate::release_upgrade::service(&runtime)?;
    let mut history = crate::release_upgrade::History::seed(sandbox.work.path(), &runtime)?;
    let before = files()?;
    for package in [&desktop.path, &core.path] {
        sandbox.reject("-U", package)?;
        ensure!(
            files()? == before,
            "rejected mixed transaction changed installed files"
        );
        history.unchanged()?;
    }
    run(sandbox.transaction("-U", &core.path).arg(&desktop.path))?;
    sandbox.check_desktop(&desktop, &core)?;
    let after = files()?;
    ensure!(
        before.0[0] != after.0[0] && sha256(&gui)? != before.1[0],
        "pair upgrade did not replace both executables"
    );
    crate::release_upgrade::service(&runtime)?;
    history.migrate(&runtime)?;
    sandbox.reject("-R", &core.name)?;
    run(&mut sandbox.transaction("-R", &desktop.name))?;
    ensure!(
        sandbox.core_hashes()? == after.0,
        "desktop removal changed the core"
    );
    run(&mut sandbox.transaction("-R", &core.name))?;
    sandbox.absent(&[CORE, UNIT, VERSION, BIN, ENTRY, ICON, REQUIRES])?;
    history.unchanged()?;
    println!(
        "Paired Arch upgrade and removal passed for {} and {}",
        core.name, desktop.name
    );
    Ok(())
}
