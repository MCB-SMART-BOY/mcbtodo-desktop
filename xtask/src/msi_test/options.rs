//! Native acceptance of the MSI authoring. Called only inside the guarded
//! disposable Windows runner after the default installation has been removed.
use super::{absent, output, required_dir, run, same, sha256};
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

type Install<'a> = dyn FnMut(&str, &Path, &[&str]) -> Result<()> + 'a;

fn query(script: &str, arg: &Path) -> Result<String> {
    output(
        Command::new("pwsh")
            .args([
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                script,
            ])
            .env("MCB_INSTALL_TEST", arg),
    )
}

fn folder(id: &str) -> Result<PathBuf> {
    let path = PathBuf::from(query(
        "[Environment]::GetFolderPath($env:MCB_INSTALL_TEST)",
        Path::new(id),
    )?);
    ensure!(path.is_absolute() && path.is_dir(), "missing {id} folder");
    Ok(path)
}

fn shortcut(link: &Path, program: &Path) -> Result<()> {
    ensure!(link.is_file(), "missing shortcut {}", link.display());
    let target = query(
        "$ErrorActionPreference = 'Stop'; (New-Object -ComObject WScript.Shell).CreateShortcut($env:MCB_INSTALL_TEST).TargetPath",
        link,
    )?;
    same(Path::new(&target), program)
}

fn environment() -> Result<[String; 2]> {
    let get = |scope: &str| {
        query(
            "[Environment]::GetEnvironmentVariable('Path', $env:MCB_INSTALL_TEST)",
            Path::new(scope),
        )
    };
    Ok([get("Machine")?, get("User")?])
}

fn path_added(before: &[String; 2], scope: usize, dir: &Path) -> Result<()> {
    let after = environment()?;
    ensure!(before[1 - scope] == after[1 - scope], "other PATH changed");
    let (base, tail) = after[scope].rsplit_once(';').unwrap_or(("", &after[scope]));
    ensure!(
        base.trim_end_matches(';') == before[scope].trim_end_matches(';') && Path::new(tail) == dir,
        "expected a single appended PATH entry"
    );
    Ok(())
}

fn registered(name: &str) -> Result<String> {
    let id = query(
        r#"$ErrorActionPreference = 'Stop'
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' |
  Where-Object DisplayName -eq $env:MCB_INSTALL_TEST |
  ForEach-Object PSChildName"#,
        Path::new(name),
    )?;
    ensure!(
        id.starts_with('{') && id.ends_with('}') && id.len() == 38,
        "expected a single machine registration for {name}"
    );
    Ok(id)
}

// Actual original installers, including the old advertised shortcut. These
// hashes are independent of the sources and artifacts being built and tested.
fn legacy(work: &Path, arch: &str, gui: bool) -> Result<PathBuf> {
    let checksum = match (gui, arch) {
        (true, "x86_64") => "338c56ab1ae3c1bd9e08f7e2da098745e4b21ea379a1a507182f77dbe5fb258d",
        (true, "aarch64") => "87b3d5fe4393ebfe1e324ff9d6ea2ab2257cc522b201790fa4e7f5cff09e0d9e",
        (false, "x86_64") => "b60becf6414126035d5c352275c5121054158a6ef9d2cd9427925d6f71a1f408",
        (false, "aarch64") => "b0bddf58458cc222de6decfe7f8f872f771ced1aff42b21e893b39083d44cef2",
        _ => anyhow::bail!("unsupported Windows architecture"),
    };
    let (repo, tag, product) = if gui {
        ("mcbtodo-desktop", "v0.17.0", "desktop")
    } else {
        ("mcbtodo", "v0.12.4", "cli")
    };
    let file = format!("mcbtodo-{product}-windows-{arch}.msi");
    let url = format!("https://github.com/MCB-SMART-BOY/{repo}/releases/download/{tag}/{file}");
    let to = work.join(format!("previous-{file}"));
    absent(&to)?;
    run(Command::new("curl.exe")
        .args([
            "--disable",
            "-fsSL",
            "--retry",
            "3",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--output",
        ])
        .arg(&to)
        .arg(url))?;
    ensure!(sha256(&to)? == checksum, "legacy MSI checksum mismatch");
    Ok(to)
}

