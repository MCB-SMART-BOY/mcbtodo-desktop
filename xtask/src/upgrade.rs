//! Exercise package transactions against disposable roots. Only the external
//! libraries and an incompatible core are fixtures. Package dependencies stay on.
use std::{
    collections::BTreeSet,
    fs::{self, Permissions},
    os::unix::{fs::PermissionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, ensure};
use tempfile::TempDir;

use crate::{
    arch, build_info, deb_arch, install, output, run, sha256,
    system::{self, BIN, COPYRIGHT, ENTRY, ICON, LICENSE, NAME, REQUIRES, deb_field},
};

const CORE: &str = "mcbtodo";
const CORE_BIN: &str = "usr/bin/mcbtodo";
const SERVICE: &str = "usr/lib/systemd/user/mcbtodo-daemon.service";

fn deb_version(dir: &Path, name: &str, cpu: &str) -> Result<String> {
    let mut candidates = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let file = entry.file_name();
        let file = file.to_string_lossy();
        if file.starts_with(&format!("{name}_")) && file.ends_with(&format!("-1_{cpu}.deb")) {
            candidates.push(entry.path());
        }
    }
    let [file] = candidates.as_slice() else {
        anyhow::bail!(
            "expected exactly one {name} DEB for {cpu} in {}",
            dir.display()
        );
    };
    let version = deb_field(file, "Version")?;
    ensure!(
        file == &dir.join(format!("{name}_{version}_{cpu}.deb")),
        "filename does not match package version"
    );
    Ok(version)
}

struct Packages {
    version: String,
    deb: PathBuf,
    rpm: PathBuf,
}

impl Packages {
    fn new(dir: &Path, name: &str, version: String) -> Result<Self> {
        let cpu = arch()?;
        let deb_cpu = deb_arch(cpu)?;
        let deb = dir.join(format!("{name}_{version}_{deb_cpu}.deb"));
        let rpm = dir.join(format!("{name}-{version}.{cpu}.rpm"));
        ensure!(
            deb.is_file() && rpm.is_file(),
            "missing {name} package pair for {version}"
        );
        Ok(Self { version, deb, rpm })
    }

    fn file(&self, format: Format) -> &Path {
        match format {
            Format::Deb => &self.deb,
            Format::Rpm => &self.rpm,
        }
    }
}

fn deb_provides(depends: &str) -> impl Iterator<Item = String> + '_ {
    depends.split(',').filter_map(|dependency| {
        let name = dependency.split_whitespace().next()?;
        (name.starts_with("lib") || name.starts_with("fonts-")).then(|| format!("{name} (= 100.0)"))
    })
}

fn rpm_provides(requires: &str) -> impl Iterator<Item = String> + '_ {
    requires
        .lines()
        .filter(|line| {
            ["lib", "ld-", "rtld(", "font("]
                .iter()
                .any(|prefix| line.starts_with(prefix))
        })
        .map(|line| format!("Provides: {line}"))
}

fn fixtures(work: &Path, packages: [&Packages; 4]) -> Result<()> {
    let deb_cpu = deb_arch(arch()?)?;
    let mut deb = BTreeSet::new();
    let mut rpm = BTreeSet::new();
    for package in packages {
        deb.extend(deb_provides(&deb_field(&package.deb, "Depends")?));
        rpm.extend(rpm_provides(&output(
            system::rpm(work).arg("-qpR").arg(&package.rpm),
        )?));
    }
    let host = work.join("host");
    fs::create_dir_all(host.join("DEBIAN"))?;
    fs::set_permissions(host.join("DEBIAN"), Permissions::from_mode(0o755))?;
    let deps = deb.into_iter().collect::<Vec<_>>().join(", ");
    let control = format!(
        "Package: fixture-host
Version: 1
Architecture: {deb_cpu}
Maintainer: CI <ci@example.com>
Description: External runtime fixture
Provides: mcbtodo-workspace-ipc-0, {deps}
"
    );
    fs::write(host.join("DEBIAN/control"), control)?;
    run(Command::new("dpkg-deb")
        .arg("--build")
        .arg(&host)
        .arg(work.join("host.deb")))?;

    let provides = rpm.into_iter().collect::<Vec<_>>().join("\n");
    let spec = format!(
        "Name: fixture-host
Version: 1
Release: 1
Summary: External runtime fixture
License: Apache-2.0
Provides: mcbtodo-workspace-ipc-0
{provides}
%description
External runtime fixture
%files
"
    );
    fs::write(work.join("host.spec"), spec)?;
    system::rpmbuild(work, "host.spec", None)
}

