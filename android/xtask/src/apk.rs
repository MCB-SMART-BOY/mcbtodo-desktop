//! Build two unsigned APK identities from the same generated callbacks and native libraries.
use crate::{TARGETS, Tools, checked, output};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::Path,
    process::Command,
};
use tempfile::NamedTempFile;
use toml_edit::DocumentMut;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const ABIS: [(&str, &str); 2] = [("arm64-v8a", "AArch64"), ("x86_64", "X86-64")];
const ACTIVITY: &str = "dev.gpui.mobile.GpuiActivity";
const EXPORTS: [&str; 2] = ["android_main", "ANativeActivity_onCreate"];

struct Identity {
    package: &'static str,
    activity: &'static str,
    manifest: &'static str,
    version: String,
    code: &'static str,
    permissions: &'static [&'static str],
}

impl Identity {
    fn new(version: &str, lab: bool) -> Result<Self> {
        ensure!(
            version.split('.').count() == 3
                && version
                    .split('.')
                    .all(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())),
            "Invalid Android version {version}"
        );
        Ok(if lab {
            Self {
                package: "io.github.mcbsmartboy.mcbtodo.desktop.lab",
                activity: ACTIVITY,
                manifest: "LabManifest.xml",
                version: format!("{version}-lab-export"),
                code: "3",
                permissions: &[],
            }
        } else {
            Self {
                package: "io.github.mcbsmartboy.mcbtodo",
                activity: ACTIVITY,
                manifest: "AndroidManifest.xml",
                version: version.to_owned(),
                code: "12",
                permissions: &["uses-permission: name='android.permission.POST_NOTIFICATIONS'"],
            }
        })
    }

    fn verify(&self, badging: &str) -> Result<()> {
        for line in [
            format!(
                "package: name='{}' versionCode='{}' versionName='{}'",
                self.package, self.code, self.version
            ),
            format!("launchable-activity: name='{}'", self.activity),
        ] {
            ensure!(
                badging.lines().any(|v| v.starts_with(&line)),
                "Missing {line}"
            );
        }
        for line in [
            "minSdkVersion:'26'",
            "targetSdkVersion:'37'",
            "native-code: 'arm64-v8a' 'x86_64'",
        ] {
            ensure!(badging.lines().any(|v| v == line), "Missing {line}");
        }
        let permissions: Vec<_> = badging
            .lines()
            .filter(|s| {
                s.starts_with("uses-permission") || s.starts_with("uses-implied-permission")
            })
            .collect();
        ensure!(
            permissions == self.permissions,
            "Unexpected Android permissions {permissions:?}"
        );
        println!(
            "Verified {} {} (code {})",
            self.package, self.version, self.code
        );
        Ok(())
    }
}

fn check_elf(machine: &str, header: &str, programs: &str, exports: &str) -> Result<()> {
    for (field, value) in [("Class:", "ELF64"), ("Machine:", machine), ("Type:", "DYN")] {
        ensure!(
            header
                .lines()
                .any(|line| line.trim_start().starts_with(field) && line.contains(value)),
            "Expected {field} {value}"
        );
    }
    let mut segments = 0;
    for line in programs
        .lines()
        .filter(|line| line.split_whitespace().next() == Some("LOAD"))
    {
        segments += 1;
        ensure!(
            matches!(line.split_whitespace().last(), Some("0x4000" | "0x10000")),
            "Target {machine} requires 16 KiB alignment: {line}"
        );
    }
    ensure!(segments > 0, "ELF has no loadable segments");
    let symbols: Vec<_> = exports
        .lines()
        .filter_map(|line| {
            let cols: Vec<_> = line.split_whitespace().collect();
            (cols.len() >= 8 && cols[4] == "GLOBAL" && cols[5] == "DEFAULT" && cols[6] != "UND")
                .then(|| cols[7])
        })
        .collect();
    for sym in EXPORTS {
        ensure!(
            symbols.contains(&sym),
            "Missing JNI or native export {sym} for {machine}"
        );
    }
    Ok(())
}

