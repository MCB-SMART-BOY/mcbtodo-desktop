//! Build distro packages from the native desktop payload, never from a core checkout.
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    process::Command,
};

use anyhow::{Context, Result, ensure};
use walkdir::WalkDir;

use crate::{
    BuildInfo, FILES, arch, build_info, deb_arch, install, output, run, sha256, verify_elf,
};

pub(crate) const NAME: &str = "mcbtodo-desktop";
pub(crate) const BIN: &str = FILES[0];
pub(crate) const ENTRY: &str = "usr/share/applications/mcbtodo.desktop";
pub(crate) const ICON: &str = "usr/share/icons/hicolor/scalable/apps/mcbtodo.svg";
pub(crate) const REQUIRES: &str = "usr/share/doc/mcbtodo-desktop/requires.json";
pub(crate) const COPYRIGHT: &str = "usr/share/doc/mcbtodo-desktop/copyright";
pub(crate) const LICENSE: &str = "usr/share/licenses/mcbtodo-desktop/LICENSE";
const SUMMARY: &str = "Desktop client for mcbtodo workspaces";
const URL: &str = "https://github.com/MCB-SMART-BOY/mcbtodo-desktop";

/// Validate the entire tree before running the binary or copying anything from it.
/// With a reference root, also compare each regular file to the original payload.
pub(crate) fn check_tree(root: &Path, deb: bool, reference: Option<&Path>) -> Result<()> {
    ensure!(fs::symlink_metadata(root)?.is_dir(), "invalid stage root");
    let files = FILES.into_iter().chain(deb.then_some(COPYRIGHT));
    let mut expected = BTreeSet::new();
    for file in files {
        expected.extend(
            Path::new(file)
                .ancestors()
                .filter(|p| !p.as_os_str().is_empty()),
        );
    }
    for entry in WalkDir::new(root).min_depth(1).follow_links(false) {
        let entry = entry?;
        let path = entry.path();
        let relative = path.strip_prefix(root)?;
        ensure!(
            expected.remove(relative),
            "unexpected package path {}",
            path.display()
        );
        let meta = fs::symlink_metadata(path)?;
        let file =
            FILES.iter().any(|f| relative == Path::new(f)) || relative == Path::new(COPYRIGHT);
        let mode = if file && relative != Path::new(BIN) {
            0o644
        } else {
            0o755
        };
        ensure!(
            meta.mode() & 0o7777 == mode,
            "unexpected mode on {}",
            path.display()
        );
        if file {
            ensure!(
                meta.is_file() && meta.nlink() == 1,
                "expected unlinked regular file {}",
                path.display()
            );
            if let Some(original) = reference {
                ensure!(
                    sha256(&original.join(relative))? == sha256(path)?,
                    "packaging changed {}",
                    relative.display()
                );
            }
        } else {
            ensure!(meta.is_dir(), "expected directory {}", path.display());
        }
    }
    ensure!(expected.is_empty(), "missing package paths: {expected:?}");
    Ok(())
}

fn check_launcher(contents: &str) -> Result<()> {
    let mut section = "";
    let mut fields = BTreeSet::new();
    for line in contents.lines() {
        if line.starts_with('[') {
            section = line;
        } else {
            fields.insert((section, line));
        }
    }
    for field in [
        "Icon=mcbtodo",
        "Actions=Choose;",
        "Exec=/usr/bin/mcbtodo-desktop --setup",
        "TryExec=/usr/bin/mcbtodo-desktop",
    ] {
        ensure!(
            fields.contains(&("[Desktop Entry]", field)),
            "missing launcher field {field}"
        );
    }
    ensure!(
        fields.contains(&(
            "[Desktop Action Choose]",
            "Exec=/usr/bin/mcbtodo-desktop --choose"
        )),
        "missing workspace picker"
    );
    Ok(())
}

pub(crate) fn desktop_hashes(root: &Path) -> Result<Vec<String>> {
    FILES.iter().map(|path| sha256(&root.join(path))).collect()
}

