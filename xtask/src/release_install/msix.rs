//! Verify the two public release pages before trusting a certificate on a
//! disposable Windows host. The trust anchor must not come from the download.
use anyhow::{Result, ensure};
use serde_json::Value;
use std::{collections::BTreeMap, fs, path::Path};

const PROOF: &str = "provenance-windows-msix.json";
const CERT: &str = "mcbtodo-windows-msix.cer";
const SUMS: &str = "SHA256SUMS-windows-msix";
// Pins both release records, the signer and all six installers in the
// reviewed package job. Update together with the release pair.
const APPROVED: &str = "f141d3b43fdd7888c858d481986a2684acc53bd3187c37d2f20dabf161cfd3d6";

fn packages(core: bool) -> [String; 3] {
    let product = if core { "cli" } else { "desktop" };
    [".msixbundle", "-aarch64.msix", "-x86_64.msix"]
        .map(|suffix| format!("mcbtodo-{product}-windows{suffix}"))
}

fn verify_files(dir: &Path, core: bool, approved: &str) -> Result<()> {
    let proof = dir.join(PROOF);
    ensure!(crate::sha256(&proof)? == approved, "unapproved MSIX build");
    let meta: Value = serde_json::from_slice(&fs::read(proof)?)?;
    let certificate = crate::sha256(&dir.join(CERT))?;
    ensure!(
        meta["signing"]["certificate_sha256"] == certificate,
        "MSIX certificate mismatch"
    );
    let mut files = BTreeMap::from([
        (PROOF.to_owned(), approved.to_owned()),
        (CERT.to_owned(), certificate),
    ]);
    for name in packages(core) {
        let hash = crate::sha256(&dir.join(&name))?;
        ensure!(
            meta["asset_sha256"][&name] == hash,
            "MSIX package mismatch: {name}"
        );
        files.insert(name, hash);
    }
    let expected = files
        .iter()
        .map(|(name, sha)| format!("{sha}  {name}\n"))
        .collect::<String>();
    ensure!(
        fs::read_to_string(dir.join(SUMS))?.replace("\r\n", "\n") == expected,
        "incorrect MSIX checksum list"
    );
    println!("Verified MSIX release files\n{expected}");
    Ok(())
}

pub(super) fn download(
    dir: &Path,
    core: bool,
    mut fetch: impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    for name in [PROOF, CERT, SUMS] {
        fetch(name)?;
    }
    for name in packages(core) {
        fetch(&name)?;
    }
    verify_files(dir, core, APPROVED)
}

fn check_pair(pair: &super::Pair, arch: &str, proof: &Value) -> Result<()> {
    let input = &proof["inputs"][arch];
    let core = pair.core.join(format!("provenance-windows-{arch}.json"));
    let desk = pair
        .desktop
        .join(format!("provenance-desktop-windows-{arch}.json"));
    let files = &input["files"];
    ensure!(
        input["platform"] == format!("windows-{arch}")
            && input["desktop_run_id"] == ""
            && input["core_provenance_sha256"] == crate::sha256(&core)?
            && input["desktop_provenance_sha256"] == crate::sha256(&desk)?
            && input["desktop"] == serde_json::to_value(&pair.info)?
            && input["core"]["version"] == pair.core_version
            && files["desktop"]["mcbtodo-desktop.exe"] == pair.desktop_hash
            && files["desktop"]["mcbtodo.exe"] == pair.core_hash
            && files["cli"]["mcbtodo.exe"] == pair.core_hash,
        "MSIX release inputs do not match the published pair"
    );
    Ok(())
}

