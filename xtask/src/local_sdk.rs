//! Development uses one locked graph in the sibling checkouts. The SDK
//! argument asserts which source Cargo must resolve, never a path override.
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    io::{BufRead, BufReader, Seek},
    path::{Path, PathBuf},
    process::Command,
};

use crate::{BuildInfo, run, sdk};

pub(super) struct Stage {
    project: PathBuf,
    pub(super) target: PathBuf,
    pub(super) expected: sdk::Expected,
    pub(super) client_id: String,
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
        let target = std::env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target/local-sdk"), |path| root.join(path));
        let (expected, client_id) = sdk::resolve_local(root, &client)?;
        Ok(Self {
            project: root.to_owned(),
            target,
            expected,
            client_id,
        })
    }

    pub(super) fn cargo(&self) -> Command {
        let mut command = Command::new("cargo");
        command
            .current_dir(&self.project)
            .env("CARGO_TARGET_DIR", &self.target);
        command
    }

    pub(super) fn build(&self, release: bool, test: bool) -> Result<(PathBuf, BuildInfo)> {
        let binary = compile(&mut self.cargo(), &self.client_id, release)?;
        let linked = sdk::check_local_binary(&self.expected, &binary)?;
        eprintln!(
            "SDK {} ({}) · workspace IPC {} · {}",
            linked.sdk, self.client_id, linked.workspace_ipc, linked.workspace_contract
        );
        if test {
            let mut tests = self.cargo();
            tests.args(["test", "--locked"]);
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
        cargo.args(["build", "--release"]);
    } else {
        cargo.arg("build");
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
