//! Emit local WinGet manifests for verified standalone installers only.
use crate::{save_digest, sha256};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::Value;
use std::{fs, path::Path};

pub fn emit(dist: &Path) -> Result<()> {
    let mut count = 0;
    for entry in fs::read_dir(dist)? {
        let file = entry?;
        let name = file.file_name();
        let Some(arch) = name
            .to_str()
            .and_then(|name| name.strip_prefix("mcbtodo-cli-windows-"))
            .and_then(|name| name.strip_suffix(".msi"))
        else {
            continue;
        };
        let cpu = match arch {
            "aarch64" => "arm64",
            "x86_64" => "x64",
            _ => anyhow::bail!("unexpected Windows architecture {arch}"),
        };
        ensure!(file.file_type()?.is_file(), "expected a regular MSI");
        let record: Value = serde_json::from_slice(&fs::read(
            dist.join(format!("provenance-msi-windows-{arch}.json")),
        )?)?;
        let version = Version::parse(
            record["core"]["version"]
                .as_str()
                .context("missing core version")?,
        )?;
        let sha = sha256(&file.path())?;
        let asset = format!("mcbtodo-cli-windows-{arch}.msi");
        ensure!(
            version.pre.is_empty()
                && version.build.is_empty()
                && record["core"]["program"] == "mcbtodo"
                && record["platform"] == format!("windows-{arch}")
                && record["asset_sha256"][&asset]
                    .as_str()
                    .is_some_and(|s| s.eq_ignore_ascii_case(&sha)),
            "core MSI identity or checksum mismatch for {asset}"
        );
        let text = include_str!("../../distro/windows/winget.yaml.in")
            .replace("@VERSION@", &version.to_string())
            .replace("@CPU@", cpu)
            .replace("@ASSET@", &asset)
            .replace("@SHA256@", &sha.to_uppercase());
        let output = format!("mcbtodo-cli-windows-{arch}.winget.yaml");
        let path = dist.join(&output);
        fs::write(&path, text)?;
        save_digest(dist, &output)?;
        count += 1;
    }
    ensure!(count > 0, "missing standalone core MSI");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifest_requires_stable_version_matching_arch_and_exact_installer_bytes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        assert!(emit(root).is_err());
        let name = "mcbtodo-cli-windows-aarch64.msi";
        let asset = root.join(name);
        fs::write(&asset, "fixture")?;
        let hash = sha256(&asset)?;
        let write = |version: &str, platform: &str| {
            fs::write(
                root.join("provenance-msi-windows-aarch64.json"),
                serde_json::json!({
                    "platform":platform, "asset_sha256":{(name):hash},
                    "core":{"program":"mcbtodo","version":version}
                })
                .to_string(),
            )
        };
        write("0.11.0-rc.1", "windows-aarch64")?;
        assert!(emit(root).is_err());
        write("0.11.0", "windows-x86_64")?;
        assert!(emit(root).is_err());
        write("0.11.0", "windows-aarch64")?;
        emit(root)?;
        let manifest = root.join("mcbtodo-cli-windows-aarch64.winget.yaml");
        let yaml = fs::read_to_string(&manifest)?;
        assert!(yaml.contains("Architecture: arm64"));
        assert!(yaml.contains(&format!("v0.11.0/{name}")));
        assert!(yaml.contains(&hash.to_uppercase()));
        assert!(
            fs::read_to_string(manifest.with_extension("yaml.sha256"))?
                .starts_with(&sha256(&manifest)?)
        );
        fs::write(&asset, "changed")?;
        assert!(emit(root).is_err());
        Ok(())
    }
}
