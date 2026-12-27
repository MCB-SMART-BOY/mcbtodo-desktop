//! Destructive MSI acceptance is limited to fresh GitHub-hosted Windows runners.
use crate::{build_info, output, root, run, sha256};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

fn required_dir(name: &str) -> Result<PathBuf> {
    let dir = PathBuf::from(env::var_os(name).with_context(|| format!("missing {name}"))?);
    ensure!(dir.is_absolute() && dir.is_dir(), "invalid {name}");
    Ok(dir)
}

fn absent(path: &Path) -> Result<()> {
    ensure!(!path.try_exists()?, "unexpected {}", path.display());
    Ok(())
}

fn same(installed: &Path, original: &Path) -> Result<()> {
    ensure!(
        sha256(installed)? == sha256(original)?,
        "installed file mismatch at {}",
        installed.display()
    );
    Ok(())
}

fn approved_host(arch: &str, host: &str, github: Option<&str>, runner: Option<&str>) -> bool {
    matches!(arch, "x86_64" | "aarch64")
        && arch == host
        && github == Some("true")
        && runner == Some("github-hosted")
}

pub fn verify(arch: &str) -> Result<()> {
    ensure!(
        cfg!(windows)
            && approved_host(
                arch,
                env::consts::ARCH,
                env::var("GITHUB_ACTIONS").ok().as_deref(),
                env::var("RUNNER_ENVIRONMENT").ok().as_deref()
            ),
        "MSI installation tests require a disposable native Windows GitHub-hosted runner"
    );
    crate::windows::native_cpu(arch)?;
    let programs = required_dir("ProgramFiles")?;
    let work = root().join("target").join("msi");
    let test = root().join("target").join("installed-test");
    let app = programs.join("mcbtodo Desktop");
    let runtime = programs.join("mcbtodo");
    let desktop = app.join("mcbtodo-desktop.exe");
    let private = app.join("mcbtodo.exe");
    let external = runtime.join("mcbtodo.exe");
    let original = work.join("core").join("mcbtodo.exe");
    let shortcut = required_dir("ProgramData")?
        .join("Microsoft")
        .join("Windows")
        .join("Start Menu")
        .join("Programs")
        .join("mcbtodo Desktop.lnk");
    let installer = |product: &str| {
        work.join("dist")
            .join(format!("mcbtodo-{product}-windows-{arch}.msi"))
    };
    let gui = installer("desktop");
    let core = installer("cli");
    for path in [&app, &runtime, &shortcut] {
        absent(path)?;
    }
    for path in [
        &gui,
        &core,
        &original,
        &test.join("tests/native_workspace.rs"),
    ] {
        ensure!(path.is_file(), "missing {}", path.display());
    }
    let record: Value = serde_json::from_slice(&fs::read(
        work.join(format!("provenance-desktop-windows-{arch}.json")),
    )?)?;
    let mut index = 0;
    let mut msi = |action: &str, file: &Path, features: &[&str]| -> Result<()> {
        index += 1;
        // Keep native Windows paths. msiexec does not accept verbatim UNC paths.
        let log = work.join(format!("install-{index}.log"));
        let status = Command::new("msiexec.exe")
            .arg(action)
            .arg(file)
            .args(["/qn", "/norestart"])
            .args(features)
            .arg("/L*v")
            .arg(&log)
            .status()?;
        ensure!(
            status.success(),
            "msiexec returned {status}, inspect {}",
            log.display()
        );
        Ok(())
    };
    let check_desktop = || -> Result<()> {
        same(&desktop, &work.join("desktop").join("mcbtodo-desktop.exe"))?;
        ensure!(shortcut.is_file(), "missing Start menu shortcut");
        let info = serde_json::to_value(build_info(&desktop)?)?;
        for key in ["version", "sdk", "workspace_ipc", "workspace_contract"] {
            ensure!(info[key] == record[key], "installed Desktop changed {key}");
        }
        Ok(())
    };
    let test_sdk = |dir: &Path| {
        run(Command::new("cargo")
            .current_dir(&test)
            .args([
                "test",
                "--locked",
                "--test",
                "native_workspace",
                "--",
                "--ignored",
                "--test-threads=1",
            ])
            .env_remove("MCB_SESSION")
            .env_remove("MCB_VAULT")
            .env("MCB_RUNTIME_DIR", dir)
            .env("MCB_TEST_DESKTOP_BINARY", &desktop))
    };
    let vault = work.join("日程 Demo");
    absent(&vault)?;
    let workspace = |exe: &Path, args: &[&str]| -> Result<Value> {
        let json = output(
            Command::new(exe)
                .env_remove("MCB_SESSION")
                .env_remove("MCB_VAULT")
                .arg("--vault")
                .arg(&vault)
                .arg("workspace")
                .args(args),
        )?;
        Ok(serde_json::from_str(&json)?)
    };
    msi("/i", &work.join("old-Desktop.msi"), &[])?;
    check_desktop()?;
    same(&private, &original)?;
    let before = workspace(&private, &["init", "MSI"])?;
    ensure!(before["root"].is_string(), "missing workspace root");
    msi("/i", &gui, &[])?;
    check_desktop()?;
    // Exercise file repair after verifying that the installed payload is ours.
    same(&private, &original)?;
    fs::remove_file(&private)?;
    msi("/fa", &gui, &[])?;
    same(&private, &original)?;
    test_sdk(&app)?;
    msi("/i", &work.join("old-Core.msi"), &[])?;
    msi("/i", &core, &[])?;
    same(&external, &original)?;
    msi("/i", &gui, &["REMOVE=Core"])?;
    absent(&private)?;
    check_desktop()?;
    test_sdk(&runtime)?;
    msi("/x", &gui, &[])?;
    absent(&desktop)?;
    absent(&shortcut)?;
    same(&external, &original)?;
    msi("/i", &gui, &["ADDLOCAL=Desktop"])?;
    check_desktop()?;
    absent(&private)?;
    msi("/i", &gui, &["ADDLOCAL=Core"])?;
    same(&private, &original)?;
    msi("/x", &core, &[])?;
    absent(&external)?;
    same(&private, &original)?;
    msi("/x", &gui, &[])?;
    for path in [&desktop, &private, &shortcut] {
        absent(path)?;
    }
    let after = workspace(&original, &["head"])?;
    for key in ["root", "epoch", "digest"] {
        ensure!(
            before[key].is_string() && before[key] == after[key],
            "installation changed workspace {key}"
        );
    }
    Ok(())
}

