//! Each repository publishes its own MSI and metadata. A CLI installer
//! reported by a different Desktop build is not the published CLI installer.
use super::{Mode, Options};
use crate::{run, verified};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::Value;
use std::{
    env::consts::{ARCH, OS},
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const PREVIOUS: &str = include_str!("previous.json");

#[derive(Clone, Copy)]
struct Release<'a> {
    repo: &'static str,
    version: &'a str,
    commit: &'a str,
}

pub(crate) struct Pair {
    pub core: PathBuf,
    pub desktop: PathBuf,
    pub core_version: String,
    pub desktop_version: String,
    pub desktop_sdk: String,
    pub core_hash: String,
    pub desktop_hash: String,
    pub ipc: u64,
    pub contract: Option<String>,
}

pub(super) struct Releases<'a>([[Release<'a>; 2]; 2]);

impl<'a> Releases<'a> {
    pub fn new(options: &'a Options) -> Result<Self> {
        let old = [
            Release {
                repo: "mcbtodo",
                version: "0.10.1",
                commit: "4402ecca63098b315dfd9dc750eed7102b568181",
            },
            Release {
                repo: "mcbtodo-desktop",
                version: "0.11.4",
                commit: "b654bdd5031b73f6d95cd9e0b6f0d686531c98e3",
            },
        ];
        let next = [
            Release {
                version: &options.core_version,
                commit: &options.core_commit,
                ..old[0]
            },
            Release {
                version: &options.desktop_version,
                commit: &options.desktop_commit,
                ..old[1]
            },
        ];
        for (before, after) in old.iter().zip(next) {
            let v = Version::parse(after.version)?;
            ensure!(
                v.pre.is_empty() && v.build.is_empty() && v > Version::parse(before.version)?,
                "expected a newer stable {} version",
                after.repo
            );
            ensure!(
                after.commit.len() == 40
                    && after
                        .commit
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
                    && after.commit != before.commit,
                "expected a new, full lowercase release commit for {}",
                after.repo
            );
        }
        Ok(Self([old, next]))
    }

    pub fn fetch(&self, dir: &Path, mode: Mode) -> Result<[Pair; 2]> {
        let previous = pair(&self.0[0], &dir.join("old"), mode, true)?;
        let current = pair(&self.0[1], &dir.join("new"), mode, false)?;
        ensure!(
            previous.ipc == 9
                && current.ipc > previous.ipc
                && previous.core_hash != current.core_hash
                && previous.desktop_hash != current.desktop_hash,
            "expected distinct releases crossing the IPC 9 boundary"
        );
        #[cfg(windows)]
        if matches!(mode, Mode::Msi) && validate_winget(&current.core, ARCH == "aarch64")? {
            // Only the native pair is returned to msiexec. The other published
            // CLI installer is data for the manifest and provenance checks.
            let other = if ARCH == "aarch64" {
                "x86_64"
            } else {
                "aarch64"
            };
            let peer = self.0[1][0].download(&dir.join("winget"), Mode::Msi, false, other)?;
            ensure!(
                peer.ipc == current.ipc && peer.contract == current.contract,
                "different workspace contracts across Windows core installers"
            );
            validate_winget(&peer.path, false)?;
        }
        Ok([previous, current])
    }
}

struct Asset {
    sdk: Option<String>,
    path: PathBuf,
    hash: String,
    ipc: u64,
    contract: Option<String>,
}

