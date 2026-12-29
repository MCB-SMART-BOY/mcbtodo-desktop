//! Vault journeys use the same checked, isolated SDK build as local-sdk.
use crate::{check_core, local_sdk::Stage, run};
use anyhow::{Result, ensure};
use std::path::Path;

pub(super) fn paired(root: &Path, core: &Path, test: bool) -> Result<()> {
    let mut stage = Stage::new(root, &core.join("crates/client"))?;
    if let Some(target) = std::env::var_os("MCB_SOURCES_TARGET_DIR") {
        stage.target = root.join(target);
    } else if std::env::var_os("CARGO_TARGET_DIR").is_none() {
        stage.target = root.join("target/sources");
    }
    let (binary, info) = stage.build(false, test)?;
    println!("{} {}", binary.display(), serde_json::to_string(&info)?);
    if test && let Some(runtime) = std::env::var_os("MCB_RUNTIME_DIR") {
        crate::runner::check()?;
        let runtime = Path::new(&runtime);
        ensure!(runtime.is_absolute(), "MCB_RUNTIME_DIR must be absolute");
        check_core(
            &runtime.join("mcbtodo"),
            info.workspace_ipc,
            &info.workspace_contract,
            None,
        )?;
        let filter = if std::env::var_os("MCB_VAULT_TICKET").is_some() {
            "linked_source"
        } else {
            "linked_source_in_workspace"
        };
        run(stage
            .cargo("test")
            .env("MCB_TEST_DESKTOP_BINARY", &binary)
            .args([
                "--locked",
                "--test",
                "gui",
                filter,
                "--",
                "--ignored",
                "--test-threads=1",
            ]))?;
    }
    Ok(())
}
