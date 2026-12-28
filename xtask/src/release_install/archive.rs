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
    #[cfg(windows)]
    let (core, desktop) = {
        use std::env::consts::{ARCH, EXE_SUFFIX, OS};
        let cli = format!("mcbtodo-cli-{OS}-{ARCH}");
        let app = format!("mcbtodo-desktop-{OS}-{ARCH}");
        let name = format!("mcbtodo{EXE_SUFFIX}");
        extract(&pair.core, root, &[format!("{cli}/{name}")])?;
        let files: Vec<_> = crate::portable::WINDOWS_FILES
            .into_iter()
            .map(|file| format!("{app}/{file}"))
            .collect();
        extract(&pair.desktop, root, &files)?;
        let installed = root.join(&app);
        let core = installed.join(&name);
        fs::rename(root.join(cli).join(&name), &core)?;
        let desktop = installed.join(crate::portable::EXE);
        (core, desktop)
    };
    #[cfg(target_os = "linux")]
    let requirements = root.join(crate::system::REQUIRES);
    #[cfg(windows)]
    let requirements = core
        .parent()
        .context("missing app directory")?
        .join("requires.json");
    let expected = pair.info.requirements();
    ensure!(
        serde_json::from_slice::<serde_json::Value>(&fs::read(requirements)?)? == expected,
        "archive requirements do not match the release"
    );
    pair.installed(&core, &desktop)?;
    #[cfg(target_os = "linux")]
    super::service(&core)?;
    #[cfg(windows)]
    for file in [&core, &desktop] {
        super::signature(file)?;
    }
    Ok((core, desktop))
}

pub(super) fn exercise(work: &Path, pair: &Pair) -> Result<()> {
    let installed = work.join("应用程序 Release");
    let (writer, _) = install(pair, &installed)?;
    let history = History::seed(work, &writer)?;
    fs::remove_dir_all(&installed)?;
    ensure!(
        !installed.try_exists()?,
        "archive uninstall left files behind"
    );
    history.unchanged()
}
