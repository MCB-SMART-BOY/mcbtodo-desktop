//! Build two unsigned APK identities from the same Java and native libraries.
use crate::{TARGETS, Tools, checked, output};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;
use toml_edit::DocumentMut;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const ABIS: [(&str, &str); 2] = [("arm64-v8a", "AArch64"), ("x86_64", "X86-64")];
const EXPORTS: [&str; 10] = [
    "android_main",
    "Java_dev_gpui_mobile_UpgradeActivity_nativePrepare",
    "Java_dev_gpui_mobile_GpuiActivity_nativeStart",
    "Java_dev_gpui_mobile_GpuiActivity_nativeSurface",
    "Java_dev_gpui_mobile_GpuiActivity_nativeActive",
    "Java_dev_gpui_mobile_GpuiActivity_nativeKey",
    "Java_dev_gpui_mobile_GpuiActivity_nativeTouch",
    "Java_dev_gpui_mobile_GpuiInputActivity_nativeIme",
    "Java_dev_gpui_mobile_GpuiInputActivity_nativeA11yClients",
    "Java_dev_gpui_mobile_GpuiInputActivity_nativeA11yHostOffset",
];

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
                activity: "ExportActivity",
                manifest: "LabManifest.xml",
                version: format!("{version}-lab-export"),
                code: "3",
                permissions: &[],
            }
        } else {
            Self {
                package: "io.github.mcbsmartboy.mcbtodo",
                activity: "UpgradeActivity",
                manifest: "AndroidManifest.xml",
                version: version.to_owned(),
                code: "5",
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
            format!(
                "launchable-activity: name='dev.gpui.mobile.{}'",
                self.activity
            ),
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

pub fn java_sources(root: &Path) -> Result<Vec<PathBuf>> {
    let src = root.join("gpui-mobile/src");
    let mut dirs = vec![root.join("android")];
    for name in ["clipboard", "file_selector", "image_picker"] {
        dirs.push(src.join("packages").join(name).join("java/dev/gpui/mobile"));
    }
    let mut sources = vec![];
    for dir in dirs {
        for path in fs::read_dir(dir)? {
            let path = path?.path();
            if path.extension().is_some_and(|s| s == "java") {
                sources.push(path);
            }
        }
    }
    for name in [
        "GpuiInputActivity",
        "GpuiPathPicker",
        "GpuiPickerActivity",
        "GpuiPlatformView",
    ] {
        sources.push(
            src.join("android/java/dev/gpui/mobile")
                .join(format!("{name}.java")),
        );
    }
    sources.sort();
    Ok(sources)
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

pub fn package(root: &Path, tools: &Tools, lab: bool, dest: &Path) -> Result<()> {
    let manifest = fs::read_to_string(root.join("shell/Cargo.toml"))?.parse::<DocumentMut>()?;
    let identity = Identity::new(
        manifest["package"]["version"]
            .as_str()
            .context("Missing package version")?,
        lab,
    )?;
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

    for folder in ["classes", "res/mipmap-xxhdpi", "assets"] {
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
    finish(tools, dir, java_sources(root)?, &stored)?;
    identity.verify(&output(android("aapt2").args([
        "dump",
        "badging",
        "aligned.apk",
    ]))?)?;
    save(&dir.join("aligned.apk"), dest)
}

fn sdk(tools: &Tools, dir: &Path, name: &str) -> Command {
    let mut cmd = tools.build_tool(name);
    cmd.current_dir(dir)
        .env("TMPDIR", dir)
        .env("LC_ALL", "C.UTF-8");
    cmd
}

fn java_in(dir: &Path, name: &Path) -> Command {
    let mut cmd = Command::new(name);
    cmd.current_dir(dir)
        .env("TMPDIR", dir)
        .env("HOME", dir)
        .env(
            "JAVA_TOOL_OPTIONS",
            format!(
                "-Djava.io.tmpdir=\"{}\" -Duser.home=\"{}\" -XX:-UsePerfData",
                dir.display(),
                dir.display()
            ),
        );
    cmd
}

fn finish(tools: &Tools, dir: &Path, sources: Vec<PathBuf>, stored: &[String]) -> Result<()> {
    let android = |name: &str| sdk(tools, dir, name);
    let java = |name: &Path| java_in(dir, name);
    checked(
        java(Path::new("javac"))
            .args(["-encoding", "UTF-8", "--release", "17", "-classpath"])
            .arg(&tools.jar)
            .args(["-d", "classes"])
            .args(sources),
    )?;
    checked(java(Path::new("jar")).args(["cf", "classes.jar", "-C", "classes", "."]))?;
    checked(
        java(&tools.bt.join("d8"))
            .arg("--lib")
            .arg(&tools.jar)
            .args([
                "--min-api",
                "26",
                "--release",
                "--output",
                ".",
                "classes.jar",
            ]),
    )?;
    add_stored(dir, stored)?;
    checked(android("zipalign").args(["-P", "16", "-f", "4", "combined.apk", "aligned.apk"]))?;
    checked(android("zipalign").args(["-c", "-P", "16", "4", "aligned.apk"]))?;
    Ok(())
}

// Only callable on a newly compiled test fixture. Never accept an APK,
// keystore, password, package or output directory from the command line.
fn sign_fixture(dir: &Path, tools: &Tools) -> Result<()> {
    use std::io::Read;
    let mut random = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut random)?;
    fs::write(dir.join("password"), hex::encode(random))?;
    let command = |name: &Path| java_in(dir, name);
    checked(command(Path::new("keytool")).args([
        "-genkeypair",
        "-keystore",
        "fixture.p12",
        "-storetype",
        "PKCS12",
        "-storepass:file",
        "password",
        "-alias",
        "fixture",
        "-keyalg",
        "RSA",
        "-keysize",
        "2048",
        "-validity",
        "7",
        "-dname",
        "CN=Disposable Android UI Fixture",
    ]))?;
    let signer = tools.bt.join("apksigner");
    checked(command(&signer).args([
        "sign",
        "--ks",
        "fixture.p12",
        "--ks-key-alias",
        "fixture",
        "--ks-pass",
        "file:password",
        "--v4-signing-enabled",
        "false",
        "--out",
        "test.apk",
        "aligned.apk",
    ]))?;
    checked(command(&signer).args(["verify", "--verbose", "test.apk"]))?;
    checked(sdk(tools, dir, "zipalign").args(["-c", "4", "test.apk"]))?;
    Ok(())
}

pub fn fixtures(root: &Path, tools: &Tools, test_sign: bool) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let outputs = if test_sign {
        let outputs = tempfile::Builder::new()
            .prefix("mcbtodo-ui-test-")
            .tempdir()?;
        fs::set_permissions(outputs.path(), fs::Permissions::from_mode(0o700))?;
        Some(outputs)
    } else {
        None
    };
    let out = outputs
        .as_ref()
        .map_or(tools.target.as_path(), |d| d.path());
    fs::create_dir_all(out)?;
    for kind in ["ime", "notification"] {
        let src = root.join("tests").join(format!("{kind}-fixture"));
        let work = tempfile::Builder::new()
            .prefix("fixture-")
            .tempdir_in(out)?;
        let dir = work.path();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
        fs::create_dir(dir.join("classes"))?;
        let android = |name: &str| sdk(tools, dir, name);

        let mut link = android("aapt2");
        link.args(["link", "-I"])
            .arg(&tools.jar)
            .arg("--manifest")
            .arg(src.join("AndroidManifest.xml"))
            .args(["--version-code", "1", "-o", "base.apk", "--version-name"]);
        let sources = if kind == "ime" {
            checked(
                android("aapt2")
                    .args(["compile", "--dir"])
                    .arg(src.join("res"))
                    .args(["-o", "res.zip"]),
            )?;
            link.args(["1-test", "res.zip"]);
            vec![src.join("TestIme.java")]
        } else {
            link.arg("1");
            vec![
                src.join("GpuiActivity.java"),
                src.join("WorkProbe.java"),
                root.join("android/WorkNotifications.java"),
            ]
        };
        checked(&mut link)?;
        finish(tools, dir, sources, &["classes.dex".to_owned()])?;
        let manifest = output(android("aapt2").args([
            "dump",
            "xmltree",
            "--file",
            "AndroidManifest.xml",
            "aligned.apk",
        ]))?;
        if kind == "ime" {
            ensure!(
                manifest.contains("io.github.mcbsmartboy.mcbtodo.imefixture")
                    && manifest.contains("android.permission.BIND_INPUT_METHOD")
                    && manifest.contains("android.view.InputMethod")
                    && !manifest.contains("uses-permission"),
                "Unexpected IME manifest"
            );
        } else {
            ensure!(
                manifest.contains("io.github.mcbsmartboy.mcbtodo.desktop.notifications.fixture")
                    && manifest.contains("dev.gpui.mobile.WorkProbe")
                    && manifest.contains("android.permission.POST_NOTIFICATIONS"),
                "Unexpected notification probe manifest"
            );
        }
        let expected = if kind == "ime" {
            "io.github.mcbsmartboy.mcbtodo.imefixture"
        } else {
            "io.github.mcbsmartboy.mcbtodo.desktop.notifications.fixture"
        };
        let badging = output(android("aapt2").args(["dump", "badging", "aligned.apk"]))?;
        ensure!(
            badging.starts_with(&format!("package: name='{expected}' ")),
            "Unexpected test package"
        );
        if test_sign {
            sign_fixture(dir, tools)?;
            save(
                &dir.join("test.apk"),
                &out.join(format!("{kind}-fixture-test.apk")),
            )?;
        } else {
            save(
                &dir.join("aligned.apk"),
                &out.join(format!("{kind}-fixture-unsigned.apk")),
            )?;
        }
        work.close()?;
    }
    if let Some(outputs) = outputs {
        println!("Disposable UI fixtures in {}", outputs.keep().display());
    }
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
        let production = Identity::new("0.12.0", false)?;
        let lab = Identity::new("0.12.0", true)?;
        let manifest =
            "package: name='io.github.mcbsmartboy.mcbtodo' versionCode='5' versionName='0.12.0'
minSdkVersion:'26'
targetSdkVersion:'37'
launchable-activity: name='dev.gpui.mobile.UpgradeActivity'
native-code: 'arm64-v8a' 'x86_64'
uses-permission: name='android.permission.POST_NOTIFICATIONS'";
        production.verify(manifest)?;
        assert!(lab.verify(manifest).is_err());
        for (from, to) in [
            ("0.12.0", "0.2.1"),
            ("x86_64", "x86"),
            ("UpgradeActivity", "GpuiActivity"),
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
        assert!(Identity::new("0.12.0-rc", false).is_err());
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
