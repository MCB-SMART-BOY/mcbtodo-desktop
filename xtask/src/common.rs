#[cfg(target_os = "linux")]
use anyhow::bail;
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
#[cfg(target_os = "linux")]
use std::{fs::Permissions, os::unix::fs::PermissionsExt};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};

#[cfg(target_os = "linux")]
pub const FILES: [&str; 7] = [
    "usr/bin/mcbtodo-desktop",
    "usr/share/applications/mcbtodo.desktop",
    "usr/share/icons/hicolor/scalable/apps/mcbtodo.svg",
    "usr/share/doc/mcbtodo-desktop/README.md",
    "usr/share/doc/mcbtodo-desktop/requires.json",
    "usr/share/licenses/mcbtodo-desktop/LICENSE",
    "usr/share/licenses/mcbtodo-desktop/third-party-notices.md",
];

// Shared by packing, publication and the release-install downloader.
pub const TARGETS: [(&str, &str); 4] = [
    ("linux", "x86_64"),
    ("linux", "aarch64"),
    ("windows", "x86_64"),
    ("windows", "aarch64"),
];

pub fn check_target(os: &str, arch: &str) -> Result<()> {
    ensure!(
        TARGETS.contains(&(os, arch)),
        "unsupported native platform {os}-{arch}"
    );
    Ok(())
}

pub fn extension(os: &str) -> &'static str {
    if os == "windows" { "zip" } else { "tar.gz" }
}

pub fn core_archive(os: &str, arch: &str) -> String {
    let cli = if os == "linux" {
        "mcbtodo"
    } else {
        "mcbtodo-cli"
    };
    format!("{cli}-{os}-{arch}.{}", extension(os))
}

pub fn root() -> PathBuf {
    // The alias is run in the desktop checkout. Do not bake the builder's path into the tool.
    std::env::current_dir().expect("cannot resolve the current directory")
}

pub fn run(cmd: &mut Command) -> Result<()> {
    let status = cmd.status().with_context(|| format!("launching {cmd:?}"))?;
    ensure!(status.success(), "{cmd:?} exited with {status}");
    Ok(())
}

pub fn output(cmd: &mut Command) -> Result<String> {
    let out = cmd.output().with_context(|| format!("launching {cmd:?}"))?;
    ensure!(
        out.status.success(),
        "{cmd:?} exited with {}: {}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    Ok(String::from_utf8(out.stdout)?.trim_end().to_owned())
}

#[derive(Debug, Clone, Serialize, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BuildInfo {
    pub version: String,
    pub sdk: String,
    pub workspace_ipc: u16,
    pub workspace_contract: String,
}

impl BuildInfo {
    pub fn requirements(&self) -> serde_json::Value {
        serde_json::json!({"workspace_ipc":self.workspace_ipc, "workspace_contract":self.workspace_contract})
    }

    #[cfg(target_os = "linux")]
    pub fn core_dependency(&self) -> String {
        format!(
            "mcbtodo-workspace-ipc-{}-{}",
            self.workspace_ipc, self.workspace_contract
        )
    }

    pub fn validate(&self) -> Result<()> {
        check_versions(&self.version, &self.sdk)?;
        self.validate_runtime()
    }

    pub fn validate_runtime(&self) -> Result<()> {
        // The SDK identity is also a component of the Arch/DEB/RPM dependency name.
        ensure!(
            !self.workspace_contract.is_empty()
                && self
                    .workspace_contract
                    .bytes()
                    .all(|c| c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, b'.' | b'-')),
            "missing or invalid workspace contract"
        );
        ensure!(self.workspace_ipc != 0, "invalid workspace IPC version");
        Ok(())
    }
}

pub fn check_versions(desktop: &str, sdk: &str) -> Result<()> {
    let desktop = Version::parse(desktop)?;
    let sdk = Version::parse(sdk)?;
    for v in [&desktop, &sdk] {
        ensure!(
            v.pre.is_empty() && v.build.is_empty(),
            "expected a stable release, got {v}"
        );
    }
    ensure!(
        (desktop.major, desktop.minor) == (sdk.major, sdk.minor),
        "Desktop and SDK must share major and minor versions"
    );
    Ok(())
}

