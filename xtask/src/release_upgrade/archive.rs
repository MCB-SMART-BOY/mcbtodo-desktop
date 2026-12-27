use super::{History, Pair};
use crate::run;
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn extract(archive: &Path, dir: &Path, members: &[String]) -> Result<()> {
    let tar = if cfg!(windows) {
        PathBuf::from(std::env::var_os("SystemRoot").context("missing SystemRoot")?)
            .join("System32/tar.exe")
    } else {
        PathBuf::from("/usr/bin/tar")
    };
    run(Command::new(tar)
        .env("COPYFILE_DISABLE", "1")
        .current_dir(dir)
        .arg("-xf")
        .arg(archive)
        .args(members))
}

fn install(pair: &Pair, root: &Path) -> Result<(PathBuf, PathBuf)> {
    fs::create_dir(root)?;
    #[cfg(target_os = "linux")]
    let (core, desktop) = {
        let service = "usr/lib/systemd/user/mcbtodo-daemon.service";
        extract(
            &pair.core,
            root,
            &["usr/bin/mcbtodo".into(), service.into()],
        )?;
        extract(&pair.desktop, root, &crate::FILES.map(String::from))?;
        ensure!(
            fs::read_to_string(root.join(service))?
                .lines()
                .any(|l| l == "ExecStart=/usr/bin/mcbtodo serve"),
            "unexpected service executable"
        );
        (
            root.join("usr/bin/mcbtodo"),
            root.join("usr/bin/mcbtodo-desktop"),
        )
    };
    #[cfg(not(target_os = "linux"))]
    let (core, desktop) = {
        use std::env::consts::{ARCH, EXE_SUFFIX, OS};
        let cli = format!("mcbtodo-cli-{OS}-{ARCH}");
        let app = format!("mcbtodo-desktop-{OS}-{ARCH}");
        let name = format!("mcbtodo{EXE_SUFFIX}");
        extract(&pair.core, root, &[format!("{cli}/{name}")])?;
        let mut files = vec![
            "README.md",
            "LICENSE",
            "third-party-notices.md",
            "requires.json",
        ];
        if cfg!(windows) {
            files.push("mcbtodo-desktop.exe");
        } else {
            files.extend([
                "mcbtodo-desktop.app/Contents/Info.plist",
                crate::portable::MAC_ICON,
                "mcbtodo-desktop.app/Contents/_CodeSignature/CodeResources",
                "mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop",
            ]);
        }
        let files: Vec<_> = files
            .into_iter()
            .map(|file| format!("{app}/{file}"))
            .collect();
        extract(&pair.desktop, root, &files)?;
        let installed = root.join(&app);
        let core = installed.join(&name);
        fs::rename(root.join(cli).join(&name), &core)?;
        let desktop = if cfg!(windows) {
            installed.join("mcbtodo-desktop.exe")
        } else {
            installed.join("mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop")
        };
        (core, desktop)
    };
    #[cfg(target_os = "linux")]
    let requirements = root.join(crate::system::REQUIRES);
    #[cfg(not(target_os = "linux"))]
    let requirements = core
        .parent()
        .context("missing app directory")?
        .join("requires.json");
    let mut expected = serde_json::json!({"workspace_ipc":pair.ipc});
    if let Some(contract) = &pair.contract {
        expected["workspace_contract"] = contract.clone().into();
    }
    ensure!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(requirements)?)? == expected,
        "archive requirements do not match the release"
    );
    pair.installed(&core, &desktop)?;
    #[cfg(target_os = "linux")]
    super::service(&core)?;
    #[cfg(target_os = "macos")]
    {
        let app = core
            .parent()
            .context("missing app directory")?
            .join("mcbtodo-desktop.app");
        run(Command::new("/usr/bin/codesign")
            .args(["--verify", "--strict"])
            .arg(&app))?;
        run(Command::new("/usr/bin/codesign")
            .args(["--display", "--verbose=4"])
            .arg(&app))?;
        // Gatekeeper may reject an ad-hoc distribution. Never change its policy.
        let assessment = Command::new("/usr/sbin/spctl")
            .args(["--assess", "--type", "execute", "--verbose=4"])
            .arg(&app)
            .status()?;
        println!("Gatekeeper assessment {assessment} (no notarization inferred)");
        super::runtime::reopen(&core, &desktop)?;
    }
    #[cfg(windows)]
    for file in [&core, &desktop] {
        super::signature(file)?;
    }
    Ok((core, desktop))
}

pub(super) fn exercise(work: &Path, old: &Pair, new: &Pair) -> Result<()> {
    let installed = work.join("应用程序 Release");
    let (writer, _) = install(old, &installed)?;
    let mut history = History::seed(work, &writer)?;
    fs::rename(&installed, work.join("previous installation"))?;
    let (core, desktop) = install(new, &installed)?;
    history.migrate(&core)?;
    new.installed(&core, &desktop)?;
    fs::remove_dir_all(&installed)?;
    ensure!(
        !installed.try_exists()?,
        "archive uninstall left files behind"
    );
    history.unchanged()
}
