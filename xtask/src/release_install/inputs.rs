//! Each repository publishes its own installers and metadata. A CLI installer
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
    pub info: crate::BuildInfo,
    pub core_hash: String,
    pub desktop_hash: String,
}

pub(super) struct Releases<'a>([Release<'a>; 2]);

impl<'a> Releases<'a> {
    pub fn new(options: &'a Options) -> Result<Self> {
        let releases = [
            Release {
                repo: "mcbtodo",
                version: &options.core_version,
                commit: &options.core_commit,
            },
            Release {
                repo: "mcbtodo-desktop",
                version: &options.desktop_version,
                commit: &options.desktop_commit,
            },
        ];
        for release in releases {
            let v = Version::parse(release.version)?;
            ensure!(
                v.pre.is_empty() && v.build.is_empty(),
                "expected stable {} version",
                release.repo
            );
            ensure!(
                release.commit.len() == 40
                    && release
                        .commit
                        .bytes()
                        .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                "expected full lowercase release commit for {}",
                release.repo
            );
        }
        Ok(Self(releases))
    }

    pub fn fetch(&self, dir: &Path, mode: Mode) -> Result<Pair> {
        let [core, desktop] = self.0;
        let cli = core.download(&dir.join("core"), mode, ARCH)?;
        let app = desktop.download(&dir.join("desktop"), mode, ARCH)?;
        ensure!(
            cli.ipc == app.ipc && cli.contract == app.contract,
            "mismatched release pair"
        );
        #[cfg(windows)]
        if matches!(mode, Mode::Msi) {
            // Only the Desktop installer bundles a second product. Check its
            // private core against the separately verified core release.
            let msi: Value = serde_json::from_slice(&fs::read(
                dir.join("desktop")
                    .join(format!("provenance-msi-windows-{ARCH}.json")),
            )?)?;
            let record = dir
                .join("core")
                .join(format!("provenance-windows-{ARCH}.json"));
            ensure!(
                msi["core_provenance_sha256"] == crate::sha256(&record)?
                    && msi["core"]["version"] == core.version
                    && msi["core"]["workspace_ipc"] == cli.ipc
                    && msi["core"]["workspace_contract"] == cli.contract,
                "Desktop MSI bundles a different core release"
            );
        }
        #[cfg(windows)]
        if matches!(mode, Mode::Msi) && validate_winget(&cli.path, ARCH == "aarch64")? {
            // Only the native pair is returned to msiexec. The other published
            // CLI installer is data for the manifest and provenance checks.
            let other = if ARCH == "aarch64" {
                "x86_64"
            } else {
                "aarch64"
            };
            let peer = core.download(&dir.join("winget"), Mode::Msi, other)?;
            ensure!(
                peer.ipc == cli.ipc && peer.contract == cli.contract,
                "different workspace contracts across Windows core installers"
            );
            validate_winget(&peer.path, false)?;
        }
        let info = crate::BuildInfo {
            version: desktop.version.into(),
            sdk: app.sdk.context("missing Desktop SDK version")?,
            workspace_ipc: app.ipc,
            workspace_contract: app.contract,
        };
        info.validate()?;
        Ok(Pair {
            core: cli.path,
            desktop: app.path,
            core_version: core.version.into(),
            info,
            core_hash: cli.hash,
            desktop_hash: app.hash,
        })
    }
}

struct Asset {
    sdk: Option<String>,
    path: PathBuf,
    hash: String,
    ipc: u16,
    contract: String,
}

