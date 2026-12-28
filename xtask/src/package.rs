//! Build only the exact tagged Desktop sources. The runtime is a GUI test input.
use crate::{BuildInfo, FILES, arch, install, output, release, run, sdk, system};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, write::GzEncoder};
use serde_json::Value;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader},
    path::{Path, PathBuf},
    process::Command,
};

// Cargo's encoded flags keep a directory containing spaces in one argument.
// Map specific roots last since rustc uses the last matching prefix.
fn release_flags(root: &Path, target: &Path) -> Result<String> {
    let mut flags = Vec::new();
    let mut map = |path: &Path, public: &str| -> Result<()> {
        let path = path.to_str().context("non-UTF8 release directory")?;
        ensure!(!path.contains('\x1f'), "invalid release directory");
        flags.push(format!("--remap-path-prefix={path}={public}"));
        Ok(())
    };
    for (name, public) in [
        ("HOME", "/build/home"),
        ("RUSTUP_HOME", "/build/rustup"),
        ("CARGO_HOME", "/build/cargo"),
    ] {
        if let Some(dir) = std::env::var_os(name).map(PathBuf::from)
            && dir.is_absolute()
        {
            map(&dir, public)?;
        }
    }
    map(root, "/build/mcbtodo-desktop")?;
    map(target, "/build/target")?;
    Ok(flags.join("\x1f"))
}

#[test]
fn release_flags_keep_paths_separate_and_map_both_directories() -> Result<()> {
    let out = Path::new("/private/build output");
    let flags = release_flags(Path::new("/private/work tree"), out)?;
    let mut args = flags.rsplit('\x1f');
    assert_eq!(
        args.next(),
        Some("--remap-path-prefix=/private/build output=/build/target")
    );
    assert_eq!(
        args.next(),
        Some("--remap-path-prefix=/private/work tree=/build/mcbtodo-desktop")
    );
    assert!(release_flags(Path::new("/private/one\x1f--cfg"), out).is_err());
    Ok(())
}

fn compile(root: &Path, release_target: Option<(&Path, u64)>) -> Result<PathBuf> {
    let log = tempfile::tempfile()?;
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root)
        .args([
            "build",
            "--locked",
            "--bin",
            system::NAME,
            "--message-format=json-render-diagnostics",
        ])
        .stdout(log.try_clone()?);
    if let Some((target, epoch)) = release_target {
        cmd.env("SOURCE_DATE_EPOCH", epoch.to_string())
            .arg("--release")
            .arg("--target-dir")
            .arg(target);
        for (key, _) in std::env::vars_os() {
            let name = key.to_string_lossy();
            if name.ends_with("RUSTFLAGS")
                || name.starts_with("CARGO_PROFILE_RELEASE_")
                || name.ends_with("RUSTC_WRAPPER")
                || name.ends_with("RUSTC_WORKSPACE_WRAPPER")
                || matches!(
                    &*name,
                    "CARGO_BUILD_TARGET" | "CARGO_BUILD_BUILD_DIR" | "CARGO_INCREMENTAL"
                )
            {
                cmd.env_remove(&key);
            }
        }
        cmd.env("CARGO_ENCODED_RUSTFLAGS", release_flags(root, target)?);
    }
    run(&mut cmd)?;
    let mut reader = BufReader::new(log);
    io::Seek::rewind(&mut reader)?;
    for line in reader.lines() {
        let message: Value = serde_json::from_str(&line?)?;
        if message["reason"] != "compiler-artifact" || message["target"]["name"] != system::NAME {
            continue;
        }
        let Some(exe) = message["executable"].as_str() else {
            continue;
        };
        // Check the binary target Cargo actually built, not only its manifest.
        let features: Vec<String> = serde_json::from_value(message["features"].clone())?;
        sdk::check_desktop_features(&features)?;
        if let Some((target, _)) = release_target {
            let profile = &message["profile"];
            ensure!(
                Path::new(exe) == target.join("release").join(system::NAME)
                    && profile["opt_level"] == "3"
                    && profile["test"] == false
                    && profile["debug_assertions"] == false
                    && message["fresh"] == false,
                "expected a fresh native optimized release build"
            );
        }
        return Ok(PathBuf::from(exe));
    }
    anyhow::bail!("Cargo did not produce mcbtodo-desktop")
}

pub fn build_debug(root: &Path) -> Result<PathBuf> {
    compile(root, None)
}

