//! Build the two native Windows installers from independently verified releases.
mod inputs;
#[cfg(windows)]
pub(crate) use inputs::{extract as extract_staged, extract_msix};
pub mod msix;

use crate::{output, root, run, save_digest};
use anyhow::{Context, Result, ensure};
use inputs::Product;
use serde_json::json;
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::Path,
    process::Command,
};

const WIX: &str = "5.0.2";

pub(super) fn native_cpu(arch: &str) -> Result<&'static str> {
    ensure!(
        cfg!(windows) && env::consts::ARCH == arch,
        "expected a native Windows {arch} builder"
    );
    // An x64 process can be emulated on ARM64. Inspect the installed kernel's
    // PE machine separately from the Rust host and the downloaded binaries.
    let system = env::var_os("SystemRoot").context("missing SystemRoot")?;
    let mut kernel = File::open(Path::new(&system).join("System32/ntoskrnl.exe"))?;
    let mut header = [0; 64];
    kernel.read_exact(&mut header)?;
    ensure!(&header[..2] == b"MZ", "invalid Windows kernel");
    let offset = u32::from_le_bytes(header[60..].try_into()?);
    kernel.seek(SeekFrom::Start(offset.into()))?;
    kernel.read_exact(&mut header[..6])?;
    ensure!(
        &header[..4] == b"PE\0\0",
        "invalid Windows kernel PE header"
    );
    match (arch, u16::from_le_bytes(header[4..6].try_into()?)) {
        ("x86_64", 0x8664) => Ok("x64"),
        ("aarch64", 0xaa64) => Ok("arm64"),
        _ => anyhow::bail!("Windows OS architecture differs from {arch}"),
    }
}

fn license_rtf(text: &str) -> String {
    let mut rtf = String::from(r"{\rtf1\ansi ");
    for c in text.replace("\r\n", "\n").chars() {
        match c {
            '\\' | '{' | '}' => {
                rtf.push('\\');
                rtf.push(c);
            }
            '\r' | '\n' => rtf.push_str(r"\par "),
            c if c.is_ascii() => rtf.push(c),
            c => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    rtf.push_str(&format!(r"\u{}?", *unit as i16));
                }
            }
        }
    }
    rtf.push('}');
    rtf
}

pub fn build(
    arch: &str,
    desktop_tag: &str,
    core_tag: &str,
    desktop_run_id: Option<&str>,
) -> Result<()> {
    let cpu = native_cpu(arch)?;
    let run_id = desktop_run_id.filter(|id| !id.is_empty());
    inputs::validate(desktop_tag, core_tag, run_id)?;
    let root = root();
    let builder = output(
        Command::new("git")
            .current_dir(&root)
            .args(["rev-parse", "HEAD"]),
    )?;
    let work = root.join("target/msi");
    fs::create_dir_all(root.join("target"))?;
    fs::create_dir(&work).context("expected a new target/msi directory")?;
    let desktop = Product::Desktop.fetch(&work, arch, desktop_tag, run_id)?;
    let core = Product::Core.fetch(&work, arch, core_tag, None)?;
    ensure!(
        desktop.info["workspace_ipc"] == core.info["workspace_ipc"]
            && desktop.info["workspace_contract"] == core.info["workspace_contract"],
        "incompatible Desktop and core workspace contracts"
    );

    let command = |program: &Path| {
        let mut cmd = Command::new(program);
        cmd.current_dir(&work)
            .env_remove("GH_TOKEN")
            .env_remove("GITHUB_TOKEN")
            .env("DOTNET_ROLL_FORWARD", "Major");
        cmd
    };
    run(command(Path::new("dotnet")).args([
        "tool",
        "install",
        "--tool-path",
        "tools",
        "wix",
        "--version",
        WIX,
    ]))?;
    let wix = work.join("tools/wix.exe");
    run(command(&wix)
        .args(["extension", "add"])
        .arg(format!("WixToolset.UI.wixext/{WIX}")))?;
    let license = fs::read_to_string(work.join("desktop/LICENSE"))?;
    fs::write(work.join("license.rtf"), license_rtf(&license))?;
    let dist = work.join("dist");
    fs::create_dir(&dist)?;
    let mut hashes = BTreeMap::new();
    for (product, name, version) in [
        ("Desktop", "mcbtodo-desktop", &desktop.info["version"]),
        ("Core", "mcbtodo-cli", &core.info["version"]),
    ] {
        let file = format!("{name}-windows-{arch}.msi");
        let version = version.as_str().context("missing MSI version")?;
        // The older MSI has the same trusted payload and is used only for
        // exercising the major upgrade in a disposable runner.
        for (v, path) in [
            ("0.0.1", work.join(format!("old-{product}.msi"))),
            (version, dist.join(&file)),
        ] {
            run(command(&wix)
                .arg("build")
                .arg(root.join("distro/windows/package.wxs"))
                .args([
                    "-arch",
                    cpu,
                    "-ext",
                    "WixToolset.UI.wixext",
                    "-culture",
                    "en-US",
                ])
                .arg("-d")
                .arg(format!("Product={product}"))
                .arg("-d")
                .arg(format!("Version={v}"))
                .args(["-pdbtype", "none", "-o"])
                .arg(path))?;
        }
        hashes.insert(file.clone(), save_digest(&dist, &file)?);
    }
    let record = format!("provenance-msi-windows-{arch}.json");
    let metadata = json!({
        "platform": format!("windows-{arch}"),
        "desktop": desktop.info,
        "core": core.info,
        "asset_sha256": hashes,
        "builder_commit": builder,
        "desktop_run_id": run_id.unwrap_or_default(),
        "desktop_provenance_sha256": desktop.record_hash,
        "core_provenance_sha256": core.record_hash,
    });
    fs::write(dist.join(&record), serde_json::to_vec_pretty(&metadata)?)?;
    save_digest(&dist, &record)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn license_preserves_braces_newlines_and_non_ascii_text() {
        assert_eq!(
            license_rtf("a\\b\r\n{汉}"),
            r"{\rtf1\ansi a\\b\par \{\u27721?\}}"
        );
    }

    #[test]
    fn mismatched_host_never_starts_a_windows_build() {
        let foreign = if env::consts::ARCH == "x86_64" {
            "aarch64"
        } else {
            "x86_64"
        };
        assert!(build(foreign, "v1.2.3", "v1.0.0", None).is_err());
        #[cfg(not(windows))]
        assert!(build(env::consts::ARCH, "v1.2.3", "v1.0.0", None).is_err());
    }

    #[test]
    fn installer_checksum_covers_the_exact_output_name() -> Result<()> {
        let work = tempfile::tempdir()?;
        fs::write(work.path().join("core.msi"), b"payload")?;
        let hash = save_digest(work.path(), "core.msi")?;
        assert_eq!(
            fs::read_to_string(work.path().join("core.msi.sha256"))?,
            format!("{hash}  core.msi\n")
        );
        Ok(())
    }
}
