//! Windows ZIP. Linux rechecks its contents before publishing.
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

#[cfg(windows)]
pub use native::build;

#[cfg(any(target_os = "linux", windows))]
pub(crate) const EXE: &str = "mcbtodo-desktop.exe";
#[cfg(any(target_os = "linux", windows))]
pub(crate) const WINDOWS_FILES: [&str; 5] = [
    "README.md",
    "LICENSE",
    "third-party-notices.md",
    "requires.json",
    EXE,
];

// Windows on Arm can start an x86_64 binary. Check the PE itself.
pub fn check_windows(exe: &Path, arch: &str) -> Result<()> {
    crate::check_target("windows", arch)?;
    let mut file = File::open(exe)?;
    let len = file.metadata()?.len();
    let mut h = [0u8; 64];
    file.read_exact(&mut h)
        .context("incomplete executable header")?;
    ensure!(&h[..2] == b"MZ", "expected a PE executable");
    let pe = u64::from(u32::from_le_bytes(h[60..].try_into()?));
    ensure!(pe >= 64, "invalid PE header offset");
    file.seek(SeekFrom::Start(pe))?;
    file.read_exact(&mut h)?;
    let cpu = u16::from_le_bytes(h[4..6].try_into()?);
    let sections = u64::from(u16::from_le_bytes(h[6..8].try_into()?));
    let optional = u64::from(u16::from_le_bytes(h[20..22].try_into()?));
    let flags = u16::from_le_bytes(h[22..24].try_into()?);
    ensure!(
        &h[..4] == b"PE\0\0"
            && matches!((arch, cpu), ("x86_64", 0x8664) | ("aarch64", 0xaa64))
            && flags & 0x2002 == 2
            && h[24..26] == 0x20b_u16.to_le_bytes()
            && optional >= 112
            && sections > 0
            && pe + 24 + optional + sections * 40 <= len,
        "expected a Windows {arch} PE32+ executable"
    );
    Ok(())
}

#[cfg(windows)]
mod native {
    use super::{EXE, WINDOWS_FILES, check_windows};
    use crate::{BuildInfo, build_info, output, run, sha256};
    use anyhow::{Context, Result, ensure};
    use std::{
        env::{
            self,
            consts::{ARCH, EXE_SUFFIX, OS},
        },
        fs,
        path::{Path, PathBuf},
        process::Command,
    };

    const NAME: &str = "mcbtodo-desktop";
    fn tar() -> Result<Command> {
        // Git for Windows may put GNU tar first in PATH. Only the system
        // libarchive tar is guaranteed to create ZIP files on these runners.
        let program = PathBuf::from(env::var_os("SystemRoot").context("missing SystemRoot")?)
            .join("System32/tar.exe");
        Ok(Command::new(program))
    }

    fn save_digest(dir: &Path, name: &str) -> Result<String> {
        let hash = sha256(&dir.join(name))?;
        fs::write(
            dir.join(format!("{name}.sha256")),
            format!("{hash}  {name}\n"),
        )?;
        Ok(hash)
    }

    // Use the exact published CLI, never a checkout or a runtime from the host.
    fn test_cli(fixture: &crate::CoreFixture, stage: &Path, info: &BuildInfo) -> Result<PathBuf> {
        let stem = format!("mcbtodo-cli-{OS}-{ARCH}");
        let name = crate::core_archive(OS, ARCH);
        fixture.fetch(stage, &name, None)?;
        run(tar()?.current_dir(stage).args(["-xf", &name]))?;
        let runtime = stage.join(stem);
        let cli = runtime.join(format!("mcbtodo{EXE_SUFFIX}"));
        check_windows(&cli, ARCH)?;
        crate::check_core(
            &cli,
            info.workspace_ipc,
            &info.workspace_contract,
            Some(&fixture.version),
        )?;
        Ok(runtime)
    }

    fn verify(dir: &Path, info: &BuildInfo, runtime: &Path) -> Result<()> {
        let exe = dir.join(EXE);
        check_windows(&exe, ARCH)?;
        ensure!(
            build_info(&exe)? == *info,
            "extracted build information changed"
        );
        let home = tempfile::tempdir()?;
        let command = || {
            let mut cmd = Command::new(&exe);
            cmd.current_dir(home.path())
                .env("HOME", home.path())
                .env("USERPROFILE", home.path())
                .env("APPDATA", home.path())
                .env("LOCALAPPDATA", home.path())
                .env_remove("MCB_SESSION")
                .env_remove("MCB_VAULT")
                .env_remove("MCB_RUNTIME_DIR");
            cmd
        };
        let version = output(command().arg("--version"))?;
        ensure!(
            version == format!("{NAME} {}", info.version),
            "wrong desktop version"
        );
        let help = output(command().arg("--help"))?;
        for flag in [
            "--setup", "--choose", "--agenda", "--review", "--scope", "--chat",
        ] {
            ensure!(help.contains(flag), "missing Desktop option {flag}");
        }
        // Exercise the linked workbench and the exact CLI extracted from the
        // separately published core. All mutations use a private test home.
        run(Command::new("cargo")
            .args([
                "test",
                "--locked",
                "--release",
                "--test",
                "native_workspace",
                "--",
                "--ignored",
                "--test-threads=1",
            ])
            .env("MCB_RUNTIME_DIR", runtime)
            .env("MCB_TEST_DESKTOP_BINARY", &exe)
            .env_remove("MCB_VAULT")
            .env_remove("MCB_SESSION"))?;
        Ok(())
    }

