#[cfg(target_os = "linux")]
use anyhow::bail;
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    process::Command,
};
#[cfg(target_os = "linux")]
use std::{
    fs::{self, Permissions},
    os::unix::fs::PermissionsExt,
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
    pub core: String,
    pub workspace_ipc: u16,
}

impl BuildInfo {
    pub fn requirements(&self) -> serde_json::Value {
        serde_json::json!({"mcbtodo":format!("={}", self.core), "workspace_ipc":self.workspace_ipc})
    }

    pub fn validate(&self) -> Result<()> {
        for raw in [&self.version, &self.sdk, &self.core] {
            let v = Version::parse(raw)?;
            ensure!(
                v.pre.is_empty() && v.build.is_empty(),
                "expected a stable release, got {v}"
            );
        }
        ensure!(self.workspace_ipc != 0, "invalid workspace IPC version");
        Ok(())
    }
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