fn pair(releases: &[Release<'_>; 2], dir: &Path, mode: Mode, old: bool) -> Result<Pair> {
    let [core, desktop] = releases;
    let cli = core.download(&dir.join("core"), mode, old, ARCH)?;
    let app = desktop.download(&dir.join("desktop"), mode, old, ARCH)?;
    ensure!(
        cli.ipc == app.ipc && cli.contract == app.contract,
        "mismatched release pair"
    );
    Ok(Pair {
        core: cli.path,
        desktop: app.path,
        core_version: core.version.into(),
        desktop_version: desktop.version.into(),
        desktop_sdk: app.sdk.context("missing Desktop SDK version")?,
        core_hash: cli.hash,
        desktop_hash: app.hash,
        ipc: cli.ipc,
        contract: cli.contract,
    })
}

fn prior_hash(name: &str, hash: &str) -> Result<()> {
    let pins: Value = serde_json::from_str(PREVIOUS)?;
    ensure!(pins[name] == hash, "unrecognized previous asset {name}");
    Ok(())
}

impl Release<'_> {
    fn file(&self, dir: &Path, name: &str) -> Result<String> {
        let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
        for suffix in ["", ".sha256"] {
            let file = format!("{name}{suffix}");
            let url = format!(
                "https://github.com/MCB-SMART-BOY/{}/releases/download/v{}/{file}",
                self.repo, self.version
            );
            run(Command::new(curl)
                .env_remove("GH_TOKEN")
                .env_remove("GITHUB_TOKEN")
                .args([
                    "-q",
                    "-fsSL",
                    "--retry",
                    "3",
                    "--proto",
                    "=https",
                    "--max-time",
                    "180",
                    &url,
                    "-o",
                ])
                .arg(dir.join(&file)))?;
        }
        let hash = verified(dir, name)?;
        println!("{} v{} {hash}  {name}", self.repo, self.version);
        Ok(hash)
    }

    fn record(&self, meta: &Value, platform: &str, old: bool) -> Result<()> {
        let version = if self.repo == "mcbtodo" {
            &meta["versions"]["mcbtodo"]
        } else {
            &meta["version"]
        };
        ensure!(
            meta["repository"] == format!("MCB-SMART-BOY/{}", self.repo)
                && meta["commit"] == self.commit
                && meta["tag"] == format!("v{}", self.version)
                && version == self.version
                && meta["platform"] == platform
                && meta["profile"] == "release",
            "wrong release identity or platform for {}",
            self.repo
        );
        if self.repo == "mcbtodo-desktop" {
            let sdk = meta["sdk"]
                .as_str()
                .context("missing Desktop SDK version")?;
            crate::check_versions(self.version, sdk)?;
            ensure!(
                !old || sdk == "0.11.1",
                "unexpected SDK in the IPC 9 Desktop release"
            );
        }
        ensure!(
            if old {
                meta["workspace_ipc"] == 9 && meta.get("workspace_contract").is_none()
            } else {
                meta["workspace_ipc"].as_u64().is_some_and(|ipc| ipc > 9)
                    && meta["workspace_contract"]
                        .as_str()
                        .is_some_and(|id| !id.trim().is_empty())
            },
            "wrong workspace contract"
        );
        Ok(())
    }

    fn download(&self, dir: &Path, mode: Mode, old: bool, arch: &str) -> Result<Asset> {
        fs::create_dir_all(dir)?;
        let core = self.repo == "mcbtodo";
        let platform = format!("{OS}-{arch}");
        let product = if core { "mcbtodo-cli" } else { self.repo };
        let prefix = if core { "" } else { "desktop-" };
        let record = format!("provenance-{prefix}{platform}.json");
        let record_hash = self.file(dir, &record)?;
        let meta: Value = serde_json::from_slice(&fs::read(dir.join(&record))?)?;
        self.record(&meta, &platform, old)?;
        let key = if core && cfg!(windows) {
            "mcbtodo.exe"
        } else {
            self.repo
        };
        let hash = meta["binary_sha256"][key]
            .as_str()
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .context("missing release binary digest")?
            .to_owned();
        let check = |name: &str, record: &Value| -> Result<PathBuf> {
            let digest = self.file(dir, name)?;
            ensure!(
                record["asset_sha256"][name] == digest,
                "release record does not match {name}"
            );
            if old {
                prior_hash(name, &digest)?;
            }
            Ok(dir.join(name))
        };
        let path = match mode {
            Mode::Archive => {
                let stem = if cfg!(target_os = "linux") {
                    self.repo
                } else {
                    product
                };
                let ext = if cfg!(windows) { "zip" } else { "tar.gz" };
                check(&format!("{stem}-{platform}.{ext}"), &meta)?
            }
            #[cfg(target_os = "linux")]
            Mode::Packages => {
                let record = if core {
                    let file = format!("provenance-core-packages-{platform}.json");
                    self.file(dir, &file)?;
                    let system: Value = serde_json::from_slice(&fs::read(dir.join(file))?)?;
                    ensure!(
                        system["inputs"]["mcbtodo"] == meta
                            && system["binary_sha256"]["mcbtodo"] == hash,
                        "system packages are from a different core release"
                    );
                    system
                } else {
                    meta.clone()
                };
                let cpu = crate::deb_arch(arch)?;
                check(
                    &format!("{}_{}-1_{cpu}.deb", self.repo, self.version),
                    &record,
                )?;
                check(
                    &format!("{}-{}-1.{arch}.rpm", self.repo, self.version),
                    &record,
                )?;
                dir.to_owned()
            }
            #[cfg(windows)]
            Mode::Msi => {
                let file = format!("provenance-msi-{platform}.json");
                self.file(dir, &file)?;
                let msi: Value = serde_json::from_slice(&fs::read(dir.join(file))?)?;
                let part = if core { "core" } else { "desktop" };
                ensure!(
                    msi["platform"] == platform
                        && msi[part]["version"] == self.version
                        && msi[part]["workspace_ipc"] == meta["workspace_ipc"]
                        && msi[part]["workspace_contract"] == meta["workspace_contract"]
                        && (core || msi[part]["sdk"] == meta["sdk"])
                        && msi[format!("{part}_provenance_sha256")] == record_hash,
                    "MSI record is not bound to this repository's release"
                );
                let name = format!("{product}-{platform}.msi");
                let installed = check(&name, &msi)?;
                if core && !old {
                    let manifest = format!("{product}-{platform}.winget.yaml");
                    self.file(dir, &manifest)?;
                    check_manifest(
                        &fs::read_to_string(dir.join(&manifest))?,
                        self.version,
                        arch,
                        &crate::sha256(&installed)?,
                    )?;
                }
                installed
            }
        };
        println!(
            "verified {} {} {platform} {record_hash}",
            self.repo, self.commit
        );
        Ok(Asset {
            sdk: meta["sdk"].as_str().map(str::to_owned),
            path,
            hash,
            ipc: meta["workspace_ipc"].as_u64().context("missing IPC")?,
            contract: meta["workspace_contract"].as_str().map(str::to_owned),
        })
    }
}