fn library(tools: &Tools, target: &str, machine: &str, path: &Path) -> Result<()> {
    let source = tools
        .target
        .join(target)
        .join("release/libmcbtodo_desktop.so");
    fs::create_dir_all(path.parent().unwrap())?;
    checked(
        Command::new(&tools.strip)
            .arg("--strip-unneeded")
            .arg(source)
            .arg("-o")
            .arg(path),
    )?;
    let read = |args: &[&str]| {
        output(
            Command::new(&tools.readelf)
                .env("LC_ALL", "C")
                .args(args)
                .arg(path),
        )
    };
    check_elf(
        machine,
        &read(&["-hW"])?,
        &read(&["-lW"])?,
        &read(&["--dyn-syms", "-W"])?,
    )?;
    let bytes = fs::read(path)?;
    ensure!(
        !bytes.windows(8).any(|b| b.starts_with(b"dex\n0")
            && b[5..7].iter().all(u8::is_ascii_digit)
            && b[7] == 0),
        "embedded dex"
    );
    ensure!(
        !bytes.windows(14).any(|b| b == b"DexClassLoader"),
        "dynamic dex loader"
    );
    for line in read(&["-dW"])?.lines().filter(|l| l.contains("(NEEDED)")) {
        let lib = line
            .split_once('[')
            .and_then(|(_, s)| s.split_once(']'))
            .context("Unknown ELF NEEDED format")?
            .0;
        ensure!(
            tools.platform(target).join(lib).is_file(),
            "Missing {lib} for {target} at Android API 26"
        );
    }
    Ok(())
}

fn add_stored(dir: &Path, paths: &[String]) -> Result<()> {
    // Re-emit both headers together. Updating just aapt2's central directory
    // can change its minimum extractor version and confuse zipalign.
    let mut resources = zip::ZipArchive::new(File::open(dir.join("base.apk"))?)?;
    let mut writer = ZipWriter::new(File::create(dir.join("combined.apk"))?);
    for index in 0..resources.len() {
        writer.raw_copy_file(resources.by_index_raw(index)?)?;
    }
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for path in paths {
        writer.start_file(path, options)?;
        io::copy(&mut File::open(dir.join(path))?, &mut writer)?;
    }
    writer.finish()?;
    Ok(())
}

fn save(source: &Path, dest: &Path) -> Result<()> {
    // Keep a previous artifact intact if a tool fails or the disk is full.
    let parent = dest.parent().context("Missing output directory")?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    let mut digest = Sha256::new();
    let mut file = File::open(source)?;
    use std::io::{Read, Write};
    let mut buf = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        digest.update(&buf[..n]);
        temp.write_all(&buf[..n])?;
    }
    temp.as_file().sync_all()?;
    temp.persist(dest)?;
    println!("{}  {}", hex::encode(digest.finalize()), dest.display());
    Ok(())
}

fn identity(root: &Path, lab: bool) -> Result<Identity> {
    let manifest = fs::read_to_string(root.join("shell/Cargo.toml"))?.parse::<DocumentMut>()?;
    Identity::new(
        manifest["package"]["version"]
            .as_str()
            .context("Missing package version")?,
        lab,
    )
}

/// The release coordinator and the APK builder must use the same identity.
pub fn production_id(root: &Path) -> Result<String> {
    let id = identity(root, false)?;
    Ok(format!("{}\t{}\t{}", id.package, id.version, id.code))
}

