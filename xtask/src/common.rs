use anyhow::{Context, Result, bail, ensure};
use semver::Version;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Permissions},
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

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

pub fn build_info(binary: &Path) -> Result<BuildInfo> {
    let info: BuildInfo = serde_json::from_str(&output(
        Command::new(binary.canonicalize()?).arg("--build-info"),
    )?)?;
    info.validate()?;
    Ok(info)
}

pub fn arch() -> Result<&'static str> {
    let cpu = std::env::consts::ARCH;
    ensure!(
        cfg!(target_os = "linux") && matches!(cpu, "aarch64" | "x86_64"),
        "expected Linux aarch64 or x86_64"
    );
    Ok(cpu)
}

pub fn deb_arch(arch: &str) -> Result<&'static str> {
    match arch {
        "aarch64" => Ok("arm64"),
        "x86_64" => Ok("amd64"),
        _ => bail!("unsupported architecture {arch}"),
    }
}

pub fn verify_elf(path: &Path, arch: &str) -> Result<()> {
    let mut bytes = [0; 20];
    File::open(path)?.read_exact(&mut bytes)?;
    let machine = match arch {
        "aarch64" => 183,
        "x86_64" => 62,
        _ => bail!("unexpected ELF target {arch}"),
    };
    // ELF64, little endian, executable or PIE. Never execute a foreign build.
    ensure!(
        &bytes[..7] == b"\x7fELF\x02\x01\x01"
            && matches!(u16::from_le_bytes([bytes[16], bytes[17]]), 2 | 3)
            && u16::from_le_bytes([bytes[18], bytes[19]]) == machine,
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

pub fn install(src: &Path, dst: &Path, mode: u32) -> Result<()> {
    fs::create_dir_all(dst.parent().context("destination needs a parent")?)?;
    fs::copy(src, dst).with_context(|| format!("copy {} to {}", src.display(), dst.display()))?;
    fs::set_permissions(dst, Permissions::from_mode(mode))?;
    Ok(())
}

// Complete verification before exposing a new directory. Keep temporary outputs
// on the destination filesystem and refuse to merge into an existing directory.
pub fn new_output(out: &Path, fill: impl FnOnce(&Path) -> Result<()>) -> Result<()> {
    let out = std::path::absolute(out)?;
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "output already exists: {}",
        out.display()
    );
    let tmp = tempfile::tempdir_in(out.parent().context("output needs a parent")?)?;
    let stage = tmp.path().join("dist");
    fs::create_dir(&stage)?;
    fill(&stage)?;
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "output path was taken"
    );
    fs::rename(stage, out)?;
    Ok(())
}