pub(crate) fn verify_desktop(root: &Path, cpu: &str) -> Result<BuildInfo> {
    let binary = root.join(BIN);
    verify_elf(&binary, cpu)?;
    run(Command::new("desktop-file-validate").arg(root.join(ENTRY)))?;
    check_launcher(&fs::read_to_string(root.join(ENTRY))?)?;
    ensure!(
        fs::metadata(root.join(ICON))?.len() > 0,
        "empty desktop icon"
    );
    let info = build_info(&binary)?;
    let requirement: serde_json::Value = serde_json::from_reader(File::open(root.join(REQUIRES))?)?;
    ensure!(
        info.requirements() == requirement,
        "runtime requirement mismatches linked SDK"
    );
    ensure!(
        crate::probe(&binary, "--version")? == format!("{NAME} {}", info.version),
        "desktop version differs from build information"
    );
    Ok(info)
}

pub(crate) fn deb_field(file: &Path, key: &str) -> Result<String> {
    output(
        Command::new("dpkg-deb")
            .arg("-f")
            .arg(file)
            .arg(key)
            .env("LC_ALL", "C"),
    )
}

fn builder(program: &str, epoch: Option<u64>) -> Command {
    let mut cmd = Command::new(program);
    if let Some(epoch) = epoch {
        cmd.env("SOURCE_DATE_EPOCH", epoch.to_string());
    }
    cmd
}

fn build_deb(
    work: &Path,
    stage: &Path,
    file: &Path,
    cpu: &str,
    info: &BuildInfo,
    epoch: Option<u64>,
) -> Result<()> {
    let root = work.join("debian").join(NAME);
    let meta = root.join("DEBIAN");
    fs::create_dir_all(&meta)?;
    for relative in FILES {
        install(
            &stage.join(relative),
            &root.join(relative),
            if relative == BIN { 0o755 } else { 0o644 },
        )?;
    }
    install(&stage.join(LICENSE), &root.join(COPYRIGHT), 0o644)?;
    fs::write(
        work.join("debian/control"),
        format!("Source: {NAME}\n\nPackage: {NAME}\nArchitecture: any\n"),
    )?;
    let libs = output(
        Command::new("dpkg-shlibdeps")
            .current_dir(work)
            .arg("-O")
            .arg(format!("debian/{NAME}/{BIN}"))
            .env("LC_ALL", "C"),
    )?;
    let libs = libs
        .strip_prefix("shlibs:Depends=")
        .context("missing DEB shared libraries")?;
    ensure!(
        libs.contains("libc6 (>= ") && !libs.contains('\n'),
        "invalid Debian libc dependency"
    );
    let deps = format!(
        "{}, {libs}, libfontconfig1, libwayland-client0, libx11-6, libvulkan1, fonts-noto-core, fonts-noto-cjk",
        info.core_dependency()
    );
    // Installed-Size uses KiB. Count allocated 512-byte blocks as du -sk does.
    let mut blocks = 0_u64;
    for entry in WalkDir::new(&root) {
        let entry = entry?;
        if entry.file_type().is_dir() {
            fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o755))?;
        }
        blocks += fs::symlink_metadata(entry.path())?.blocks();
    }
    let size = blocks.div_ceil(2);
    let version = format!("{}-1", info.version);
    let control = format!(
        "Package: {NAME}
Version: {version}
Architecture: {cpu}
Section: utils
Priority: optional
Maintainer: MCB-SMART-BOY <2720838051@qq.com>
Homepage: {URL}
Installed-Size: {size}
Depends: {deps}
Recommends: mesa-vulkan-drivers | vulkan-icd
Description: {SUMMARY}
 Includes the graphical client, launcher, icon and documentation.
"
    );
    fs::write(meta.join("control"), control)?;
    run(builder("dpkg-deb", epoch)
        .args(["--root-owner-group", "-Zzstd", "-z8", "--build"])
        .arg(&root)
        .arg(file))?;
    for (key, expected) in [
        ("Package", NAME),
        ("Version", &version),
        ("Architecture", cpu),
        ("Depends", &deps),
    ] {
        ensure!(deb_field(file, key)? == expected, "wrong DEB {key}");
    }
    let unpacked = work.join("deb-check");
    run(Command::new("dpkg-deb").arg("-x").arg(file).arg(&unpacked))?;
    check_tree(&unpacked, true, Some(&root))
}

