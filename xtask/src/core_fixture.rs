//! Produce the CI core pin from a complete, trusted set of release artifacts.
//! Never guess a checksum or change a tracked file on partial input.
use crate::BuildInfo;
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
    let downloads = crate::release_files::Local::open(
        dir,
        "MCB-SMART-BOY/mcbtodo",
        &format!("v{version}"),
        commit,
    )?;
    let mut hashes = BTreeMap::new();
    for (os, arch) in crate::TARGETS {
        let platform = format!("{os}-{arch}");
        let msix = os == "windows" && downloads.indexed();
        let asset = if msix {
            format!("mcbtodo-cli-windows-{arch}.msix")
        } else {
            crate::core_archive(os, arch)
        };
        let record = format!("provenance-{platform}.json");
        let source = downloads.record(&record)?;
        let meta: Value = serde_json::from_str(&source)?;
        let digest = downloads.digest(&asset)?;
        if msix {
            let proof: Value =
                serde_json::from_str(&downloads.record("provenance-windows-msix.json")?)?;
            ensure!(
                proof["asset_sha256"][&asset] == digest
                    && proof["inputs"][arch]["core_provenance_sha256"]
                        == crate::digest(source.as_bytes())?,
                "MSIX and native build do not match"
            );
        } else {
            ensure!(
                meta["asset_sha256"][&asset] == digest,
                "unexpected input {asset}"
            );
        }
        ensure!(
            meta["repository"] == "MCB-SMART-BOY/mcbtodo"
                && meta["platform"] == platform
                && meta["tag"] == format!("v{version}")
                && meta["commit"] == commit
                && meta["profile"] == "release"
                && meta["versions"]["mcbtodo"] == version
                && meta["workspace_ipc"] == desktop.workspace_ipc
                && meta["workspace_contract"] == desktop.workspace_contract,
            "core release identity, checksum or Desktop contract mismatch for {asset}"
        );
        let pin = if os == "windows" {
            let binary = meta["binary_sha256"]["mcbtodo.exe"]
                .as_str()
                .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
                .ok_or_else(|| anyhow::anyhow!("missing executable hash"))?;
            let mut archive = zip::ZipArchive::new(File::open(dir.join(&asset))?)?;
            ensure!(
                !archive.has_duplicate_names(),
                "duplicate core archive member"
            );
            let name = if msix {
                "mcbtodo.exe".to_string()
            } else {
                format!("mcbtodo-cli-windows-{arch}/mcbtodo.exe")
            };
            let entry = archive.by_name(&name)?;
            ensure!(
                entry.is_file() && !entry.is_symlink() && crate::digest(entry)? == binary,
                "different Windows executable"
            );
            binary.to_string()
        } else {
            digest
        };
        hashes.insert(crate::CoreFixture::pin(os, arch), pin);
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
            if os == "windows" {
                use std::io::Write;
                let mut writer = zip::ZipWriter::new(File::create_new(dir.join(&asset))?);
                writer.start_file(
                    format!("mcbtodo-cli-windows-{arch}/mcbtodo.exe"),
                    zip::write::SimpleFileOptions::default(),
                )?;
                writer.write_all(platform.as_bytes())?;
                writer.finish()?;
            } else {
                fs::write(dir.join(&asset), &platform)?;
            }
            let digest = save_digest(dir, &asset)?;
            let meta = json!({
                "repository":"MCB-SMART-BOY/mcbtodo","commit":commit,"platform":platform,
                "tag":"v1.0.0","profile":"release","versions":{"mcbtodo":"1.0.0"},
                "binary_sha256":{"mcbtodo.exe":crate::digest(platform.as_bytes())?},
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
            missing["sha256"]
                .as_object_mut()
                .unwrap()
                .remove(&crate::CoreFixture::pin(os, arch));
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