#[cfg(windows)]
pub(super) fn paired(pair: &super::Pair) -> Result<()> {
    use anyhow::Context;
    use std::env::consts::ARCH;
    // Keep the external workspace out of per-package AppData virtualization.
    // Both package identities must see the same files, including after removal.
    let scratch = tempfile::Builder::new()
        .prefix("mcb-msix-")
        .tempdir_in(crate::root())?;
    let dir = scratch.path();
    let dist = dir.join("target/msix/dist");
    fs::create_dir_all(&dist)?;
    for (source, core) in [(&pair.core, true), (&pair.desktop, false)] {
        for name in packages(core) {
            fs::copy(source.join(&name), dist.join(&name))?;
        }
    }
    for name in [PROOF, CERT] {
        fs::copy(pair.desktop.join(name), dist.join(name))?;
    }
    let meta: Value = serde_json::from_slice(&fs::read(dist.join(PROOF))?)?;
    check_pair(pair, ARCH, &meta)?;
    let command = r#"$ErrorActionPreference = 'Stop'
& $env:MCB_MSIX_SCRIPT -BuildCommit $env:MCB_MSIX_COMMIT -BuildRun $env:MCB_MSIX_RUN"#;
    crate::run(
        super::powershell(command)?
            .current_dir(dir)
            .env("ARCH", ARCH)
            .env("CERT_SHA256", crate::sha256(&dist.join(CERT))?)
            .env("PROOF_SHA256", APPROVED)
            .env(
                "MCB_MSIX_COMMIT",
                meta["builder_commit"].as_str().context("missing builder")?,
            )
            .env(
                "MCB_MSIX_RUN",
                meta["run_id"].as_str().context("missing build run")?,
            )
            .env(
                "MCB_MSIX_SCRIPT",
                crate::root().join("distro/windows/msix/verify.ps1"),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reject_mismatched_build_certificate_or_package() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path();
        for core in [true, false] {
            let names = packages(core);
            fs::write(dir.join(CERT), b"certificate")?;
            let mut hashes = BTreeMap::new();
            for name in &names {
                fs::write(dir.join(name), name)?;
                hashes.insert(name.as_str(), crate::sha256(&dir.join(name))?);
            }
            let certificate = crate::sha256(&dir.join(CERT))?;
            let meta = json!({
                "signing": {"certificate_sha256": certificate},
                "asset_sha256": hashes,
            });
            fs::write(dir.join(PROOF), meta.to_string())?;
            let digest = crate::sha256(&dir.join(PROOF))?;
            hashes.insert(PROOF, digest.clone());
            hashes.insert(CERT, certificate);
            let table = hashes
                .iter()
                .map(|(n, d)| format!("{d}  {n}\r\n"))
                .collect::<String>();
            fs::write(dir.join(SUMS), &table)?;
            verify_files(dir, core, &digest)?;
            assert!(download(dir, core, |_| Ok(())).is_err());
            fs::write(dir.join(SUMS), "")?;
            assert!(verify_files(dir, core, &digest).is_err());
            fs::write(dir.join(SUMS), table)?;
            fs::write(dir.join(CERT), b"substitution")?;
            assert!(verify_files(dir, core, &digest).is_err());
            fs::write(dir.join(CERT), b"certificate")?;
            fs::write(dir.join(&names[0]), b"incorrect bundle")?;
            assert!(verify_files(dir, core, &digest).is_err());
        }
        Ok(())
    }

    #[test]
    fn private_and_standalone_cores_must_match_the_same_public_release() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let pair = super::super::Pair {
            core: temp.path().into(),
            desktop: temp.path().into(),
            core_version: "0.12.4".into(),
            core_hash: "engine".into(),
            desktop_hash: "desktop".into(),
            info: crate::BuildInfo {
                version: "0.17.0".into(),
                sdk: "0.17.0".into(),
                workspace_ipc: 13,
                workspace_contract: "v1".into(),
            },
        };
        let core = temp.path().join("provenance-windows-aarch64.json");
        let desk = temp.path().join("provenance-desktop-windows-aarch64.json");
        fs::write(&core, "core")?;
        fs::write(&desk, "desktop")?;
        let input = json!({
            "platform": "windows-aarch64",
            "desktop_run_id": "",
            "desktop": pair.info,
            "core": {"version": pair.core_version},
            "core_provenance_sha256": crate::sha256(&core)?,
            "desktop_provenance_sha256": crate::sha256(&desk)?,
            "files": {
                "desktop": {"mcbtodo-desktop.exe": "desktop", "mcbtodo.exe": "engine"},
                "cli": {"mcbtodo.exe": "engine"},
            },
        });
        let mut proof = json!({"inputs": {"aarch64": input}});
        check_pair(&pair, "aarch64", &proof)?;
        for key in ["cli", "desktop"] {
            proof["inputs"]["aarch64"]["files"][key]["mcbtodo.exe"] = json!("changed");
            assert!(check_pair(&pair, "aarch64", &proof).is_err());
            proof["inputs"]["aarch64"]["files"][key]["mcbtodo.exe"] = json!("engine");
        }
        fs::write(&desk, "another build")?;
        assert!(check_pair(&pair, "aarch64", &proof).is_err());
        Ok(())
    }
}