pub fn git(root: &Path, args: &[&str]) -> Result<String> {
    output(Command::new("git").current_dir(root).args(args))
}

pub fn tagged_source(root: &Path, version: &str, commit: &str, file: &Path) -> Result<()> {
    let raw = tempfile::tempfile()?;
    run(Command::new("git")
        .current_dir(root)
        .args([
            "archive",
            "--format=tar",
            &format!("--prefix=mcbtodo-desktop-{version}/"),
            commit,
        ])
        .stdout(raw.try_clone()?))?;
    let mut raw = raw;
    io::Seek::rewind(&mut raw)?;
    let mut gzip = GzEncoder::new(File::create_new(file)?, Compression::default());
    io::copy(&mut raw, &mut gzip)?;
    gzip.finish()?;
    Ok(())
}

pub(crate) fn stage(root: &Path, binary: &Path, dst: &Path, info: &BuildInfo) -> Result<()> {
    install(binary, &dst.join(system::BIN), 0o755)?;
    for (input, target) in [
        ("distro/mcbtodo.desktop", system::ENTRY),
        ("distro/mcbtodo.svg", system::ICON),
        (
            "distro/README-linux.md",
            "usr/share/doc/mcbtodo-desktop/README.md",
        ),
        ("LICENSE", system::LICENSE),
        (
            "THIRD-PARTY-NOTICES.md",
            "usr/share/licenses/mcbtodo-desktop/third-party-notices.md",
        ),
    ] {
        install(&root.join(input), &dst.join(target), 0o644)?;
    }
    let requirements = serde_json::to_string_pretty(&info.requirements())?;
    fs::write(dst.join(system::REQUIRES), format!("{requirements}\n"))?;
    Ok(())
}

fn archive(stage: &Path, out: &Path, epoch: u64) -> Result<()> {
    let gzip = GzEncoder::new(File::create_new(out)?, Compression::default());
    let mut tar = tar::Builder::new(gzip);
    for path in FILES {
        let mut input = File::open(stage.join(path))?;
        let mut header = tar::Header::new_gnu();
        header.set_size(input.metadata()?.len());
        header.set_mode(if path == system::BIN { 0o755 } else { 0o644 });
        header.set_mtime(epoch);
        header.set_uid(0);
        header.set_gid(0);
        tar.append_data(&mut header, path, &mut input)?;
    }
    tar.into_inner()?.finish()?;
    Ok(())
}

fn clean_tag(root: &Path, tag: &str, commit: &str) -> Result<()> {
    ensure!(
        git(root, &["status", "--porcelain", "--untracked-files=all"])?.is_empty(),
        "package needs a clean checkout"
    );
    ensure!(
        git(root, &["rev-parse", "HEAD"])? == commit
            && git(root, &["rev-parse", &format!("refs/tags/{tag}^{{commit}}")])? == commit,
        "HEAD must match the desktop tag {tag}"
    );
    Ok(())
}

pub fn build(root: &Path, out: &Path) -> Result<()> {
    ensure!(
        !out.try_exists()? && !out.is_symlink(),
        "output already exists: {}",
        out.display()
    );
    let cpu = arch()?;
    let host = output(Command::new("rustc").arg("-vV"))?;
    ensure!(
        host.lines()
            .any(|l| l == format!("host: {cpu}-unknown-linux-gnu")),
        "native GNU Linux compiler required"
    );
    let version = sdk::expected(root)?.version;
    let commit = git(root, &["rev-parse", "HEAD"])?;
    let tag = format!("v{version}");
    if let Ok(reference) = std::env::var("GITHUB_REF")
        && reference.starts_with("refs/tags/")
    {
        ensure!(
            reference == format!("refs/tags/{tag}"),
            "CI tag differs from Desktop version"
        );
    }
    clean_tag(root, &tag, &commit)?;
    let epoch = git(root, &["show", "-s", "--format=%ct", &commit])?.parse()?;
    // Place the heavy build outside the checkout and the (possibly tracked) output directory.
    let workspace = tempfile::tempdir()?;
    let work = workspace.path();
    let dist = work.join("dist");
    fs::create_dir(&dist)?;
    let source = dist.join(release::source_name(&version));
    tagged_source(root, &version, &commit, &source)?;
    let src = release::unpack_source(&source, work, &version)?;
    sdk::expected(&src)?;
    let binary = compile(&src, Some((&work.join("target"), epoch)))?;
    let info = sdk::check(&src, &binary)?;
    ensure!(info.version == version, "wrong compiled version");
    let staged = work.join("stage");
    stage(&src, &binary, &staged, &info)?;
    system::package(&staged, &dist, Some(epoch))?;
    let bundle = dist.join(release::tar_name(cpu));
    archive(&staged, &bundle, epoch)?;
    let extracted = work.join("extracted");
    release::unpack_desktop(&bundle, &extracted, cpu)?;
    system::check_tree(&extracted, false, Some(&staged))?;
    crate::probe(&extracted.join(system::BIN), "--help")?;
    release::write_record(&dist, &info, cpu, &commit, &binary)?;
    clean_tag(root, &tag, &commit)?;
    crate::new_output(out, |dst| {
        for entry in fs::read_dir(&dist)? {
            let entry = entry?;
            fs::copy(entry.path(), dst.join(entry.file_name()))?;
        }
        Ok(())
    })
}