// The tested core also supplies the version for download links. Its pin never
// enters the Desktop manifest, package dependencies or the linked SDK.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(any(test, target_os = "linux", windows))]
pub struct CoreFixture {
    pub version: String,
    sha256: std::collections::BTreeMap<String, String>,
}

#[cfg(any(test, target_os = "linux", windows))]
impl CoreFixture {
    pub fn pin(os: &str, arch: &str) -> String {
        if os == "windows" {
            format!("mcbtodo-cli-windows-{arch}.exe")
        } else {
            core_archive(os, arch)
        }
    }

    pub fn read(root: &Path) -> Result<Self> {
        let fixture: Self =
            serde_json::from_reader(File::open(root.join("tests/core-release.json"))?)?;
        Version::parse(&fixture.version)?;
        ensure!(
            fixture.sha256.len() == TARGETS.len()
                && TARGETS
                    .iter()
                    .all(|&(os, arch)| fixture.sha256.contains_key(&Self::pin(os, arch))),
            "core fixture must cover exactly the supported targets"
        );
        Ok(fixture)
    }

    #[cfg(windows)]
    pub fn windows_runtime(&self, stage: &Path, arch: &str) -> Result<PathBuf> {
        let files = crate::release_files::Download::open(
            "MCB-SMART-BOY/mcbtodo",
            &format!("v{}", self.version),
            None,
        )?;
        let stem = format!("mcbtodo-cli-windows-{arch}");
        let runtime = stage.join(&stem);
        if files.indexed() {
            let input = format!("{stem}.msix");
            files.verified(stage, &input)?;
            crate::windows::extract_msix(&stage.join(input), &runtime, &["mcbtodo.exe"])?;
        } else {
            let input = format!("{stem}.zip");
            files.verified(stage, &input)?;
            crate::windows::extract_staged(stage, &stem, &runtime, &["mcbtodo.exe"])?;
        }
        ensure!(
            sha256(&runtime.join("mcbtodo.exe"))? == self.sha256[&Self::pin("windows", arch)],
            "unexpected Windows core executable"
        );
        Ok(runtime)
    }

    #[cfg(target_os = "linux")]
    pub fn fetch(&self, dir: &Path, name: &str, local: Option<&Path>) -> Result<PathBuf> {
        let path = dir.join(name);
        let digest = self
            .sha256
            .get(name)
            .context("missing core fixture checksum")?;
        if let Some(input) = local {
            std::fs::copy(input, &path)?;
        } else {
            let curl = if cfg!(windows) { "curl.exe" } else { "curl" };
            let url = format!(
                "https://github.com/MCB-SMART-BOY/mcbtodo/releases/download/v{}/{name}",
                self.version
            );
            run(Command::new(curl)
                .args([
                    "-q", "-fsSL", "--retry", "3", "--proto", "=https", &url, "-o",
                ])
                .arg(&path))?;
        }
        ensure!(
            &sha256(&path)? == digest,
            "unexpected core checksum for {name}"
        );
        Ok(path)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg(any(test, target_os = "linux", windows))]
struct CoreBuild {
    program: String,
    version: String,
    workspace_ipc: u16,
    workspace_contract: String,
}

#[cfg(any(test, target_os = "linux", windows))]
impl CoreBuild {
    fn check(&self, ipc: u16, contract: &str, fixture: Option<&str>) -> Result<()> {
        ensure!(self.program == "mcbtodo", "wrong core program");
        ensure!(
            !self.version.trim().is_empty(),
            "missing core build version"
        );
        ensure!(
            ipc != 0 && self.workspace_ipc == ipc,
            "expected workspace IPC {ipc}, found {}",
            self.workspace_ipc
        );
        ensure!(
            !contract.trim().is_empty() && self.workspace_contract == contract,
            "incompatible workspace contract, expected {contract:?}, found {:?}",
            self.workspace_contract
        );
        ensure!(
            fixture.is_none_or(|v| v == self.version),
            "core version does not match fixture"
        );
        Ok(())
    }
}

#[cfg(any(target_os = "linux", windows))]
pub fn check_core(binary: &Path, ipc: u16, contract: &str, fixture: Option<&str>) -> Result<()> {
    let info: CoreBuild = serde_json::from_str(&probe(binary, "--build-info")?)?;
    info.check(ipc, contract, fixture)
}

// Probes run before the package tests have an installed root. Give them a private
// working directory and no inherited vault, session or desktop configuration.
pub fn probe(binary: &Path, flag: &str) -> Result<String> {
    let home = tempfile::tempdir()?;
    let mut cmd = Command::new(binary.canonicalize()?);
    cmd.current_dir(home.path())
        .env_clear()
        .env("HOME", home.path());
    #[cfg(unix)]
    cmd.env("XDG_RUNTIME_DIR", home.path())
        .env("PATH", "/usr/bin:/bin");
    #[cfg(windows)]
    {
        cmd.env("USERPROFILE", home.path());
        if let Some(system) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", system);
        }
    }
    output(cmd.arg(flag))
}

