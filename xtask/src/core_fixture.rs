//! Produce the CI core pin from a complete, trusted set of release artifacts.
//! Never guess a checksum or change a tracked file on partial input.
use crate::{BuildInfo, verified};
use anyhow::{Result, ensure};
use semver::Version;
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, path::Path};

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
    for (os, arch) in crate::TARGETS {
        let platform = format!("{os}-{arch}");
        let asset = crate::core_archive(os, arch);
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
    Ok(json!({"version":version, "sha256":hashes}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::save_digest;
    use std::fs;

    #[test]
    fn pin_requires_all_four_archives_and_one_verified_contract() -> Result<()> {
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
        for (os, arch) in crate::TARGETS {
            let platform = format!("{os}-{arch}");
            let asset = crate::core_archive(os, arch);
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
        let pin = generate(dir, "1.0.0", &commit, &desktop)?;
        assert_eq!(pin["sha256"].as_object().unwrap().len(), 4);
        assert!(
            pin["sha256"]
                .as_object()
                .unwrap()
                .keys()
                .all(|k| !k.contains("macos"))
        );
        assert!(generate(dir, "1.0.0", &"b".repeat(40), &desktop).is_err());
        desktop.workspace_contract = "another".into();
        assert!(generate(dir, "1.0.0", &commit, &desktop).is_err());
        desktop.workspace_contract = "test".into();
        let tests = dir.join("tests");
        fs::create_dir(&tests)?;
        let path = tests.join("core-release.json");
        fs::write(&path, pin.to_string())?;
        crate::CoreFixture::read(dir)?;
        for (os, arch) in crate::TARGETS {
            let name = crate::core_archive(os, arch);
            let mut missing = pin.clone();
            missing["sha256"].as_object_mut().unwrap().remove(&name);
            fs::write(&path, missing.to_string())?;
            assert!(crate::CoreFixture::read(dir).is_err());
            let saved = dir.join("held");
            fs::rename(dir.join(&name), &saved)?;
            assert!(generate(dir, "1.0.0", &commit, &desktop).is_err());
            fs::rename(saved, dir.join(&name))?;
        }
        for arch in ["aarch64", "x86_64"] {
            let mut extra = pin.clone();
            extra["sha256"][format!("mcbtodo-cli-macos-{arch}.tar.gz")] = json!("0".repeat(64));
            fs::write(&path, extra.to_string())?;
            assert!(crate::CoreFixture::read(dir).is_err());
        }
        let file = "mcbtodo-cli-windows-x86_64.zip";
        fs::write(dir.join(file), "changed after assembly")?;
        save_digest(dir, file)?;
        assert!(generate(dir, "1.0.0", &commit, &desktop).is_err());
        Ok(())
    }
}