// Check the downloaded bytes and their sidecar before normalizing Windows
// line endings for comparison with the committed template.
#[cfg(any(windows, test))]
fn check_manifest(publication: &str, version: &str, arch: &str, hash: &str) -> Result<()> {
    let cpu = match arch {
        "aarch64" => "arm64",
        "x86_64" => "x64",
        _ => anyhow::bail!("unknown Windows architecture {arch}"),
    };
    let expected = include_str!("../../../distro/windows/winget.yaml.in")
        .replace("@VERSION@", version)
        .replace("@CPU@", cpu)
        .replace("@ASSET@", &format!("mcbtodo-cli-windows-{arch}.msi"))
        .replace("@SHA256@", &hash.to_uppercase());
    ensure!(
        publication.replace("\r\n", "\n") == expected.replace("\r\n", "\n"),
        "published WinGet manifest does not describe the published core MSI for {arch}"
    );
    Ok(())
}

// The x64 job must validate both manifests. Windows ARM runners may lack
// App Installer, but any error from an available validator is fatal.
#[cfg(windows)]
fn validate_winget(installer: &Path, allow_missing: bool) -> Result<bool> {
    let manifest = installer.with_extension("winget.yaml");
    println!("Validating WinGet manifest {}", manifest.display());
    match Command::new("winget.exe")
        .args(["validate", "--manifest"])
        .arg(&manifest)
        .status()
    {
        Ok(status) => {
            ensure!(
                status.success(),
                "WinGet validation failed for {}: {status}",
                manifest.display()
            );
            Ok(true)
        }
        Err(e) if allow_missing && e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!(
                "winget.exe absent on ARM64; verified native manifest contents, x64 job must validate both manifests"
            );
            Ok(false)
        }
        Err(e) => Err(e).context("winget.exe is required for dual-architecture validation"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn manifest_binds_cpu_url_version_and_installer_digest() -> Result<()> {
        let version = "0.11.0";
        let hash = "ab".repeat(32);
        for (arch, cpu, peer) in [("aarch64", "arm64", "x64"), ("x86_64", "x64", "arm64")] {
            let yaml = include_str!("../../../distro/windows/winget.yaml.in")
                .replace("@VERSION@", version)
                .replace("@CPU@", cpu)
                .replace("@ASSET@", &format!("mcbtodo-cli-windows-{arch}.msi"))
                .replace("@SHA256@", &hash.to_uppercase())
                .replace("\r\n", "\n");
            check_manifest(&yaml.replace('\n', "\r\n"), version, arch, &hash)?;
            for bad in [
                yaml.replace(cpu, peer),
                yaml.replace("github.com", "example.org"),
                yaml.replace(version, "0.10.1"),
                yaml.replace(&hash.to_uppercase(), &"0".repeat(64)),
            ] {
                assert!(check_manifest(&bad, version, arch, &hash).is_err());
            }
        }
        Ok(())
    }

    fn options() -> Options {
        Options {
            mode: Mode::Archive,
            core_commit: "a".repeat(40),
            desktop_commit: "b".repeat(40),
            core_version: "0.11.0".into(),
            desktop_version: "0.12.0".into(),
        }
    }

    #[test]
    fn refuses_unstable_versions_and_missing_tag_identities() {
        let mut input = options();
        for bad in ["0.10.1", "0.11.0-test", "0.11.0+local", "../v0.11.0"] {
            input.core_version = bad.into();
            assert!(Releases::new(&input).is_err());
        }
        input = options();
        for bad in ["", "abcdef", &"G".repeat(40)] {
            input.desktop_commit = bad.into();
            assert!(Releases::new(&input).is_err());
        }
    }

    #[test]
    fn historic_results_cannot_weaken_current_contract_checks() -> Result<()> {
        let input = options();
        let releases = Releases::new(&input)?;
        let [old, current] = releases.0;
        for pair in [old, current] {
            for (index, release) in pair.iter().enumerate() {
                let previous = release.version == old[index].version;
                let mut data = json!({"repository":format!("MCB-SMART-BOY/{}",release.repo),
                    "profile":"release","versions":{"mcbtodo":release.version},"version":release.version,
                    "workspace_ipc":9,"platform":"windows-aarch64","commit":release.commit,
                    "tag":format!("v{}",release.version)});
                if index == 1 {
                    data["sdk"] = json!(if previous { "0.11.1" } else { "0.12.0" });
                }
                if !previous {
                    assert!(release.record(&data, "windows-aarch64", false).is_err());
                    data["workspace_ipc"] = json!(12);
                    assert!(release.record(&data, "windows-aarch64", false).is_err());
                    data["workspace_contract"] = json!("test.v1");
                }
                release.record(&data, "windows-aarch64", previous)?;
                if index == 1 {
                    for bad_sdk in [Value::Null, json!("0.11.4"), json!("0.12.0-rc.1")] {
                        let mut wrong = data.clone();
                        wrong["sdk"] = bad_sdk;
                        assert!(release.record(&wrong, "windows-aarch64", previous).is_err());
                    }
                }
                for key in [
                    "commit",
                    "repository",
                    "platform",
                    "profile",
                    "tag",
                    "workspace_ipc",
                ] {
                    let mut wrong = data.clone();
                    wrong[key] = Value::Null;
                    assert!(release.record(&wrong, "windows-aarch64", previous).is_err());
                }
            }
        }
        Ok(())
    }

    #[test]
    fn previous_hashes_are_independent_and_reject_swaps() -> Result<()> {
        let previous: Value = serde_json::from_str(PREVIOUS)?;
        let pins = previous.as_object().unwrap();
        let mut seen = std::collections::BTreeSet::new();
        assert_eq!(pins.len(), 24);
        for (name, hash) in pins {
            let hash = hash.as_str().unwrap();
            assert!(
                hash.len() == 64
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                    && seen.insert(hash)
            );
            prior_hash(name, hash)?;
            assert!(prior_hash(name, &"0".repeat(64)).is_err());
        }
        assert!(
            prior_hash(
                "mcbtodo-cli-windows-aarch64.msi",
                previous["mcbtodo-desktop-windows-aarch64.msi"]
                    .as_str()
                    .unwrap()
            )
            .is_err()
        );
        assert!(prior_hash("unpublished", &"0".repeat(64)).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "downloads the previous native packages and checks their published records"]
    fn public_previous_inputs_match_the_reviewed_pair() -> Result<()> {
        let input = options();
        let releases = Releases::new(&input)?;
        let modes = [
            Mode::Archive,
            #[cfg(target_os = "linux")]
            Mode::Packages,
            #[cfg(windows)]
            Mode::Msi,
        ];
        for mode in modes {
            let dir = tempfile::tempdir()?;
            let old = pair(&releases.0[0], dir.path(), mode, true)?;
            assert_eq!(old.ipc, 9);
            assert_eq!(old.contract, None);
        }
        Ok(())
    }
}
