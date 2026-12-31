//! MSIX uses the same release inputs and compatibility checks as the portable
//! packages. Neither executable is recompiled, edited or fetched from PATH.
use super::{
    inputs::{self, Product},
    native_cpu,
};
use crate::{output, root, sha256};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::json;
use std::{collections::BTreeMap, fs, path::Path, process::Command};

const TEMPLATE: &str = include_str!("../../../distro/windows/msix/AppxManifest.xml.in");

// A fixed, nonzero packaging epoch. Stable x.y.z always compares as 1.x.y.z
// even for 0.x releases. Do not silently discard a prerelease or truncate fields.
fn identity_version(release: &str) -> Result<String> {
    let v = Version::parse(release)?;
    ensure!(
        v.pre.is_empty()
            && v.build.is_empty()
            && [v.major, v.minor, v.patch]
                .into_iter()
                .all(|n| u16::try_from(n).is_ok()),
        "version {v} cannot be represented in the MSIX identity"
    );
    Ok(format!("1.{v}"))
}

fn manifest(product: Product, version: &str, cpu: &str) -> Result<String> {
    ensure!(
        matches!(cpu, "x64" | "arm64"),
        "unsupported MSIX architecture"
    );
    let (identity, title, description, exe, list, subsystem) = match product {
        Product::Desktop => (
            "MCBSmartBoy.McbtodoDesktop",
            "mcbtodo Desktop",
            "mcbtodo Desktop with its workspace core",
            "mcbtodo-desktop.exe",
            "default",
            "windows",
        ),
        Product::Core => (
            "MCBSmartBoy.McbtodoCLI",
            "mcbtodo CLI",
            "mcbtodo command line and workspace core",
            "mcbtodo.exe",
            "none",
            "console",
        ),
    };
    Ok(TEMPLATE
        .replace(
            "@MULTI@",
            if product == Product::Core {
                r#" desktop4:SupportsMultipleInstances="true""#
            } else {
                ""
            },
        )
        .replace("@IDENTITY@", identity)
        .replace("@VERSION@", &identity_version(version)?)
        .replace("@CPU@", cpu)
        .replace("@TITLE@", title)
        .replace("@DESCRIPTION@", description)
        .replace("@EXE@", exe)
        .replace("@LIST@", list)
        .replace("@SUBSYSTEM@", subsystem))
}

fn payload(work: &Path, product: Product, dir: &Path) -> Result<BTreeMap<String, String>> {
    let mut hashes = BTreeMap::new();
    fs::create_dir(dir)?;
    fs::create_dir(dir.join("Assets"))?;
    let mut copy = |source: &Path, name: &str| -> Result<()> {
        let target = dir.join(name);
        ensure!(
            source.symlink_metadata()?.is_file() && !target.try_exists()?,
            "missing, linked or duplicate MSIX file {name}"
        );
        fs::copy(source, &target)?;
        let sum = sha256(source)?;
        ensure!(sha256(&target)? == sum, "copy mismatch for {name}");
        hashes.insert(name.into(), sum);
        Ok(())
    };
    if product == Product::Desktop {
        for name in [
            "mcbtodo-desktop.exe",
            "requires.json",
            "README.md",
            "LICENSE",
            "third-party-notices.md",
        ] {
            copy(&work.join("desktop").join(name), name)?;
        }
    }
    // The SDK probes its own executable's sibling. A separate CLI package is
    // intentionally optional and owns the only mcbtodo.exe execution alias.
    copy(&work.join("core/mcbtodo.exe"), "mcbtodo.exe")?;
    for name in ["LICENSE", "third-party-notices.md"] {
        let dst = if product == Product::Desktop {
            format!("core-{name}")
        } else {
            name.into()
        };
        copy(&work.join("core").join(name), &dst)?;
    }
    for (logo, data) in [
        (
            "Logo44.png",
            include_bytes!("../../../distro/windows/msix/Logo44.png").as_slice(),
        ),
        (
            "Logo150.png",
            include_bytes!("../../../distro/windows/msix/Logo150.png").as_slice(),
        ),
        (
            "StoreLogo.png",
            include_bytes!("../../../distro/windows/msix/StoreLogo.png").as_slice(),
        ),
    ] {
        let name = format!("Assets/{logo}");
        let path = dir.join(&name);
        fs::write(&path, data)?;
        hashes.insert(name, sha256(&path)?);
    }
    Ok(hashes)
}