/// Keep the build and the query database private, including on machines with a system RPM database.
pub(crate) fn rpm(work: &Path) -> Command {
    let mut cmd = Command::new("rpm");
    cmd.current_dir(work)
        .env("HOME", work)
        .env("LC_ALL", "C")
        .arg("--dbpath")
        .arg(work.join("rpmdb"));
    cmd
}

pub(crate) fn rpmbuild(work: &Path, spec: &str, epoch: Option<u64>) -> Result<()> {
    let top = work.to_str().context("non-UTF-8 RPM build directory")?;
    ensure!(
        top.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/._-".contains(&c)),
        "RPM build requires a simple temporary directory path"
    );
    run(builder("rpmbuild", epoch)
        .current_dir(work)
        .env("HOME", work)
        .env("LC_ALL", "C")
        .arg("--define")
        .arg(format!("_topdir {top}"))
        .arg("--define")
        .arg(format!("_dbpath {top}/rpmdb"))
        .args(["-bb", spec]))
}

fn build_rpm(
    work: &Path,
    stage: &Path,
    file: &Path,
    cpu: &str,
    info: &BuildInfo,
    epoch: Option<u64>,
) -> Result<()> {
    let version = &info.version;
    let core = info.core_dependency();
    // Use the same verified ELF and leave automatic runtime dependency extraction enabled.
    let spec = format!("%global debug_package %{{nil}}
%global _build_id_links none
%global __os_install_post %{{nil}}
%global _binary_payload w8.zstdio
Name: {NAME}
Version: {version}
Release: 1
Summary: {SUMMARY}
License: Apache-2.0
URL: {URL}
Requires: {core}
Requires: libfontconfig.so.1()(64bit), libwayland-client.so.0()(64bit), libX11.so.6()(64bit), libvulkan.so.1()(64bit)
Requires: font(notosans), font(notosanscjksc)

%description
{SUMMARY}

%install
mkdir -p \"%{{buildroot}}\"
cp -a \"%{{_topdir}}/debian/{NAME}/usr\" \"%{{buildroot}}/\"
rm \"%{{buildroot}}/{COPYRIGHT}\"

%files
%defattr(-,root,root,-)
/{BIN}
/{ENTRY}
/{ICON}
/usr/share/doc/{NAME}
%license /usr/share/licenses/{NAME}
");
    fs::write(work.join("desktop.spec"), spec)?;
    rpmbuild(work, "desktop.spec", epoch)?;
    let identity = output(
        rpm(work)
            .args(["-qp", "--qf", "%{NAME} %{VERSION}-%{RELEASE} %{ARCH}"])
            .arg(file),
    )?;
    ensure!(
        identity == format!("{NAME} {version}-1 {cpu}"),
        "wrong RPM metadata"
    );
    let deps = output(rpm(work).arg("-qpR").arg(file))?;
    ensure!(
        deps.lines()
            .filter(|line| line.starts_with("mcbtodo"))
            .eq([core.as_str()]),
        "wrong RPM core dependency"
    );
    ensure!(
        deps.contains("libc.so.6(GLIBC_"),
        "missing RPM libc dependency"
    );
    let unpacked = work.join("rpm-check");
    fs::create_dir(&unpacked)?;
    let cpio = work.join("payload.cpio");
    run(Command::new("rpm2cpio")
        .arg(file)
        .stdout(File::create(&cpio)?))?;
    run(Command::new("cpio")
        .current_dir(&unpacked)
        .args(["-idm", "--no-absolute-filenames"])
        .stdin(File::open(cpio)?))?;
    check_tree(&unpacked, false, Some(stage))
}

fn export(src: &Path, dst: &Path) -> Result<()> {
    let mut source = File::open(src)?;
    let mut target =
        File::create_new(dst).with_context(|| format!("creating {}", dst.display()))?;
    io::copy(&mut source, &mut target)?;
    target.set_permissions(fs::Permissions::from_mode(0o644))?;
    Ok(())
}

pub fn package(stage: &Path, out: &Path, epoch: Option<u64>) -> Result<()> {
    let stage = stage.canonicalize()?;
    let out = out.canonicalize()?;
    ensure!(
        stage.is_dir() && out.is_dir(),
        "expected existing staging and output directories"
    );
    check_tree(&stage, false, None)?;
    let cpu = arch()?;
    let deb_cpu = deb_arch(cpu)?;
    let info = verify_desktop(&stage, cpu)?;
    let deb = format!("{NAME}_{}-1_{deb_cpu}.deb", info.version);
    let rpm = format!("{NAME}-{}-1.{cpu}.rpm", info.version);
    for path in [out.join(&deb), out.join(&rpm)] {
        ensure!(
            path.symlink_metadata().is_err(),
            "refusing to overwrite {}",
            path.display()
        );
    }
    let work = tempfile::tempdir()?;
    let root = work.path().canonicalize()?;
    let deb_file = root.join(&deb);
    let rpm_file = root.join("RPMS").join(cpu).join(&rpm);
    build_deb(&root, &stage, &deb_file, deb_cpu, &info, epoch)?;
    build_rpm(&root, &stage, &rpm_file, cpu, &info, epoch)?;
    export(&deb_file, &out.join(deb))?;
    export(&rpm_file, &out.join(rpm))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn stage() -> Result<tempfile::TempDir> {
        let root = tempfile::tempdir()?;
        for relative in FILES {
            let path = root.path().join(relative);
            fs::create_dir_all(path.parent().unwrap())?;
            fs::write(&path, b"fixture")?;
            fs::set_permissions(
                path,
                fs::Permissions::from_mode(if relative == BIN { 0o755 } else { 0o644 }),
            )?;
        }
        for entry in WalkDir::new(root.path()).min_depth(1) {
            let entry = entry?;
            if entry.file_type().is_dir() {
                fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o755))?;
            }
        }
        check_tree(root.path(), false, None)?;
        Ok(root)
    }

    #[test]
    fn rejects_extra_runtime_and_wrong_file_modes() -> Result<()> {
        let root = stage()?;
        let core = root.path().join("usr/bin/mcbtodo");
        fs::write(&core, b"unexpected")?;
        assert!(check_tree(root.path(), false, None).is_err());
        fs::remove_file(core)?;
        fs::set_permissions(root.path().join(BIN), fs::Permissions::from_mode(0o644))?;
        assert!(check_tree(root.path(), false, None).is_err());
        Ok(())
    }

    #[test]
    fn rejects_hard_links_symlinks_and_missing_files() -> Result<()> {
        let root = stage()?;
        let icon = root.path().join(ICON);
        fs::remove_file(&icon)?;
        assert!(check_tree(root.path(), false, None).is_err());
        fs::hard_link(root.path().join(ENTRY), &icon)?;
        assert!(check_tree(root.path(), false, None).is_err());
        fs::remove_file(&icon)?;
        symlink(root.path().join(ENTRY), icon)?;
        assert!(check_tree(root.path(), false, None).is_err());
        Ok(())
    }

    #[test]
    fn unpacked_files_must_match_and_only_deb_adds_copyright() -> Result<()> {
        let original = stage()?;
        let copy = stage()?;
        check_tree(copy.path(), false, Some(original.path()))?;
        fs::write(copy.path().join(BIN), b"modified")?;
        assert!(check_tree(copy.path(), false, Some(original.path())).is_err());
        install(
            &copy.path().join(LICENSE),
            &copy.path().join(COPYRIGHT),
            0o644,
        )?;
        assert!(check_tree(copy.path(), false, None).is_err());
        check_tree(copy.path(), true, None)?;
        Ok(())
    }

    #[test]
    fn checks_actions_in_the_right_sections() {
        let launcher = include_str!("../../distro/mcbtodo.desktop");
        check_launcher(launcher).unwrap();
        assert!(
            check_launcher(&launcher.replace("Desktop Action Choose", "Desktop Action Other"))
                .is_err()
        );
    }
}
