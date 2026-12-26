//! Produce the CI core pin from a complete, trusted set of release artifacts.
//! Never guess a checksum or change a tracked file on partial input.
use crate::{BuildInfo, verified};
use anyhow::{Result, ensure};
use semver::Version;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, path::Path};

const ASSETS: [(&str, &str, &str); 3] = [
    ("linux", "mcbtodo", "tar.gz"),
    ("macos", "mcbtodo-cli", "tar.gz"),
    ("windows", "mcbtodo-cli", "zip"),
];

pub fn generate(dir: &Path, version: &str, commit: &str, desktop: &BuildInfo) -> Result<Value> {
    let v = Version::parse(version)?;
    ensure!(
        v.pre.is_empty() && v.build.is_empty(),
        "expected a stable core version"
    );
    ensure!(
        commit.len() == 40
            && commit
                .bytes()
                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
        "expected the complete core release commit"
    );
    let mut hashes = BTreeMap::new();
    for (os, name, extension) in ASSETS {
        for arch in ["aarch64", "x86_64"] {
            let platform = format!("{os}-{arch}");
            let asset = format!("{name}-{platform}.{extension}");
            let record = format!("provenance-{platform}.json");
            verified(dir, &record)?;
            let meta: Value = serde_json::from_reader(File::open(dir.join(&record))?)?;
            let digest = verified(dir, &asset)?;
            ensure!(
                meta["repository"] == "MCB-SMART-BOY/mcbtodo"
                    && meta["platform"] == platform
                    && meta["tag"] == format!("v{version}")
                    && meta["commit"] == commit
                    && meta["profile"] == "release"
                    && meta["versions"]["mcbtodo"] == version
                    && meta["asset_sha256"][&asset] == digest
                    && meta["workspace_ipc"] == desktop.workspace_ipc
                    && meta["workspace_contract"] == desktop.workspace_contract,
                "core release identity, checksum or Desktop contract mismatch for {asset}"
            );
            hashes.insert(asset, digest);
        }
    }
    Ok(json!({"version":version, "sha256":hashes}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save_digest;
    use std::fs;

    #[test]
    fn pin_requires_all_six_archives_and_one_verified_contract() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let dir = tmp.path();
        let commit = "a".repeat(40);
        let mut desktop = BuildInfo {
            version: "1.0.0".into(),
            sdk: "1.0.0".into(),
            workspace_ipc: 12,
            workspace_contract: "test".into(),
        };
        assert!(generate(dir, "1.0.0", &commit, &desktop).is_err());
        for (os, name, extension) in ASSETS {
            for arch in ["aarch64", "x86_64"] {
                let platform = format!("{os}-{arch}");
                let asset = format!("{name}-{platform}.{extension}");
                let record = format!("provenance-{platform}.json");
                fs::write(dir.join(&asset), &platform)?;
                let digest = save_digest(dir, &asset)?;
                let meta = json!({
                    "repository":"MCB-SMART-BOY/mcbtodo","commit":commit,"platform":platform,
                    "tag":"v1.0.0","profile":"release","versions":{"mcbtodo":"1.0.0"},
                    "asset_sha256":{(asset):digest},"workspace_ipc":12,"workspace_contract":"test"
                });
                fs::write(dir.join(&record), meta.to_string())?;
                save_digest(dir, &record)?;
            }
        }
        let pin = generate(dir, "1.0.0", &commit, &desktop)?;
        assert_eq!(pin["sha256"].as_object().unwrap().len(), 6);
        assert!(generate(dir, "1.0.0", &"b".repeat(40), &desktop).is_err());
        desktop.workspace_contract = "another".into();
        assert!(generate(dir, "1.0.0", &commit, &desktop).is_err());
        desktop.workspace_contract = "test".into();
        let file = "mcbtodo-cli-windows-x86_64.zip";
        fs::write(dir.join(file), "changed after assembly")?;
        save_digest(dir, file)?;
        assert!(generate(dir, "1.0.0", &commit, &desktop).is_err());
        Ok(())
    }
}
