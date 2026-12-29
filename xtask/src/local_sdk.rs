//! Developer builds only. Keep the registry pin and the release checks intact.
//! Only Cargo's private copy of the lockfile may change during resolution.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    fs,
    io::{BufRead, BufReader, Seek, Write},
    path::{Path, PathBuf},
    process::Command,
};

use crate::{BuildInfo, run, sdk};

fn copy_tree(from: &Path, to: &Path) -> Result<()> {
    let kind = from.symlink_metadata()?.file_type();
    if kind.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            if entry.file_name() != "target" {
                copy_tree(&entry.path(), &to.join(entry.file_name()))?;
            }
        }
    } else {
        ensure!(
            kind.is_file(),
            "expected a regular file: {}",
            from.display()
        );
        fs::copy(from, to)?;
    }
    Ok(())
}

fn stage(root: &Path, stage: &Path, client: &Path) -> Result<()> {
    for name in [
        "build.rs",
        "rust-toolchain.toml",
        "README.md",
        "CRATES.md",
        "THIRD-PARTY-NOTICES.md",
        "src",
        "tests",
        "assets",
        "distro",
        "vendor/mcbtodo-gpui-linux",
    ] {
        copy_tree(&root.join(name), &stage.join(name))
            .with_context(|| format!("copying {name} to the local SDK build"))?;
    }
    fs::write(stage.join("Cargo.lock"), fs::read(root.join("Cargo.lock"))?)?;
    let mut manifest = fs::File::create_new(stage.join("Cargo.toml"))?;
    manifest.write_all(&fs::read(root.join("Cargo.toml"))?)?;
    // Override only the SDK in this copy. The SDK's own workspace
    // already supplies its first-party path dependencies.
    writeln!(
        manifest,
        "\n[patch.crates-io.mcbtodo-client]\npath = {}",
        serde_json::to_string(client)?
    )?;
    Ok(())
}

/// All path overrides and Cargo updates are confined to this copy.
pub(super) struct Stage {
    project: tempfile::TempDir,
    pub(super) target: PathBuf,
    pub(super) expected: sdk::Expected,
    pub(super) client_id: String,
    history: bool,
}

impl Stage {
    pub(super) fn new(root: &Path, client: &Path) -> Result<Self> {
        let client = client
            .canonicalize()
            .with_context(|| format!("opening {}", client.display()))?;
        ensure!(
            client.join("Cargo.toml").is_file(),
            "expected the mcbtodo/crates/client directory"
        );
        let project = tempfile::Builder::new()
            .prefix("mcbtodo-desktop-")
            .tempdir()?;
        stage(root, project.path(), &client)?;
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target/local-sdk"), |path| root.join(path));
        let (expected, client_id, history) = sdk::resolve_local(project.path(), &client)?;
        crate::notices::check_dag(root, project.path())?;
        Ok(Self {
            project,
            target,
            expected,
            client_id,
            history,
        })
    }

    pub(super) fn cargo(&self, action: &str) -> Command {
        let mut command = Command::new("cargo");
        command
            .arg(action)
            .current_dir(self.project.path())
            .env("MCB_LOCAL_CHAT_API", if self.history { "1" } else { "" })
            .env("CARGO_TARGET_DIR", &self.target);
        if self.history {
            command.args(["--features", "local-conversations"]);
        }
        command
    }

    pub(super) fn build(&self, release: bool, test: bool) -> Result<(PathBuf, BuildInfo)> {
        let binary = compile(&mut self.cargo("build"), &self.client_id, release)?;
        let linked = sdk::check_local_binary(&self.expected, &binary)?;
        eprintln!(
            "SDK {} ({}) · workspace IPC {} · {}",
            linked.sdk, self.client_id, linked.workspace_ipc, linked.workspace_contract
        );
        if test {
            let mut tests = self.cargo("test");
            tests.arg("--locked");
            if release {
                tests.arg("--release");
            }
            run(&mut tests)?;
        }
        Ok((binary, linked))
    }
}

fn compile(cargo: &mut Command, client_id: &str, release: bool) -> Result<PathBuf> {
    let mut log = tempfile::tempfile()?;
    if release {
        cargo.arg("--release");
    }
    run(cargo
        .args([
            "--locked",
            "--bin",
            "mcbtodo-desktop",
            "--message-format=json-render-diagnostics",
        ])
        .stdout(log.try_clone()?))?;
    log.rewind()?;
    let mut compiled_sdk = false;
    let mut binary = None;
    for line in BufReader::new(log).lines() {
        let msg: Value = serde_json::from_str(&line?)?;
        if msg["reason"] != "compiler-artifact" {
            continue;
        }
        if msg["package_id"] == client_id && msg["target"]["name"] == "mcbtodo_client" {
            compiled_sdk = true;
        }
        if msg["target"]["name"] == "mcbtodo-desktop" && msg["executable"].is_string() {
            let features: Vec<String> = serde_json::from_value(msg["features"].clone())?;
            sdk::check_desktop_features(&features)?;
            binary = Some(serde_json::from_value::<PathBuf>(
                msg["executable"].clone(),
            )?);
        }
    }
    ensure!(compiled_sdk, "Cargo did not build the selected local SDK");
    binary.context("Cargo did not produce mcbtodo-desktop")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staging_keeps_the_renderer_and_changes_only_the_private_manifest() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let temp = tempfile::tempdir()?;
        let client = temp.path().join("test SDK").join("client");
        let manifest = fs::read(root.join("Cargo.toml"))?;
        let lock = fs::read(root.join("Cargo.lock"))?;
        stage(root, temp.path(), &client)?;
        assert_eq!(
            fs::read(temp.path().join("rust-toolchain.toml"))?,
            fs::read(root.join("rust-toolchain.toml"))?
        );
        let contents = fs::read_to_string(temp.path().join("Cargo.toml"))?;
        let data: Value = toml::from_str(&contents)?;
        let patches = &data["patch"]["crates-io"];
        assert_eq!(
            patches["mcbtodo-client"]["path"],
            serde_json::to_value(client)?
        );
        assert_eq!(
            data["target"]["cfg(target_os = \"linux\")"]["dependencies"]["mcbtodo-gpui-linux"]["path"],
            "vendor/mcbtodo-gpui-linux"
        );
        assert!(
            temp.path()
                .join("vendor/mcbtodo-gpui-linux/Cargo.toml")
                .is_file()
        );
        crate::notices::check(temp.path())?;
        assert_eq!(fs::read(root.join("Cargo.toml"))?, manifest);
        assert_eq!(fs::read(temp.path().join("Cargo.lock"))?, lock);
        assert_eq!(fs::read(root.join("Cargo.lock"))?, lock);
        Ok(())
    }
}