pub fn package(root: &Path, tools: &Tools, lab: bool, probe: bool, dest: &Path) -> Result<()> {
    let mut identity = identity(root, lab)?;
    if probe {
        ensure!(!lab, "probe must not be lab");
        identity.package = "io.github.mcbsmartboy.mcbtodo.gpuiprobe";
    }
    let work = tempfile::Builder::new()
        .prefix("apk-")
        .tempdir_in(&tools.target)?;
    let dir = work.path();
    let mut stored = vec!["classes.dex".to_owned()];
    for ((abi, machine), target) in ABIS.into_iter().zip(TARGETS) {
        let name = format!("lib/{abi}/libmcbtodo_desktop.so");
        library(tools, target, machine, &dir.join(&name))?;
        stored.push(name);
    }

    for folder in ["res/mipmap-xxhdpi", "assets", "res/xml"] {
        fs::create_dir_all(dir.join(folder))?;
    }
    for (file, destination) in [
        ("../distro/mcbtodo.png", "res/mipmap-xxhdpi/mcbtodo.png"),
        ("../LICENSE", "assets/LICENSE"),
        ("../THIRD-PARTY-NOTICES.md", "assets/THIRD-PARTY-NOTICES.md"),
        (
            "gpui-mobile/LICENSE-APACHE",
            "assets/gpui-mobile-LICENSE-APACHE",
        ),
        (
            "../../mcbtodo/docs/third-party-notices.md",
            "assets/core-NOTICES.md",
        ),
        ("android/NOTICE.txt", "assets/NOTICE.txt"),
        (
            "android/data_extraction_rules.xml",
            "res/xml/data_extraction_rules.xml",
        ),
    ] {
        fs::copy(root.join(file), dir.join(destination)).with_context(|| format!("Copy {file}"))?;
    }
    let android = |name: &str| sdk(tools, dir, name);
    checked(android("aapt2").args(["compile", "--dir", "res", "-o", "compiled.zip"]))?;
    checked(
        android("aapt2")
            .args(["link", "-I"])
            .arg(&tools.jar)
            .arg("--manifest")
            .arg(root.join("android").join(identity.manifest))
            .args(["--rename-manifest-package", identity.package])
            .args([
                "--version-code",
                identity.code,
                "--version-name",
                &identity.version,
                "-A",
                "assets",
                "-o",
                "base.apk",
                "compiled.zip",
            ]),
    )?;
    use platform_dex::Callback;
    let mut callbacks = vec![Callback::ActivityResult, Callback::Click];
    if !lab {
        callbacks.extend([Callback::GpuiIme, Callback::GpuiAccessibility]);
    }
    let dex = platform_dex::generate(ACTIVITY, &callbacks)?;
    fs::write(dir.join("classes.dex"), &dex)?;
    add_stored(dir, &stored)?;
    checked(android("zipalign").args(["-P", "16", "-f", "4", "combined.apk", "aligned.apk"]))?;
    checked(android("zipalign").args(["-c", "-P", "16", "4", "aligned.apk"]))?;
    verify_archive(dir, &dex)?;
    identity.verify(&output(android("aapt2").args([
        "dump",
        "badging",
        "aligned.apk",
    ]))?)?;
    let tree = |name: &str| output(android("aapt").args(["dump", "xmltree", "aligned.apk", name]));
    super::manifest::verify(
        &tree("AndroidManifest.xml")?,
        &output(android("aapt").args(["dump", "resources", "aligned.apk"]))?,
        &tree("res/xml/data_extraction_rules.xml")?,
        lab,
    )?;
    save(&dir.join("aligned.apk"), dest)
}

fn sdk(tools: &Tools, dir: &Path, name: &str) -> Command {
    let mut cmd = tools.build_tool(name);
    cmd.current_dir(dir)
        .env("TMPDIR", dir)
        .env("LC_ALL", "C.UTF-8");
    cmd
}

