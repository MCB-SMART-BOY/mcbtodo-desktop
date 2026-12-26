//! Native Desktop packages. Linux also checks their headers before publishing.
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

#[cfg(any(target_os = "macos", windows))]
pub use native::build;

pub(crate) const MAC_ICON: &str = "mcbtodo-desktop.app/Contents/Resources/mcbtodo-desktop.icns";

// Rosetta and Windows on Arm can start an x86_64 binary. Check the actual CPU
// and executable type independently, both on the builder and when aggregating.
pub fn check_machine(exe: &Path, os: &str, arch: &str) -> Result<()> {
    let mut file = File::open(exe)?;
    let len = file.metadata()?.len();
    let mut h = [0u8; 64];
    file.read_exact(&mut h)
        .context("incomplete executable header")?;
    match os {
        "windows" => {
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
        }
        "macos" => {
            let cpu = u32::from_le_bytes(h[4..8].try_into()?);
            let commands = u64::from(u32::from_le_bytes(h[16..20].try_into()?));
            let size = u64::from(u32::from_le_bytes(h[20..24].try_into()?));
            ensure!(
                h[..4] == 0xfeedfacf_u32.to_le_bytes()
                    && matches!(
                        (arch, cpu),
                        ("x86_64", 0x0100_0007) | ("aarch64", 0x0100_000c)
                    )
                    && h[12..16] == 2_u32.to_le_bytes()
                    && commands > 0
                    && size >= commands * 8
                    && size + 32 <= len,
                "expected a macOS {arch} Mach-O executable"
            );
        }
        _ => bail!("unsupported portable platform {os}"),
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
mod native {
    use super::{MAC_ICON, check_machine};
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
    const APP: &str = "mcbtodo-desktop.app";
    const PLIST: &str = "mcbtodo-desktop.app/Contents/Info.plist";
    const SIGNATURE: &str = "mcbtodo-desktop.app/Contents/_CodeSignature/CodeResources";
    const EXE: &str = if cfg!(windows) {
        "mcbtodo-desktop.exe"
    } else {
        "mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop"
    };

    fn guide(info: &BuildInfo) -> String {
        let (package, core, app, launch) = if cfg!(windows) {
            ("zip", "mcbtodo.exe", EXE, r".\mcbtodo-desktop.exe")
        } else {
            (
                "tar.gz",
                "mcbtodo",
                APP,
                "./mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop",
            )
        };
        format!(
            r#"# mcbtodo Desktop {version} · {OS} {ARCH}

本包提供 SQLite 桌面工作台，核心需要另行安装。请从[核心发行页](https://github.com/MCB-SMART-BOY/mcbtodo/releases)下载 `mcbtodo-cli-{OS}-{ARCH}.{package}` 并核对摘要。运行核心的 `--build-info` 时，`workspace_ipc` 应为 {ipc}，`workspace_contract` 应为 `{contract}`。

把解压出的 `{core}` 放在 `{app}` 旁边，或将环境变量 `MCB_RUNTIME_DIR` 设为包含核心程序的目录。双击 `{app}`，在首次启动页创建工作区或选择现有的 SQLite 工作区。也可在解压目录中打开终端，替换示例路径后执行以下命令。

```text
{launch} --vault "path/to/vault" --date 2026-11-20 --timezone Asia/Shanghai
{launch} --choose
```

桌面会按需启动符合协议要求的本机核心进程，同一进程里的窗口共享该工作区。其他进程需要先等这些窗口关闭。Windows 请选择本机 NTFS 卷。

本包默认支持收件整理、工作指派、实际执行记录和复核。同窗切换账号、常驻服务、原生与后台 Agent、Markdown 服务和桌面升级恢复限 Linux。macOS 应用采用本地临时签名，未经 Apple 公证。Windows 程序未附发布者签名。
"#,
            version = info.version,
            ipc = info.workspace_ipc,
            contract = info.workspace_contract
        )
    }

    fn sign_app(bundle: &Path, version: &str) -> Result<()> {
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{NAME}</string>
  <key>CFBundleIconFile</key><string>{NAME}.icns</string>
  <key>CFBundleIdentifier</key><string>io.github.mcb-smart-boy.mcbtodo-desktop</string>
  <key>CFBundleName</key><string>mcbtodo Desktop</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>{version}</string>
  <key>CFBundleVersion</key><string>{version}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
"#
        );
        fs::write(bundle.join(PLIST), plist)?;
        run(Command::new("/usr/bin/plutil")
            .arg("-lint")
            .arg(bundle.join(PLIST)))?;
        run(Command::new("/usr/bin/codesign")
            .args(["--force", "--sign", "-", "--timestamp=none"])
            .arg(bundle.join(APP)))
    }

    fn tar() -> Result<Command> {
        // Git for Windows may put GNU tar first in PATH. Only the system
        // libarchive tar is guaranteed to create ZIP files on these runners.
        let program = if cfg!(windows) {
            PathBuf::from(env::var_os("SystemRoot").context("missing SystemRoot")?)
                .join("System32/tar.exe")
        } else {
            PathBuf::from("/usr/bin/tar")
        };
        let mut tar = Command::new(program);
        tar.env("COPYFILE_DISABLE", "1");
        Ok(tar)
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
    fn test_cli(root: &Path, stage: &Path, info: &BuildInfo) -> Result<PathBuf> {
        let stem = format!("mcbtodo-cli-{OS}-{ARCH}");
        let suffix = if cfg!(windows) { "zip" } else { "tar.gz" };
        let name = format!("{stem}.{suffix}");
        let fixture = crate::CoreFixture::read(root)?;
        fixture.fetch(stage, &name, None)?;
        run(tar()?.current_dir(stage).args(["-xf", &name]))?;
        let runtime = stage.join(stem);
        let cli = runtime.join(format!("mcbtodo{EXE_SUFFIX}"));
        check_machine(&cli, OS, ARCH)?;
        crate::check_core(
            &cli,
            info.workspace_ipc,
            Some(&info.workspace_contract),
            Some(&fixture.version),
        )?;
        Ok(runtime)
    }

    fn verify(dir: &Path, info: &BuildInfo, runtime: &Path) -> Result<()> {
        let exe = dir.join(EXE);
        check_machine(&exe, OS, ARCH)?;
        if cfg!(target_os = "macos") {
            run(Command::new("/usr/bin/codesign")
                .args(["--verify", "--strict"])
                .arg(dir.join(APP)))?;
        }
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
        check_machine(&binary, OS, ARCH)?;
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
        let suffix = if cfg!(windows) { "zip" } else { "tar.gz" };
        let archive = format!("{stem}.{suffix}");
        let staging = tempfile::tempdir_in(out.parent().context("output needs a parent")?)?;
        let stage = staging.path();
        let bundle = stage.join(&stem);
        let dist = stage.join("dist");
        let extracted = stage.join("extracted");
        fs::create_dir(&dist)?;
        fs::create_dir(&extracted)?;
        fs::create_dir_all(
            bundle
                .join(EXE)
                .parent()
                .context("invalid executable path")?,
        )?;
        fs::copy(binary, bundle.join(EXE))?;
        fs::copy(root.join("LICENSE"), bundle.join("LICENSE"))?;
        fs::copy(
            root.join("THIRD-PARTY-NOTICES.md"),
            bundle.join("third-party-notices.md"),
        )?;
        fs::write(bundle.join("README.md"), guide(&info))?;
        fs::write(
            bundle.join("requires.json"),
            format!("{}\n", serde_json::to_string_pretty(&info.requirements())?),
        )?;
        let mut files = vec![
            "README.md",
            "LICENSE",
            "third-party-notices.md",
            "requires.json",
            EXE,
        ];
        if cfg!(target_os = "macos") {
            fs::create_dir(bundle.join(APP).join("Contents/Resources"))?;
            fs::copy(
                root.join("distro/mcbtodo-desktop.icns"),
                bundle.join(MAC_ICON),
            )?;
            sign_app(&bundle, &info.version)?;
            files.extend([PLIST, MAC_ICON, SIGNATURE]);
        }

        // Archive only named regular files, including the final macOS signature.
        let members: Vec<_> = files.iter().map(|file| format!("{stem}/{file}")).collect();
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
        let runtime = test_cli(root, stage, &info)?;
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
        check_machine(&file, "windows", "x86_64")?;
        assert!(check_machine(&file, "windows", "aarch64").is_err());
        std::fs::write(&file, &bytes[..bytes.len() - 1])?;
        assert!(check_machine(&file, "windows", "x86_64").is_err());
        Ok(())
    }

    #[test]
    fn mach_o_rejects_translated_cpu_and_incomplete_commands() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("desktop");
        let mut bytes = [0u8; 64];
        bytes[..4].copy_from_slice(&0xfeedfacf_u32.to_le_bytes());
        bytes[4..8].copy_from_slice(&0x0100_000c_u32.to_le_bytes());
        bytes[12] = 2;
        bytes[16] = 1;
        bytes[20] = 32;
        std::fs::write(&file, bytes)?;
        check_machine(&file, "macos", "aarch64")?;
        assert!(check_machine(&file, "macos", "x86_64").is_err());
        bytes[20] = 40;
        std::fs::write(&file, bytes)?;
        assert!(check_machine(&file, "macos", "aarch64").is_err());
        Ok(())
    }
}