#[derive(Clone, Copy, Debug)]
enum Format {
    Deb,
    Rpm,
}

/// There is deliberately no constructor that accepts an installation root.
struct Sandbox {
    root: TempDir,
    format: Format,
}

impl Sandbox {
    fn new(work: &Path, format: Format) -> Result<Self> {
        let root = tempfile::tempdir_in(work)?;
        for dir in [
            "var/lib", "usr", "home", "run", "config", "cache", "data", "state",
        ] {
            fs::create_dir_all(root.path().join(dir))?;
        }
        fs::set_permissions(root.path().join("run"), Permissions::from_mode(0o700))?;
        Ok(Self { root, format })
    }

    fn isolated(&self, command: &mut Command) {
        let root = self.root.path();
        command
            .current_dir(root)
            .env("LC_ALL", "C")
            .env("HOME", root.join("home"))
            .env("XDG_RUNTIME_DIR", root.join("run"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("XDG_DATA_HOME", root.join("data"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env_remove("MCB_SESSION")
            .env_remove("MCB_VAULT")
            .env_remove("MCB_RUNTIME_DIR")
            .env_remove("DPKG_ADMINDIR")
            .env_remove("DPKG_ROOT");
    }

    fn transaction(&self, add: bool) -> Command {
        let root = self.root.path();
        let mut cmd = match self.format {
            Format::Deb => {
                let mut cmd = Command::new("dpkg");
                // User namespaces inherit a regular user's PATH. dpkg requires ldconfig
                // and start-stop-daemon even when no package triggers are enabled.
                let mut path = std::env::var_os("PATH").unwrap_or_else(|| "/usr/bin:/bin".into());
                path.push(":/usr/sbin:/sbin");
                cmd.env("PATH", path);
                // Minimal Ubuntu images may exclude /usr/share/doc by default.
                cmd.arg(format!("--root={}", root.display()))
                    .args([
                        "--no-triggers",
                        "--path-include=/usr/share/doc/mcbtodo-desktop/*",
                    ])
                    .arg(if add { "--install" } else { "--purge" });
                cmd
            }
            Format::Rpm => {
                let mut cmd = Command::new("rpm");
                cmd.arg("--root").arg(root).args([
                    "--dbpath",
                    "/var/lib/rpm",
                    "--nosignature",
                    "--noscripts",
                    "--notriggers",
                ]);
                if add {
                    cmd.args(["--upgrade", "--replacepkgs"]);
                } else {
                    cmd.arg("--erase");
                }
                cmd
            }
        };
        self.isolated(&mut cmd);
        cmd
    }

    fn reject(&self, command: &mut Command, required: &str) -> Result<()> {
        let result = command
            .output()
            .with_context(|| format!("running {command:?}"))?;
        let message = format!(
            "{}{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        ensure!(!result.status.success(), "unexpected success: {command:?}");
        ensure!(
            message.contains(required),
            "failure was not a rejection of the required core dependency: {message}"
        );
        Ok(())
    }

    fn core(&self, args: &[&str]) -> Result<String> {
        let root = self.root.path();
        let mut cmd = Command::new(root.join(CORE_BIN));
        self.isolated(&mut cmd);
        output(cmd.arg("--vault").arg(root.join("home/vault")).args(args))
    }

    fn snapshot(&self) -> Result<[String; 3]> {
        let root = self.root.path();
        Ok([
            sha256(&root.join(CORE_BIN))?,
            sha256(&root.join(SERVICE))?,
            self.core(&["workspace", "head"])?,
        ])
    }

    fn absent(&self, paths: &[&str]) -> Result<()> {
        for path in paths {
            let file = self.root.path().join(path);
            ensure!(
                matches!(file.symlink_metadata(), Err(e) if e.kind() == std::io::ErrorKind::NotFound),
                "unexpected file {}",
                file.display()
            );
        }
        Ok(())
    }

    fn exercise(
        &self,
        work: &Path,
        [runtime, updated]: [&Packages; 2],
        [first, last]: [&Packages; 2],
        contract: &crate::BuildInfo,
    ) -> Result<()> {
        let required = contract.core_dependency();
        let root = self.root.path();
        let fixture = match self.format {
            Format::Deb => work.join("host.deb"),
            Format::Rpm => work.join(format!("RPMS/{0}/fixture-host-1-1.{0}.rpm", arch()?)),
        };
        for incompatible in [false, true] {
            if incompatible {
                run(self.transaction(true).arg(&fixture))?;
            }
            self.reject(
                self.transaction(true).arg(first.file(self.format)),
                &required,
            )?;
            // dpkg unpacks the files before checking dependencies during configuration.
            if matches!(self.format, Format::Deb) {
                run(self.transaction(false).arg(NAME))?;
            }
        }
        let install_core = |package: &Packages| -> Result<()> {
            run(self.transaction(true).arg(package.file(self.format)))?;
            let version = package
                .version
                .strip_suffix("-1")
                .context("invalid core revision")?;
            crate::check_core(
                &root.join(CORE_BIN),
                contract.workspace_ipc,
                Some(&contract.workspace_contract),
                Some(version),
            )?;
            ensure!(
                fs::read_to_string(root.join(SERVICE))?
                    .lines()
                    .any(|line| line == "ExecStart=/usr/bin/mcbtodo serve"),
                "unexpected service executable"
            );
            Ok(())
        };
        install_core(runtime)?;
        self.absent(&[BIN, ENTRY, ICON])?;
        self.core(&["workspace", "init", "Regression"])?;
        let add_desktop = |package: &Packages| -> Result<()> {
            let before = self.snapshot()?;
            run(self.transaction(true).arg(package.file(self.format)))?;
            let info = system::verify_desktop(root, arch()?)?;
            ensure!(
                format!("{}-1", info.version) == package.version
                    && info.workspace_ipc == contract.workspace_ipc
                    && info.workspace_contract == contract.workspace_contract,
                "installed Desktop and core do not match"
            );
            ensure!(
                before == self.snapshot()?,
                "Desktop transaction changed the core or vault"
            );
            Ok(())
        };
        add_desktop(first)?;
        self.reject(self.transaction(false).arg(CORE), &required)?;

        let desktop = system::desktop_hashes(root)?;
        let before = self.snapshot()?;
        install_core(updated)?;
        let upgraded = self.snapshot()?;
        ensure!(before[0] != upgraded[0], "core executable was not upgraded");
        ensure!(
            before[2] == upgraded[2] && desktop == system::desktop_hashes(root)?,
            "core upgrade changed the vault or Desktop payload"
        );
        self.reject(self.transaction(false).arg(CORE), &required)?;
        add_desktop(last)?;
        run(self.transaction(false).arg(NAME))?;
        self.absent(&[BIN, ENTRY, ICON, REQUIRES, LICENSE])?;
        ensure!(
            upgraded == self.snapshot()?,
            "uninstall changed the core or vault"
        );
        add_desktop(last)?;
        run(self.transaction(false).arg(NAME))?;
        run(self.transaction(false).arg(CORE))?;
        self.absent(&[CORE_BIN, SERVICE])?;
        ensure!(root.join("home/vault").is_dir(), "uninstall lost workspace");
        println!(
            "{:?} independent upgrades passed for core {} -> {} and Desktop {} -> {} ({required})",
            self.format, runtime.version, updated.version, first.version, last.version
        );
        Ok(())
    }
}

pub fn test(core_dir: &Path, desktop_dir: &Path, next: &Path, next_core_dir: &Path) -> Result<()> {
    // Restart just the test as namespace root, leaving Cargo and its cache unprivileged.
    if !rustix::process::geteuid().is_root() {
        return Err(Command::new("unshare")
            .args(["--user", "--map-root-user"])
            .arg(std::env::current_exe()?)
            .args(["test-upgrade", "--"])
            .args([core_dir, desktop_dir, next, next_core_dir])
            .exec())
        .context("test-upgrade needs util-linux and unprivileged user namespaces");
    }
    let core_dir = core_dir.canonicalize()?;
    let desktop_dir = desktop_dir.canonicalize()?;
    let next_core_dir = next_core_dir.canonicalize()?;
    let next = next.canonicalize()?;
    let temp = tempfile::tempdir()?;
    let work = temp.path().canonicalize()?;
    let cpu = deb_arch(arch()?)?;
    ensure!(
        output(Command::new("dpkg").arg("--print-architecture"))? == cpu,
        "expected native dpkg"
    );
    let runtime = Packages::new(&core_dir, CORE, deb_version(&core_dir, CORE, cpu)?)?;
    let updated = Packages::new(
        &next_core_dir,
        CORE,
        deb_version(&next_core_dir, CORE, cpu)?,
    )?;
    run(Command::new("dpkg").args([
        "--compare-versions",
        &updated.version,
        "gt",
        &runtime.version,
    ]))?;
    let first = Packages::new(&desktop_dir, NAME, deb_version(&desktop_dir, NAME, cpu)?)?;
    let newer = build_info(&next)?;
    let last = format!("{}-1", newer.version);
    run(Command::new("dpkg").args(["--compare-versions", &last, "gt", &first.version]))?;

    let stage = work.join("stage");
    let out = work.join("upgrade");
    fs::create_dir(&out)?;
    run(Command::new("dpkg-deb")
        .arg("-x")
        .arg(&first.deb)
        .arg(&stage))?;
    system::check_tree(&stage, true, None)?;
    fs::remove_file(stage.join(COPYRIGHT))?;
    install(&next, &stage.join(BIN), 0o755)?;
    system::package(&stage, &out, None)?;
    let last = Packages::new(&out, NAME, last)?;
    fixtures(&work, [&runtime, &updated, &first, &last])?;
    for format in [Format::Deb, Format::Rpm] {
        Sandbox::new(&work, format)?.exercise(
            &work,
            [&runtime, &updated],
            [&first, &last],
            &newer,
        )?;
    }
    Ok(())
}

/// Exercise IPC-changing upgrades with the original DEB and RPM payloads.
pub(crate) fn paired(
    work: &Path,
    old: &crate::release_upgrade::Pair,
    new: &crate::release_upgrade::Pair,
) -> Result<()> {
    let packages = |pair: &crate::release_upgrade::Pair| -> Result<_> {
        Ok((
            Packages::new(&pair.core, CORE, format!("{}-1", pair.core_version))?,
            Packages::new(&pair.desktop, NAME, format!("{}-1", pair.desktop_version))?,
        ))
    };
    let (prior, previous) = packages(old)?;
    let (current, desktop) = packages(new)?;
    fixtures(work, [&prior, &previous, &current, &desktop])?;
    for format in [Format::Deb, Format::Rpm] {
        let fixture = match format {
            Format::Deb => work.join("host.deb"),
            Format::Rpm => work.join(format!("RPMS/{0}/fixture-host-1-1.{0}.rpm", arch()?)),
        };
        let setup = || -> Result<Sandbox> {
            let db = Sandbox::new(work, format)?;
            run(db.transaction(true).arg(&fixture))?;
            Ok(db)
        };
        // dpkg may leave a rejected package unpacked. Never reuse that root.
        for (core, app, required) in [
            (
                &prior,
                &desktop,
                format!(
                    "mcbtodo-workspace-ipc-{}-{}",
                    new.ipc,
                    new.contract.as_deref().context("missing contract")?
                ),
            ),
            (
                &current,
                &previous,
                format!("mcbtodo-workspace-ipc-{}", old.ipc),
            ),
        ] {
            let db = setup()?;
            run(db.transaction(true).arg(core.file(format)))?;
            db.reject(db.transaction(true).arg(app.file(format)), &required)?;
        }
        let db = setup()?;
        let root = db.root.path();
        let runtime = root.join(CORE_BIN);
        let gui = root.join(BIN);
        let install =
            |core: &Packages, app: &Packages, pair: &crate::release_upgrade::Pair| -> Result<()> {
                run(db
                    .transaction(true)
                    .arg(core.file(format))
                    .arg(app.file(format)))?;
                pair.installed(&runtime, &gui)?;
                crate::release_upgrade::service(&runtime)?;
                ensure!(
                    fs::read_to_string(root.join(SERVICE))?
                        .lines()
                        .any(|l| l == "ExecStart=/usr/bin/mcbtodo serve"),
                    "incorrect installed service"
                );
                Ok(())
            };
        install(&prior, &previous, old)?;
        let mut history = crate::release_upgrade::History::seed(root, &runtime)?;
        install(&current, &desktop, new)?;
        let info = system::verify_desktop(root, arch()?)?;
        history.migrate(&runtime)?;
        db.reject(db.transaction(false).arg(CORE), &info.core_dependency())?;
        run(db.transaction(false).arg(NAME))?;
        db.absent(&[BIN, ENTRY, ICON, REQUIRES])?;
        ensure!(
            sha256(&runtime)? == new.core_hash,
            "desktop removal changed the core"
        );
        run(db.transaction(false).arg(CORE))?;
        db.absent(&[CORE_BIN, SERVICE])?;
        history.unchanged()?;
        println!(
            "{format:?} rejected both mixed pairs and upgraded both published packages together"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixtures_only_satisfy_external_libraries_and_fonts() {
        assert_eq!(
            deb_provides("mcbtodo-workspace-ipc-5, libc6 (>= 2.43), fonts-noto-cjk, other")
                .collect::<Vec<_>>(),
            ["libc6 (= 100.0)", "fonts-noto-cjk (= 100.0)"]
        );
        assert_eq!(
            rpm_provides("mcbtodo-workspace-ipc-5\nrtld(GNU_HASH)\nfont(notosans)\nother")
                .collect::<Vec<_>>(),
            ["Provides: rtld(GNU_HASH)", "Provides: font(notosans)"]
        );
    }

    #[test]
    fn every_transaction_targets_a_private_root() -> Result<()> {
        let work = tempfile::tempdir()?;
        for format in [Format::Deb, Format::Rpm] {
            let sandbox = Sandbox::new(work.path(), format)?;
            let path = sandbox.root.path();
            assert!(path.starts_with(work.path()));
            for add in [true, false] {
                let cmd = sandbox.transaction(add);
                let args: Vec<_> = cmd.get_args().map(|s| s.to_str().unwrap()).collect();
                assert_eq!(cmd.get_current_dir(), Some(path));
                match format {
                    Format::Deb => assert_eq!(args[0], format!("--root={}", path.display())),
                    Format::Rpm => assert_eq!(&args[0..2], ["--root", path.to_str().unwrap()]),
                }
                assert!(
                    !args
                        .iter()
                        .any(|s| matches!(*s, "--nodeps" | "--force-depends"))
                );
            }
        }
        Ok(())
    }
}
