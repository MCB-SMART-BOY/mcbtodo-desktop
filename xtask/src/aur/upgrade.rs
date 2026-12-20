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
    BuildInfo, output, run, sha256,
    system::{BIN, ENTRY, ICON, NAME, REQUIRES},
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
            .env("HOME", self.work.path().join("home"));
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
            !result.status.success() && log.contains("mcbtodo="),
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
        let info: BuildInfo =
            serde_json::from_str(&output(self.command(BIN).arg("--build-info"))?)?;
        info.validate()?;
        let req: serde_json::Value = serde_json::from_slice(&fs::read(self.root.join(REQUIRES))?)?;
        ensure!(
            info.core == core.upstream()?
                && info.version == app.upstream()?
                && req == info.requirements(),
            "installed desktop disagrees with package requirements"
        );
        Ok(())
    }
}

pub fn upgrade(old: &Path, core: &Path, first: &Path, next: &Path) -> Result<()> {
    ensure!(
        !rustix::process::geteuid().is_root(),
        "run aur-upgrade as an ordinary user"
    );
    let old = Package::read(old)?;
    let core = Package::read(core)?;
    let first = Package::read(first)?;
    let next = Package::read(next)?;
    core.check_upgrade(&old, "mcbtodo")?;
    next.check_upgrade(&first, NAME)?;

    let sandbox = Sandbox::new()?;
    sandbox.reject("-U", &first.path)?;
    run(&mut sandbox.transaction("-U", &old.path))?;
    sandbox.reject("-U", &first.path)?;
    run(&mut sandbox.transaction("-U", &core.path))?;
    sandbox.absent(&[BIN, ENTRY, ICON])?;
    let hashes = sandbox.core_hashes()?;
    for app in [&first, &next] {
        run(&mut sandbox.transaction("-U", &app.path))?;
        ensure!(
            sandbox.core_hashes()? == hashes,
            "desktop installation changed core files"
        );
        sandbox.check_desktop(app, &core)?;
        sandbox.reject("-R", &core.name)?;
        sandbox.reject("-U", &old.path)?;
    }
    run(&mut sandbox.transaction("-R", &next.name))?;
    sandbox.absent(&[BIN, ENTRY, ICON, "usr/share/doc/mcbtodo-desktop"])?;
    ensure!(
        sandbox.core_hashes()? == hashes,
        "desktop removal changed core files"
    );
    output(sandbox.command(CORE).args(["serve", "--help"]))?;
    run(&mut sandbox.transaction("-R", &core.name))?;
    sandbox.absent(&[CORE, UNIT, VERSION])
}