/// Re-run on a dedicated hosted machine after both repositories publish.
/// The normal pre-release MSI test still uses its local version fixture.
#[cfg(windows)]
pub(crate) fn paired(
    work: &Path,
    old: &crate::release_upgrade::Pair,
    new: &crate::release_upgrade::Pair,
) -> Result<()> {
    let arch = env::consts::ARCH;
    ensure!(
        approved_host(
            arch,
            arch,
            env::var("GITHUB_ACTIONS").ok().as_deref(),
            env::var("RUNNER_ENVIRONMENT").ok().as_deref()
        ),
        "requires a disposable GitHub-hosted Windows runner"
    );
    crate::windows::native_cpu(arch)?;
    let programs = required_dir("ProgramFiles")?;
    let app = programs.join("mcbtodo Desktop");
    let runtime = programs.join("mcbtodo");
    let desktop = app.join("mcbtodo-desktop.exe");
    let private = app.join("mcbtodo.exe");
    let external = runtime.join("mcbtodo.exe");
    let shortcut = required_dir("ProgramData")?
        .join("Microsoft/Windows/Start Menu/Programs/mcbtodo Desktop.lnk");
    let registered = |name: &str, version: &str| -> Result<()> {
        let value = output(
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-NonInteractive",
                    "-Command",
                    r#"$ErrorActionPreference = 'Stop'
Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\*' |
    Where-Object { $_.DisplayName -eq $env:MCB_TEST_NAME } |
    ForEach-Object { $_.DisplayVersion }"#,
                ])
                .env("MCB_TEST_NAME", name),
        )?;
        ensure!(
            value == version,
            "expected only {name} {version} in Add/Remove Programs, got {value}"
        );
        Ok(())
    };
    for path in [&app, &runtime, &shortcut] {
        absent(path)?;
    }
    for name in ["mcbtodo", "mcbtodo Desktop"] {
        registered(name, "")?;
    }
    for file in [&old.core, &old.desktop, &new.core, &new.desktop] {
        crate::release_upgrade::signature(file)?;
    }
    let log_dir = root().join("target/release-upgrade-msi");
    fs::create_dir_all(&log_dir)?;
    let mut index = 0;
    let mut install = |action: &str, file: &Path, features: &[&str]| -> Result<()> {
        index += 1;
        run(Command::new("msiexec.exe")
            .arg(action)
            .arg(file)
            .args(["/qn", "/norestart"])
            .args(features)
            .arg("/L*v")
            .arg(log_dir.join(format!("install-{index}.log"))))
    };
    let check = |pair: &crate::release_upgrade::Pair| -> Result<()> {
        registered("mcbtodo", &pair.core_version)?;
        registered("mcbtodo Desktop", &pair.desktop_version)?;
        ensure!(shortcut.is_file(), "missing Start menu shortcut");
        pair.installed(&private, &desktop)?;
        same(&external, &private)
    };
    install("/i", &old.core, &[])?;
    install("/i", &old.desktop, &[])?;
    check(old)?;
    let mut history = crate::release_upgrade::History::seed(work, &private)?;
    install("/i", &new.core, &[])?;
    old.installed(&private, &desktop)?;
    history.unchanged()?;
    install("/i", &new.desktop, &[])?;
    check(new)?;
    history.migrate(&private)?;
    fs::remove_file(&private)?;
    install("/fa", &new.desktop, &[])?;
    check(new)?;
    install("/i", &new.desktop, &["REMOVE=Core"])?;
    absent(&private)?;
    new.installed(&external, &desktop)?;
    history.unchanged()?;
    install("/i", &new.desktop, &["ADDLOCAL=Core"])?;
    check(new)?;
    install("/x", &new.core, &[])?;
    registered("mcbtodo", "")?;
    absent(&external)?;
    new.installed(&private, &desktop)?;
    install("/x", &new.desktop, &[])?;
    registered("mcbtodo Desktop", "")?;
    for path in [&private, &desktop, &shortcut] {
        absent(path)?;
    }
    history.unchanged()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_checks_are_exclusive_to_matching_disposable_runners() {
        assert!(approved_host(
            "aarch64",
            "aarch64",
            Some("true"),
            Some("github-hosted")
        ));
        assert!(!approved_host(
            "aarch64",
            "x86_64",
            Some("true"),
            Some("github-hosted")
        ));
        assert!(!approved_host(
            "x86_64",
            "x86_64",
            None,
            Some("github-hosted")
        ));
        assert!(!approved_host(
            "x86_64",
            "x86_64",
            Some("true"),
            Some("self-hosted")
        ));
    }
}
