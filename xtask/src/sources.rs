//! A separate Cargo resolution for development with an unpublished SDK.
//! No local paths, unlocked dependencies or preview binaries in release inputs.
use crate::{build_info, check_core, run};
use anyhow::{Context, Result, ensure};
use std::{fs, os::unix::fs::symlink, path::Path, process::Command};

pub(super) fn paired(root: &Path, core: &Path, test: bool) -> Result<()> {
    let sdk = core
        .join("crates/client")
        .canonicalize()
        .context("expected an mcbtodo checkout")?;
    let original = fs::read_to_string(root.join("Cargo.toml"))?;
    let path = serde_json::to_string(sdk.to_str().context("SDK path must be UTF-8")?)?;
    ensure!(original.contains("[features]\n"), "missing feature table");
    let mut manifest = original.replacen(
        "[features]\n",
        "[features]\nvault-sources = [\"mcbtodo-client/vault-service\"]\n",
        1,
    );
    manifest.push_str(&format!(
        "\n[patch.crates-io]\nmcbtodo-client = {{ path = {path} }}\n"
    ));
    let temp = tempfile::tempdir()?;
    let project = temp.path();
    fs::write(project.join("Cargo.toml"), manifest)?;
    fs::copy(root.join("Cargo.lock"), project.join("Cargo.lock"))?;
    for entry in ["src", "assets", "tests", "README.md", "distro", "build.rs"] {
        symlink(root.join(entry), project.join(entry))?;
    }
    let target = std::env::var_os("MCB_SOURCES_TARGET_DIR")
        .map(std::path::absolute)
        .transpose()?
        .unwrap_or_else(|| root.join("target/sources"));
    let cargo = || {
        let mut command = Command::new(env!("CARGO"));
        command
            .current_dir(project)
            .env("CARGO_TARGET_DIR", &target);
        command
    };
    // Resolve only inside the private stage, then freeze it for the build.
    run(cargo()
        .args([
            "metadata",
            "--format-version",
            "1",
            "--features",
            "vault-sources",
        ])
        .stdout(std::process::Stdio::null()))?;
    run(cargo().args(["build", "--locked", "--features", "vault-sources"]))?;
    let bin = target.join("debug/mcbtodo-desktop");
    let metadata = build_info(&bin)?;
    ensure!(
        metadata.workspace_ipc == 11,
        "expected the paired IPC 11 SDK"
    );
    println!("{} {}", bin.display(), serde_json::to_string(&metadata)?);
    if test {
        run(cargo().args(["test", "--locked", "--features", "vault-sources"]))?;
        if let Some(runtime) = std::env::var_os("MCB_RUNTIME_DIR") {
            let runtime = Path::new(&runtime);
            ensure!(runtime.is_absolute(), "MCB_RUNTIME_DIR must be absolute");
            check_core(&runtime.join("mcbtodo"), metadata.workspace_ipc, None)?;
            let filter = if std::env::var_os("MCB_VAULT_TICKET").is_some() {
                "linked_source"
            } else {
                "linked_source_in_workspace"
            };
            run(cargo().args([
                "test",
                "--locked",
                "--features",
                "vault-sources",
                "--test",
                "gui",
                filter,
                "--",
                "--ignored",
                "--test-threads=1",
            ]))?;
        }
    }
    Ok(())
}