pub fn build_info(binary: &Path) -> Result<BuildInfo> {
    let info: BuildInfo = serde_json::from_str(&probe(binary, "--build-info")?)?;
    info.validate()?;
    Ok(info)
}

#[cfg(target_os = "linux")]
pub fn arch() -> Result<&'static str> {
    let cpu = std::env::consts::ARCH;
    ensure!(
        cfg!(target_os = "linux") && matches!(cpu, "aarch64" | "x86_64"),
        "expected Linux aarch64 or x86_64"
    );
    Ok(cpu)
}

#[cfg(target_os = "linux")]
pub fn deb_arch(arch: &str) -> Result<&'static str> {
    match arch {
        "aarch64" => Ok("arm64"),
        "x86_64" => Ok("amd64"),
        _ => bail!("unsupported architecture {arch}"),
    }
}

#[cfg(target_os = "linux")]
pub fn verify_elf(path: &Path, arch: &str) -> Result<()> {
    let mut bytes = [0; 64];
    let mut file = File::open(path)?;
    file.read_exact(&mut bytes)
        .context("truncated ELF64 header")?;
    let machine = match arch {
        "aarch64" => 183,
        "x86_64" => 62,
        _ => bail!("unexpected ELF target {arch}"),
    };
    // An ELF64 executable or PIE must also contain its program header table.
    // Check its bounds without running a binary built for a different host.
    let offset = u64::from_le_bytes(bytes[32..40].try_into()?);
    let count = u64::from(u16::from_le_bytes([bytes[56], bytes[57]]));
    let len = file.metadata()?.len();
    ensure!(
        &bytes[..7] == b"\x7fELF\x02\x01\x01"
            && matches!(u16::from_le_bytes([bytes[16], bytes[17]]), 2 | 3)
            && u16::from_le_bytes([bytes[18], bytes[19]]) == machine
            && bytes[20..24] == 1_u32.to_le_bytes()
            && bytes[52..54] == 64_u16.to_le_bytes()
            && bytes[54..56] == 56_u16.to_le_bytes()
            && offset >= 64
            && count > 0
            && offset.checked_add(count * 56).is_some_and(|end| end <= len),
        "expected a {arch} executable at {}",
        path.display()
    );
    Ok(())
}

pub fn verified(dir: &Path, name: &str) -> Result<String> {
    let file = dir.join(name);
    let sum = dir.join(format!("{name}.sha256"));
    ensure!(
        file.symlink_metadata()?.is_file() && sum.symlink_metadata()?.is_file(),
        "unexpected link for {name}"
    );
    let digest = sha256(&file)?;
    ensure!(
        fs::read_to_string(sum)?.trim_end() == format!("{digest}  {name}"),
        "checksum mismatch for {name}"
    );
    Ok(digest)
}

pub fn save_digest(dir: &Path, name: &str) -> Result<String> {
    let hash = sha256(&dir.join(name))?;
    fs::write(
        dir.join(format!("{name}.sha256")),
        format!("{hash}  {name}\n"),
    )?;
    Ok(hash)
}

pub fn sha256(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    digest(file)
}

