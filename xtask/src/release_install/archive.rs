use super::{History, Pair};
#[cfg(target_os = "linux")]
use crate::run;
#[cfg(windows)]
use anyhow::Context;
use anyhow::{Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(target_os = "linux")]
fn extract(archive: &Path, dir: &Path, members: &[String]) -> Result<()> {
    run(std::process::Command::new("/usr/bin/tar")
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
        let command = root.join("cli");
        let installed = root.join("desktop");
        crate::windows::extract_msix(&pair.core, &command, &["mcbtodo.exe"])?;
        crate::windows::extract_msix(&pair.desktop, &installed, &crate::portable::WINDOWS_FILES)?;
        let core = installed.join("mcbtodo.exe");
        fs::rename(command.join("mcbtodo.exe"), &core)?;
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