    pub fn build(root: &Path, out: &Path) -> Result<()> {
        let out = std::path::absolute(out)?;
        ensure!(
            !out.try_exists()? && !out.is_symlink(),
            "expected a new output directory"
        );
        let commit = output(
            Command::new("git")
                .current_dir(root)
                .args(["rev-parse", "HEAD"]),
        )?;
        let binary = env::var_os("CARGO_TARGET_DIR")
            .map_or_else(|| root.join("target"), |dir| root.join(dir))
            .join("release")
            .join(format!("{NAME}{EXE_SUFFIX}"));
        check_windows(&binary, ARCH)?;
        let info = crate::sdk::check(root, &binary)?;
        let tag = format!("v{}", info.version);
        if let Ok(reference) = env::var("GITHUB_REF")
            && reference.starts_with("refs/tags/")
        {
            ensure!(
                reference == format!("refs/tags/{tag}") && env::var("GITHUB_SHA")? == commit,
                "checkout or version differs from the release tag"
            );
        }

        let platform = format!("{OS}-{ARCH}");
        let stem = format!("{NAME}-{platform}");
        let suffix = crate::extension(OS);
        let archive = format!("{stem}.{suffix}");
        let staging = tempfile::tempdir_in(out.parent().context("output needs a parent")?)?;
        let stage = staging.path();
        let bundle = stage.join(&stem);
        let dist = stage.join("dist");
        let extracted = stage.join("extracted");
        fs::create_dir(&dist)?;
        fs::create_dir(&extracted)?;
        fs::create_dir(&bundle)?;
        fs::copy(binary, bundle.join(EXE))?;
        fs::copy(root.join("LICENSE"), bundle.join("LICENSE"))?;
        fs::copy(
            root.join("THIRD-PARTY-NOTICES.md"),
            bundle.join("third-party-notices.md"),
        )?;
        let fixture = crate::CoreFixture::read(root)?;
        fs::write(
            bundle.join("README.md"),
            crate::guide::portable(&info, &fixture.version, OS, ARCH)?,
        )?;
        fs::write(
            bundle.join("requires.json"),
            format!("{}\n", serde_json::to_string_pretty(&info.requirements())?),
        )?;
        let members = WINDOWS_FILES.map(|file| format!("{stem}/{file}"));
        let relative = format!("dist/{archive}");
        run(tar()?
            .current_dir(stage)
            .args(["-a", "-cf", &relative])
            .args(&members))?;
        let listing = output(tar()?.current_dir(stage).args(["-tf", &relative]))?;
        ensure!(
            listing.lines().eq(members.iter().map(String::as_str)),
            "unexpected archive members"
        );
        run(tar()?
            .current_dir(stage)
            .args(["-xf", &relative, "-C", "extracted"]))?;
        for member in &members {
            let file = extracted.join(member);
            ensure!(
                file.symlink_metadata()?.is_file()
                    && sha256(&stage.join(member))? == sha256(&file)?,
                "archive changed {member}"
            );
        }
        let unpacked = extracted.join(&stem);
        let runtime = test_cli(&fixture, stage, &info)?;
        verify(&unpacked, &info, &runtime)?;
        let hash = save_digest(&dist, &archive)?;
        let record = format!("provenance-desktop-{platform}.json");
        let provenance = serde_json::json!({
            "repository":"MCB-SMART-BOY/mcbtodo-desktop", "commit":commit,
            "tag":tag, "platform":platform, "profile":"release",
            "version":info.version, "sdk":info.sdk, "workspace_ipc":info.workspace_ipc, "workspace_contract":info.workspace_contract,
            "binary_sha256":{(NAME):sha256(&unpacked.join(EXE))?},
            "asset_sha256":{(archive.as_str()):hash}
        });
        fs::write(dist.join(&record), serde_json::to_vec_pretty(&provenance)?)?;
        save_digest(&dist, &record)?;
        fs::rename(dist, &out)?;
        eprintln!("Verified extracted {archive}, sha256 {hash}");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pe_requires_the_native_cpu_and_complete_section_table() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("desktop.exe");
        let mut bytes = [0u8; 64 + 24 + 240 + 40];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60] = 64;
        let coff = &mut bytes[64..];
        coff[..4].copy_from_slice(b"PE\0\0");
        coff[4..6].copy_from_slice(&0x8664_u16.to_le_bytes());
        coff[6] = 1;
        coff[20] = 240;
        coff[22] = 2;
        coff[24..26].copy_from_slice(&0x20b_u16.to_le_bytes());
        std::fs::write(&file, bytes)?;
        check_windows(&file, "x86_64")?;
        assert!(check_windows(&file, "aarch64").is_err());
        std::fs::write(&file, &bytes[..bytes.len() - 1])?;
        assert!(check_windows(&file, "x86_64").is_err());
        Ok(())
    }

    #[test]
    fn pe_rejects_mach_o_for_both_architectures() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("desktop");
        let mut bytes = [0u8; 64];
        bytes[..4].copy_from_slice(&0xfeedfacf_u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&0x0100_000c_u32.to_le_bytes());
        bytes[12] = 2;
        bytes[16] = 1;
        bytes[20] = 32;
        std::fs::write(&file, bytes)?;
        for arch in ["x86_64", "aarch64"] {
            assert!(check_windows(&file, arch).is_err());
        }
        Ok(())
    }
}