pub(super) fn exercise(
    work: &Path,
    arch: &str,
    gui: &Path,
    cli: &Path,
    msi: &mut Install<'_>,
) -> Result<()> {
    let old_gui = legacy(work, arch, true)?;
    let old_cli = legacy(work, arch, false)?;
    let default_app = required_dir("ProgramFiles")?.join("mcbtodo Desktop");
    let standalone = required_dir("ProgramFiles")?.join("mcbtodo");
    let original_gui = work.join("desktop/mcbtodo-desktop.exe");
    let original_core = work.join("core/mcbtodo.exe");
    let link = |id| folder(id).map(|dir| dir.join("mcbtodo Desktop.lnk"));
    let menu = link("CommonPrograms")?;
    let desk = link("CommonDesktopDirectory")?;
    let user_menu = link("Programs")?;
    let user_desk = link("DesktopDirectory")?;
    let before = environment()?;
    for path in [&menu, &desk, &user_menu, &user_desk] {
        absent(path)?;
    }
    // Upgrade the already published pair without adding a private core to a
    // desktop whose owner explicitly chose to use the standalone one.
    msi("/i", &old_cli, &[])?;
    msi("/i", &old_gui, &["ADDLOCAL=Desktop"])?;
    let old_ids = [registered("mcbtodo Desktop")?, registered("mcbtodo")?];
    msi("/i", cli, &[])?;
    msi("/i", gui, &[])?;
    ensure!(
        old_ids[0] != registered("mcbtodo Desktop")? && old_ids[1] != registered("mcbtodo")?,
        "previous product is still registered"
    );
    same(&default_app.join("mcbtodo-desktop.exe"), &original_gui)?;
    absent(&default_app.join("mcbtodo.exe"))?;
    same(&standalone.join("mcbtodo.exe"), &original_core)?;
    shortcut(&menu, &original_gui)?;
    absent(&desk)?;
    ensure!(environment()? == before, "default install modified PATH");
    msi("/x", gui, &[])?;
    msi("/x", cli, &[])?;
    println!(
        "MSI options: upgraded published machine pair, preserved external core, one product each"
    );

    // Use a private folder with spaces and non-ASCII characters. The older
    // fixture exercises migration of the location and optional shortcuts.
    let custom = required_dir("ProgramFiles")?.join("MCB 安装测试");
    let target = format!("INSTALLFOLDER={}", custom.display());
    let app = custom.join("mcbtodo-desktop.exe");
    let private = custom.join("mcbtodo.exe");
    absent(&custom)?;
    msi(
        "/i",
        &work.join("old-Desktop.msi"),
        &[&target, "ADDLOCAL=Desktop,Core,DesktopShortcut,AddToPath"],
    )?;
    msi("/i", gui, &[])?;
    same(&app, &original_gui)?;
    same(&private, &original_core)?;
    absent(&custom.join("README.md"))?;
    absent(&menu)?;
    shortcut(&desk, &app)?;
    path_added(&before, 0, &custom)?;
    fs::remove_file(&desk)?;
    msi("/fs", gui, &[])?;
    shortcut(&desk, &app)?;
    absent(&menu)?;
    msi("/i", gui, &["ADDLOCAL=StartMenu,Guide", "REMOVE=AddToPath"])?;
    same(&custom.join("README.md"), &work.join("desktop/README.md"))?;
    shortcut(&menu, &app)?;
    shortcut(&desk, &app)?;
    ensure!(environment()? == before, "maintenance did not restore PATH");
    msi("/i", gui, &["REMOVE=DesktopShortcut,StartMenu,Guide"])?;
    absent(&desk)?;
    absent(&menu)?;
    absent(&custom.join("README.md"))?;
    same(&app, &original_gui)?;
    msi("/x", gui, &[])?;
    absent(&app)?;
    absent(&private)?;
    println!(
        "MSI options: migrated custom folder, both shortcuts changed and repaired, guide, machine PATH"
    );

    let per_user = ["ALLUSERS=2", "MSIINSTALLPERUSER=1"];
    msi(
        "/i",
        gui,
        &[
            per_user[0],
            per_user[1],
            "ADDLOCAL=Desktop,StartMenu,DesktopShortcut",
        ],
    )?;
    let user_app = query(
        "(New-Object -ComObject WScript.Shell).CreateShortcut($env:MCB_INSTALL_TEST).TargetPath",
        &user_menu,
    )?;
    let user_app = Path::new(&user_app);
    ensure!(
        user_app.starts_with(required_dir("LOCALAPPDATA")?),
        "unexpected user default install location"
    );
    same(user_app, &original_gui)?;
    shortcut(&user_desk, user_app)?;
    absent(
        &user_app
            .parent()
            .context("user app directory")?
            .join("mcbtodo.exe"),
    )?;
    absent(&menu)?;
    absent(&desk)?;
    absent(&default_app.join("mcbtodo-desktop.exe"))?;
    let custom_user = required_dir("LOCALAPPDATA")?.join("MCB 命令行");
    absent(&custom_user)?;
    let user_target = format!("INSTALLFOLDER={}", custom_user.display());
    msi(
        "/i",
        cli,
        &[
            per_user[0],
            per_user[1],
            &user_target,
            "ADDLOCAL=Core,AddToPath",
        ],
    )?;
    same(&custom_user.join("mcbtodo.exe"), &original_core)?;
    path_added(&before, 1, &custom_user)?;
    msi("/x", cli, &per_user)?;
    msi("/x", gui, &per_user)?;
    for path in [
        &user_menu,
        &user_desk,
        user_app,
        &custom_user.join("mcbtodo.exe"),
    ] {
        absent(path)?;
    }
    ensure!(before == environment()?, "uninstall changed PATH");
    println!(
        "MSI options: user-only installation, personal shortcuts, custom CLI directory and user PATH restored"
    );
    Ok(())
}