impl Release<'_> {
    fn download_asset(&self, dir: &Path, file: &str) -> Result<()> {
        let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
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
            .arg(dir.join(file)))?;
        Ok(())
    }

    fn file(&self, dir: &Path, name: &str) -> Result<String> {
        for suffix in ["", ".sha256"] {
            self.download_asset(dir, &format!("{name}{suffix}"))?;
        }
        let hash = verified(dir, name)?;
        println!("{} v{} {hash}  {name}", self.repo, self.version);
        Ok(hash)
    }

    fn record(&self, meta: &Value, platform: &str) -> Result<()> {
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
        }
        ensure!(
            meta["workspace_ipc"]
                .as_u64()
                .is_some_and(|ipc| (1..=u16::MAX as u64).contains(&ipc))
                && meta["workspace_contract"]
                    .as_str()
                    .is_some_and(|id| !id.trim().is_empty()),
            "missing or invalid workspace contract"
        );
        Ok(())
    }

    fn download(&self, dir: &Path, mode: Mode, arch: &str) -> Result<Asset> {
        crate::check_target(OS, arch)?;
        fs::create_dir_all(dir)?;
        let core = self.repo == "mcbtodo";
        let platform = format!("{OS}-{arch}");
        #[cfg(windows)]
        let product = if core { "mcbtodo-cli" } else { self.repo };
        let prefix = if core { "" } else { "desktop-" };
        let record = format!("provenance-{prefix}{platform}.json");
        let record_hash = self.file(dir, &record)?;
        let meta: Value = serde_json::from_slice(&fs::read(dir.join(&record))?)?;
        self.record(&meta, &platform)?;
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
            Ok(dir.join(name))
        };
        let path = match mode {
            Mode::Archive => {
                let archive = if core {
                    crate::core_archive(OS, arch)
                } else {
                    format!("{}-{platform}.{}", self.repo, crate::extension(OS))
                };
                check(&archive, &meta)?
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
            Mode::Msix => {
                // Both repositories publish the same pinned build record.
                super::msix::download(dir, core, |name| self.download_asset(dir, name))?;
                dir.to_path_buf()
            }
            #[cfg(windows)]
            Mode::Msi => {
                let file = format!("provenance-msi-{platform}.json");
                self.file(dir, &file)?;
                let msi: Value = serde_json::from_slice(&fs::read(dir.join(file))?)?;
                let part = if core { "core" } else { "desktop" };
                ensure!(
                    msi["platform"] == platform
                        && msi["core"]["program"] == "mcbtodo"
                        && msi[part]["version"] == self.version
                        && msi[part]["workspace_ipc"] == meta["workspace_ipc"]
                        && msi[part]["workspace_contract"] == meta["workspace_contract"]
                        && (core || msi[part]["sdk"] == meta["sdk"])
                        && msi[format!("{part}_provenance_sha256")] == record_hash,
                    "MSI record is not bound to this repository's release"
                );
                let name = format!("{product}-{platform}.msi");
                let installed = check(&name, &msi)?;
                if core {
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
            ipc: meta["workspace_ipc"]
                .as_u64()
                .context("missing IPC")?
                .try_into()?,
            contract: meta["workspace_contract"]
                .as_str()
                .context("missing contract")?
                .to_owned(),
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
                yaml.replace(version, "1.2.3"),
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
        for bad in ["", "0.11.0-test", "0.11.0+local", "../v0.11.0"] {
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
    fn both_release_records_require_full_identity_and_contract() -> Result<()> {
        let input = options();
        for release in Releases::new(&input)?.0 {
            let platform = "windows-aarch64";
            let mut data = json!({"repository":format!("MCB-SMART-BOY/{}",release.repo),
                "profile":"release","versions":{"mcbtodo":release.version},"version":release.version,
                "workspace_ipc":12,"workspace_contract":"test.v1","platform":platform,"commit":release.commit,
                "tag":format!("v{}",release.version)});
            if release.repo == "mcbtodo-desktop" {
                for sdk in [Value::Null, json!("0.13.0"), json!("0.12.0-rc.1")] {
                    data["sdk"] = sdk;
                    assert!(release.record(&data, platform).is_err());
                }
                data["sdk"] = json!("0.12.0");
            }
            release.record(&data, platform)?;
            for key in [
                "commit",
                "repository",
                "platform",
                "profile",
                "tag",
                "workspace_ipc",
                "workspace_contract",
            ] {
                let mut wrong = data.clone();
                wrong[key] = Value::Null;
                assert!(release.record(&wrong, platform).is_err(), "{key}");
            }
            for bad in [0, 65536] {
                data["workspace_ipc"] = json!(bad);
                assert!(release.record(&data, platform).is_err());
            }
        }
        Ok(())
    }
}