fn verify_archive(dir: &Path, dex: &[u8]) -> Result<()> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(File::open(dir.join("aligned.apk"))?)?;
    let mut dex_count = 0;
    let mut libraries = 0;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i)?;
        if entry.name()?.ends_with(".dex") {
            ensure!(entry.name()? == "classes.dex", "extra dex");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            ensure!(bytes == dex, "platform bridge changed");
            dex_count += 1;
        } else if entry.name()?.ends_with(".so") {
            ensure!(
                entry.compression() == CompressionMethod::Stored
                    && entry
                        .data_start()
                        .context("missing ZIP offset")?
                        .is_multiple_of(16384),
                "unaligned library"
            );
            libraries += 1;
        }
    }
    ensure!(dex_count == 1 && libraries == 2, "invalid package");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &str = "Class: ELF64\nType: DYN (Shared object file)\nMachine: AArch64";
    const PROGRAMS: &str = "LOAD 0 0 0 0 0 R E 0x4000\nLOAD 0 0 0 0 0 RW 0x10000";

    #[test]
    fn rejects_mixed_abi_partial_alignment_and_undefined_exports() {
        let exports = EXPORTS
            .iter()
            .map(|s| format!("1: 0 0 FUNC GLOBAL DEFAULT 10 {s}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(check_elf("AArch64", HEADER, PROGRAMS, &exports).is_ok());
        assert!(check_elf("X86-64", HEADER, PROGRAMS, &exports).is_err());
        assert!(check_elf("AArch64", HEADER, "", &exports).is_err());
        assert!(
            check_elf(
                "AArch64",
                HEADER,
                &PROGRAMS.replace("0x10000", "0x1000"),
                &exports
            )
            .is_err()
        );
        for name in EXPORTS {
            let undefined = exports.replace(&format!("10 {name}"), &format!("UND {name}"));
            assert!(check_elf("AArch64", HEADER, PROGRAMS, &undefined).is_err());
        }
    }

    #[test]
    fn launcher_identity_and_permissions_are_not_interchangeable() -> Result<()> {
        let shell = include_str!("../../shell/Cargo.toml").parse::<DocumentMut>()?;
        let version = shell["package"]["version"].as_str().context("version")?;
        let production = Identity::new(version, false)?;
        let lab = Identity::new(version, true)?;
        assert_eq!(lab.code, "3");
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("shell"))?;
        fs::write(root.path().join("shell/Cargo.toml"), shell.to_string())?;
        assert_eq!(
            production_id(root.path())?,
            format!(
                "{}\t{}\t{}",
                production.package, production.version, production.code
            )
        );
        let manifest =
            "package: name='io.github.mcbsmartboy.mcbtodo' versionCode='12' versionName='0.17.2'
minSdkVersion:'26'
targetSdkVersion:'37'
launchable-activity: name='dev.gpui.mobile.GpuiActivity'
native-code: 'arm64-v8a' 'x86_64'
uses-permission: name='android.permission.POST_NOTIFICATIONS'";
        production.verify(manifest)?;
        assert!(lab.verify(manifest).is_err());
        for (from, to) in [
            ("0.17.2", "0.17.1"),
            ("versionCode='12'", "versionCode='11'"),
            ("x86_64", "x86"),
            ("GpuiActivity", "UnknownActivity"),
            ("37", "36"),
            ("26", "25"),
            ("POST_NOTIFICATIONS", "INTERNET"),
        ] {
            assert!(production.verify(&manifest.replace(from, to)).is_err());
        }
        assert!(
            production
                .verify(&format!(
                    "{manifest}\nuses-implied-permission: name='android.permission.INTERNET'"
                ))
                .is_err()
        );
        assert!(Identity::new("0.17.2-rc", false).is_err());
        Ok(())
    }

    #[test]
    fn append_stored_dex_and_native_libraries_retains_manifest() -> Result<()> {
        use std::io::Write;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("base.apk");
        let mut base = ZipWriter::new(File::create(&file)?);
        base.start_file("AndroidManifest.xml", SimpleFileOptions::default())?;
        base.write_all(b"manifest")?;
        base.finish()?;
        let files = ["classes.dex".to_owned(), "native.so".to_owned()];
        for name in &files {
            fs::write(dir.path().join(name), name)?;
        }
        add_stored(dir.path(), &files)?;
        let mut result = zip::ZipArchive::new(File::open(dir.path().join("combined.apk"))?)?;
        assert_eq!(result.len(), 3);
        assert_eq!(
            io::read_to_string(result.by_name("AndroidManifest.xml")?)?,
            "manifest"
        );
        for name in files {
            let item = result.by_name(&name)?;
            assert_eq!(item.compression(), CompressionMethod::Stored);
            assert_eq!(io::read_to_string(item)?, name);
        }
        Ok(())
    }
}