pub fn digest(mut file: impl Read) -> Result<String> {
    let mut digest = Sha256::new();
    let mut buf = [0; 65536];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
    }
    Ok(hex::encode(digest.finalize()))
}

#[cfg(target_os = "linux")]
pub fn install(src: &Path, dst: &Path, mode: u32) -> Result<()> {
    fs::create_dir_all(dst.parent().context("destination needs a parent")?)?;
    fs::copy(src, dst).with_context(|| format!("copy {} to {}", src.display(), dst.display()))?;
    fs::set_permissions(dst, Permissions::from_mode(mode))?;
    Ok(())
}

// Complete verification before exposing a new directory. Keep temporary outputs
// on the destination filesystem and refuse to merge into an existing directory.
#[cfg(target_os = "linux")]
pub fn new_output<T>(out: &Path, fill: impl FnOnce(&Path) -> Result<T>) -> Result<T> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    let out = std::path::absolute(out)?;
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "output already exists: {}",
        out.display()
    );
    let tmp = tempfile::tempdir_in(out.parent().context("output needs a parent")?)?;
    let stage = tmp.path().join("dist");
    fs::create_dir(&stage)?;
    let result = fill(&stage)?;
    // A competing build could create even an empty destination during verification.
    renameat_with(CWD, stage, CWD, &out, RenameFlags::NOREPLACE)
        .with_context(|| format!("cannot publish output directory {}", out.display()))?;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_contract_and_fixture_identity_are_separate() -> Result<()> {
        let info = BuildInfo {
            version: "0.10.1".into(),
            sdk: "0.10.1".into(),
            workspace_ipc: 11,
            workspace_contract: "segments".into(),
        };
        info.validate()?;
        assert_eq!(
            info.requirements(),
            serde_json::json!({"workspace_ipc":11, "workspace_contract":"segments"})
        );
        let mut core = CoreBuild {
            program: "mcbtodo".into(),
            version: "1.2.2".into(),
            workspace_ipc: 11,
            workspace_contract: "segments".into(),
        };
        let profile = info.workspace_contract.as_str();
        assert!(core.check(11, "parallel", None).is_err());
        assert!(core.check(11, "", None).is_err());
        core.workspace_contract.clear();
        assert!(core.check(11, profile, None).is_err());
        core.workspace_contract = "segments".into();
        core.check(info.workspace_ipc, profile, Some("1.2.2"))?;
        core.version = "1.2.3".into();
        core.check(info.workspace_ipc, profile, None)?;
        assert!(
            core.check(info.workspace_ipc, profile, Some("1.2.2"))
                .is_err()
        );
        for ipc in [0, 10, 12] {
            assert!(core.check(ipc, profile, None).is_err());
        }
        core.program = "other".into();
        assert!(core.check(info.workspace_ipc, profile, None).is_err());
        core.program = "mcbtodo".into();
        core.version.clear();
        assert!(core.check(info.workspace_ipc, profile, None).is_err());
        Ok(())
    }

    #[test]
    fn every_core_must_supply_a_contract() -> Result<()> {
        let missing = r#"{"program":"mcbtodo","version":"1.2.2","workspace_ipc":12}"#;
        assert!(serde_json::from_str::<CoreBuild>(missing).is_err());
        let mut new = BuildInfo {
            version: "0.12.0".into(),
            sdk: "0.12.0".into(),
            workspace_ipc: 12,
            workspace_contract: "segments-v2.plan-set-v1.vault-v1".into(),
        };
        new.validate()?;
        for id in ["", " ", "segments v2", "invalid/contract", "line\nbreak"] {
            new.workspace_contract = id.into();
            assert!(new.validate().is_err());
        }
        Ok(())
    }

    #[test]
    fn no_release_version_fallback() {
        assert!(
            serde_json::from_str::<CoreBuild>(r#"{"program":"mcbtodo","version":"0.9.1"}"#)
                .is_err()
        );
        assert!(
            serde_json::from_str::<BuildInfo>(
                r#"{"version":"0.10.1","sdk":"0.10.1","core":"0.9.1","workspace_ipc":5}"#
            )
            .is_err()
        );
    }
}