fn runtime(
    fixture: crate::CoreFixture,
    dir: &Path,
    ipc: u16,
    contract: &str,
    cpu: &str,
    local: Option<&Path>,
) -> Result<()> {
    let name = format!("mcbtodo-linux-{cpu}.tar.gz");
    fs::create_dir_all(dir)?;
    let file = fixture.fetch(dir, &name, local)?;
    let bin = dir.join("usr/bin/mcbtodo");
    fs::create_dir_all(bin.parent().unwrap())?;
    let mut archive = release::open_tar(&file)?;
    for entry in archive.entries()? {
        let mut item = entry?;
        if item.path()?.as_ref() == Path::new("usr/bin/mcbtodo") {
            ensure!(
                item.header().entry_type().is_file() && !bin.exists(),
                "invalid core file"
            );
            item.unpack(&bin)?;
        }
    }
    release::finish_tar(archive)?;
    crate::check_core(&bin, ipc, contract, Some(&fixture.version))
}

pub fn gui(
    root: &Path,
    archive: Option<&Path>,
    core_archive: Option<&Path>,
    runtime_dir: Option<&Path>,
) -> Result<()> {
    crate::runner::check()?;
    let cpu = arch()?;
    let work = tempfile::tempdir()?;
    let mut cmd = Command::new("cargo");
    cmd.current_dir(root).args([
        "test",
        "--locked",
        "--test",
        "gui",
        "--",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
        "--skip",
        "native_models",
        "--skip",
        "measure_frames",
    ]);
    // A second archive is an opt-in integration fixture, never a CI credential.
    // The synthetic, in-workspace Vault journey always runs.
    cmd.args(["--skip", "linked_source_via_service"]);
    let desktop = if let Some(bundle) = archive {
        let extracted = work.path().join("desktop");
        release::unpack_desktop(bundle, &extracted, cpu)?;
        extracted.join(system::BIN)
    } else {
        build_debug(root)?
    };
    // --runtime-dir selects a core process. The SDK compiled into Desktop
    // still comes from the same locked registry graph as the packaged app.
    let info = sdk::check(root, &desktop)?;
    let dir = if let Some(dir) = runtime_dir {
        let dir = dir.canonicalize()?;
        crate::check_core(
            &dir.join("mcbtodo"),
            info.workspace_ipc,
            &info.workspace_contract,
            None,
        )?;
        dir
    } else {
        runtime(
            crate::CoreFixture::read(root)?,
            work.path(),
            info.workspace_ipc,
            &info.workspace_contract,
            cpu,
            core_archive,
        )
        .context("fetching the test core")?;
        work.path().join("usr/bin")
    };
    run(cmd
        .env("MCB_RUNTIME_DIR", dir)
        .env("MCB_TEST_DESKTOP_BINARY", desktop))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sha256;

    fn fixture(dir: &Path) -> Result<PathBuf> {
        let stage = dir.join("stage");
        // A minimal ELF64 header and program header. Never execute this fixture.
        let mut elf = [0_u8; 64 + 56];
        elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
        elf[16] = 3;
        elf[18] = 183;
        elf[20] = 1;
        elf[32] = 64;
        elf[52] = 64;
        elf[54] = 56;
        elf[56] = 1;
        elf[64] = 1;
        for relative in FILES {
            let file = stage.join(relative);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(
                &file,
                if relative == system::BIN {
                    &elf[..]
                } else {
                    b"data"
                },
            )?;
        }
        Ok(stage)
    }

    #[test]
    fn linux_guide_works_without_the_source_tree() -> Result<()> {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let work = tempfile::tempdir()?;
        let fake = fixture(work.path())?;
        let target = work.path().join("payload");
        let core = crate::CoreFixture::read(root)?;
        let manifest = fs::read_to_string(root.join("Cargo.toml"))?.parse::<toml::Table>()?;
        let info = BuildInfo {
            version: manifest["package"]["version"].as_str().unwrap().into(),
            sdk: "fixture".into(),
            workspace_ipc: 1,
            workspace_contract: "fixture".into(),
        };
        stage(root, &fake.join(system::BIN), &target, &info)?;
        let tar = work.path().join("desktop.tar.gz");
        archive(&target, &tar, 42)?;
        let unpacked = work.path().join("unpacked");
        release::unpack_desktop(&tar, &unpacked, "aarch64")?;
        let text = fs::read_to_string(unpacked.join("usr/share/doc/mcbtodo-desktop/README.md"))?;
        assert!(!text.contains("<img") && !text.contains("!["));
        for link in text.split("](").skip(1) {
            assert!(link.starts_with("https://"), "link depends on a checkout");
        }
        assert!(text.contains(&format!("mcbtodo-desktop/blob/v{}/", info.version)));
        assert!(text.contains(&format!("mcbtodo/releases/tag/v{}", core.version)));
        assert!(text.contains("./usr/bin/mcbtodo-desktop --choose"));
        Ok(())
    }

    #[test]
    fn archive_is_reproducible_and_rejects_the_wrong_architecture() -> Result<()> {
        let work = tempfile::tempdir()?;
        let dir = work.path();
        let stage = fixture(dir)?;
        let first = dir.join("first.tar.gz");
        let second = dir.join("second.tar.gz");
        archive(&stage, &first, 42)?;
        archive(&stage, &second, 42)?;
        assert_eq!(sha256(&first)?, sha256(&second)?);
        let extracted = dir.join("ok");
        release::unpack_desktop(&first, &extracted, "aarch64")?;
        system::check_tree(&extracted, false, Some(&stage))?;
        assert!(release::unpack_desktop(&first, &dir.join("wrong"), "x86_64").is_err());
        Ok(())
    }

    #[test]
    fn rejects_incomplete_elf_headers_and_segments() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bin = fixture(dir.path())?.join(system::BIN);
        let bytes = fs::read(&bin)?;
        for length in [20, 63, 64, 119] {
            fs::write(&bin, &bytes[..length])?;
            assert!(
                crate::verify_elf(&bin, "aarch64").is_err(),
                "accepted {length} bytes"
            );
        }
        Ok(())
    }

    #[test]
    fn rejects_missing_gzip_trailer() -> Result<()> {
        let work = tempfile::tempdir()?;
        let dir = work.path();
        let file = dir.join("truncated.tar.gz");
        archive(&fixture(dir)?, &file, 42)?;
        let size = fs::metadata(&file)?.len();
        File::options().write(true).open(&file)?.set_len(size - 4)?;
        assert!(release::unpack_desktop(&file, &dir.join("out"), "aarch64").is_err());
        Ok(())
    }

    #[test]
    fn rejects_content_after_tar_end() -> Result<()> {
        let work = tempfile::tempdir()?;
        let dir = work.path();
        let file = dir.join("joined.tar.gz");
        archive(&fixture(dir)?, &file, 42)?;
        let mut data = fs::read(&file)?;
        data.extend_from_within(..);
        fs::write(&file, data)?;
        assert!(release::unpack_desktop(&file, &dir.join("out"), "aarch64").is_err());
        Ok(())
    }

    #[test]
    fn reject_unpinned_core_before_extracting() -> Result<()> {
        let work = tempfile::tempdir()?;
        let dir = work.path();
        let tests = dir.join("tests");
        fs::create_dir(&tests)?;
        let mut pin: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/core-release.json"))?;
        pin["sha256"]["mcbtodo-linux-aarch64.tar.gz"] = "wrong checksum".into();
        fs::write(tests.join("core-release.json"), pin.to_string())?;
        let local = dir.join("input");
        fs::write(&local, "not a release")?;
        let err = runtime(
            crate::CoreFixture::read(dir)?,
            dir,
            12,
            "test",
            "aarch64",
            Some(&local),
        )
        .unwrap_err();
        assert!(err.to_string().contains("checksum"));
        assert!(!dir.join("usr").exists());
        Ok(())
    }
}