pub fn prepare(
    arch: &str,
    desktop_tag: &str,
    core_tag: &str,
    desktop_run_id: Option<&str>,
) -> Result<()> {
    let cpu = native_cpu(arch)?;
    let run_id = desktop_run_id.filter(|s| !s.is_empty());
    inputs::validate(desktop_tag, core_tag, run_id)?;
    let root = root();
    let work = root.join("target/msix");
    fs::create_dir_all(root.join("target"))?;
    fs::create_dir(&work).context("expected a new target/msix directory")?;
    let desktop = Product::Desktop.fetch(&work, arch, desktop_tag, run_id)?;
    let core = Product::Core.fetch(&work, arch, core_tag, None)?;
    ensure!(
        desktop.info["workspace_ipc"] == core.info["workspace_ipc"]
            && desktop.info["workspace_contract"] == core.info["workspace_contract"],
        "incompatible MSIX workspace contracts"
    );
    let builder = output(
        Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", "HEAD"]),
    )?;
    let mut files = BTreeMap::new();
    let mut versions = BTreeMap::new();
    let stage = work.join("stage");
    fs::create_dir(&stage)?;
    for (kind, name, info) in [
        (Product::Desktop, "desktop", &desktop.info),
        (Product::Core, "cli", &core.info),
    ] {
        let version = info["version"].as_str().context("missing MSIX version")?;
        let dir = stage.join(name);
        let mut hashes = payload(&work, kind, &dir)?;
        let xml = dir.join("AppxManifest.xml");
        fs::write(&xml, manifest(kind, version, cpu)?)?;
        hashes.insert("AppxManifest.xml".into(), sha256(&xml)?);
        versions.insert(name, identity_version(version)?);
        files.insert(name, hashes);
    }
    let record = json!({
        "builder_commit":builder,"platform":format!("windows-{arch}"),
        "desktop":desktop.info,"core":core.info,"desktop_run_id":run_id.unwrap_or_default(),
        "desktop_provenance_sha256":desktop.record_hash,"core_provenance_sha256":core.record_hash,
        "versions":versions,"files":files
    });
    fs::write(
        stage.join("inputs.json"),
        serde_json::to_vec_pretty(&record)?,
    )?;
    println!("Verified MSIX inputs for {arch}: {desktop_tag}, {core_tag}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stable_versions_are_ordered_and_lossless() {
        assert_eq!(identity_version("0.17.0").unwrap(), "1.0.17.0");
        assert_eq!(identity_version("1.0.65535").unwrap(), "1.1.0.65535");
        for invalid in [
            "0.17",
            "0.17.0-pre",
            "0.17.0+build",
            "65536.0.0",
            "0.65536.0",
            "0.1.65536",
        ] {
            assert!(identity_version(invalid).is_err());
        }
    }

    #[test]
    fn only_cli_owns_the_console_alias() -> Result<()> {
        for cpu in ["arm64", "x64"] {
            let app = manifest(Product::Desktop, "0.17.0", cpu)?;
            let cli = manifest(Product::Core, "0.12.4", cpu)?;
            for xml in [&app, &cli] {
                assert!(xml.contains(&format!("ProcessorArchitecture=\"{cpu}\"")));
                assert!(!xml.contains('@'));
                assert_eq!(xml.matches("<uap5:ExecutionAlias ").count(), 1);
                assert_eq!(xml.matches("<rescap:Capability ").count(), 1);
            }
            assert!(
                app.contains("Alias=\"mcbtodo-desktop.exe\"")
                    && app.contains("AppListEntry=\"default\"")
            );
            assert!(cli.contains("Alias=\"mcbtodo.exe\"") && cli.contains("Subsystem=\"console\""));
            assert!(cli.contains("desktop4:SupportsMultipleInstances=\"true\""));
            assert!(!app.contains("SupportsMultipleInstances"));
        }
        assert!(manifest(Product::Core, "0.1.0", "x86").is_err());
        Ok(())
    }

    #[test]
    fn packages_include_their_own_notices_and_identical_engines() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let work = tmp.path();
        for group in ["desktop", "core"] {
            fs::create_dir(work.join(group))?;
            for file in [
                "mcbtodo-desktop.exe",
                "mcbtodo.exe",
                "README.md",
                "requires.json",
                "LICENSE",
                "third-party-notices.md",
                "private.pfx",
            ] {
                fs::write(work.join(group).join(file), group)?;
            }
        }
        let desk = payload(work, Product::Desktop, &work.join("app"))?;
        let cli = payload(work, Product::Core, &work.join("cli"))?;
        assert_eq!(desk["mcbtodo.exe"], cli["mcbtodo.exe"]);
        assert_ne!(desk["LICENSE"], desk["core-LICENSE"]);
        assert_eq!(desk["core-LICENSE"], cli["LICENSE"]);
        assert_eq!(
            desk["core-third-party-notices.md"],
            cli["third-party-notices.md"]
        );
        assert!(desk.contains_key("requires.json") && !cli.contains_key("mcbtodo-desktop.exe"));
        assert!(!desk.contains_key("private.pfx") && !cli.contains_key("private.pfx"));
        assert!(payload(work, Product::Desktop, &work.join("app")).is_err());
        Ok(())
    }
}
