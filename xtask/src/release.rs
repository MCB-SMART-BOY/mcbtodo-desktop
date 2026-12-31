//! One release contract for native builds, Arch recipes and the tag workflow.
use crate::system::{BIN, NAME, REQUIRES};
use crate::{
    BuildInfo, FILES, deb_arch, new_output, package, run, save_digest, sdk, sha256, system,
    verified, verify_elf,
};
use anyhow::{Context, Result, ensure};
use flate2::read::MultiGzDecoder;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::Read,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
mod native;

const REPO: &str = "MCB-SMART-BOY/mcbtodo-desktop";

fn arches(platform: &'static str) -> impl Iterator<Item = &'static str> {
    crate::TARGETS
        .into_iter()
        .filter_map(move |(os, cpu)| (os == platform).then_some(cpu))
}

type Hashes = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Provenance {
    repository: String,
    commit: String,
    tag: String,
    platform: String,
    profile: String,
    version: String,
    sdk: String,
    workspace_ipc: u16,
    workspace_contract: String,
    binary_sha256: Hashes,
    asset_sha256: Hashes,
}

pub fn source_name(v: &str) -> String {
    format!("{NAME}-{v}-source.tar.gz")
}
pub fn tar_name(cpu: &str) -> String {
    format!("{NAME}-linux-{cpu}.tar.gz")
}
fn record(cpu: &str) -> String {
    format!("provenance-desktop-linux-{cpu}.json")
}
fn assets(version: &str, cpu: &str) -> Result<[String; 4]> {
    let deb = deb_arch(cpu)?;
    Ok([
        source_name(version),
        tar_name(cpu),
        format!("{NAME}_{version}-1_{deb}.deb"),
        format!("{NAME}-{version}-1.{cpu}.rpm"),
    ])
}

pub fn write_record(
    dir: &Path,
    info: &BuildInfo,
    cpu: &str,
    commit: &str,
    binary: &Path,
) -> Result<()> {
    let mut hashes = Hashes::new();
    for name in assets(&info.version, cpu)? {
        let hash = save_digest(dir, &name)?;
        hashes.insert(name, hash);
    }
    let provenance = Provenance {
        repository: REPO.into(),
        commit: commit.into(),
        tag: format!("v{}", info.version),
        platform: format!("linux-{cpu}"),
        profile: "release".into(),
        version: info.version.clone(),
        sdk: info.sdk.clone(),
        workspace_ipc: info.workspace_ipc,
        workspace_contract: info.workspace_contract.clone(),
        binary_sha256: Hashes::from([(NAME.into(), sha256(binary)?)]),
        asset_sha256: hashes,
    };
    let name = record(cpu);
    fs::write(dir.join(&name), serde_json::to_vec_pretty(&provenance)?)?;
    save_digest(dir, &name)?;
    Ok(())
}

type Tar = tar::Archive<MultiGzDecoder<File>>;

pub fn open_tar(file: &Path) -> Result<Tar> {
    Ok(tar::Archive::new(MultiGzDecoder::new(File::open(file)?)))
}

// tar stops at the first zero block. Read through the gzip trailer to validate
// its CRC and reject unexpected content in any following compressed member.
pub fn finish_tar(archive: Tar) -> Result<()> {
    let mut decoder = archive.into_inner();
    let mut tail = [0; 8192];
    loop {
        let n = decoder.read(&mut tail)?;
        if n == 0 {
            return Ok(());
        }
        ensure!(
            tail[..n].iter().all(|&b| b == 0),
            "unexpected data after tar end"
        );
    }
}

pub fn unpack_source(file: &Path, dir: &Path, version: &str) -> Result<PathBuf> {
    let mut archive = open_tar(file)?;
    archive.unpack(dir)?;
    finish_tar(archive)?;
    Ok(dir.join(format!("{NAME}-{version}")))
}

pub fn unpack_desktop(file: &Path, dir: &Path, cpu: &str) -> Result<()> {
    let mut archive = open_tar(file)?;
    let mut files = BTreeSet::from(FILES);
    fs::create_dir(dir)?;
    for item in archive.entries()? {
        let mut entry = item?;
        let path = entry.path()?.into_owned();
        let kind = entry.header().entry_type();
        if kind.is_dir() && FILES.iter().any(|p| Path::new(p).starts_with(&path)) {
            ensure!(
                entry.header().mode()? == 0o755,
                "invalid directory permissions"
            );
            continue;
        }
        ensure!(
            kind.is_file() && files.remove(path.to_str().context("non-UTF8 payload path")?),
            "unexpected or duplicate payload member {}",
            path.display()
        );
        ensure!(entry.unpack_in(dir)?, "bad payload member");
    }
    finish_tar(archive)?;
    ensure!(files.is_empty(), "missing desktop files: {files:?}");
    // Only files are extracted. Give their implicit parents a fixed mode regardless of umask.
    for entry in walkdir::WalkDir::new(dir).min_depth(1) {
        let entry = entry?;
        if entry.file_type().is_dir() {
            fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o755))?;
        }
    }
    system::check_tree(dir, false, None)?;
    verify_elf(&dir.join(BIN), cpu)
}

// The archive may have been compressed by a different gzip. Compare the Git tar bytes.
fn source_tree(
    root: &Path,
    work: &Path,
    dist: &Path,
    version: &str,
    commit: &str,
) -> Result<PathBuf> {
    let name = source_name(version);
    let source = dist.join(name);
    let tar = work.join("expected.tar");
    run(Command::new("git")
        .current_dir(root)
        .args([
            "archive",
            "--format=tar",
            &format!("--prefix={NAME}-{version}/"),
            commit,
        ])
        .stdout(File::create_new(&tar)?))?;
    ensure!(
        crate::digest(MultiGzDecoder::new(File::open(&source)?))? == sha256(&tar)?,
        "source does not match tag v{version}"
    );
    tar::Archive::new(File::open(tar)?).unpack(work)?;
    Ok(work.join(format!("{NAME}-{version}")))
}

pub struct Verified {
    pub info: BuildInfo,
    pub source: String,
    pub binaries: BTreeMap<&'static str, String>,
}

pub fn verify_archives(root: &Path, dist: &Path) -> Result<Verified> {
    let work = tempfile::tempdir()?;
    let version = sdk::expected(root)?.version;
    let tag = format!("v{version}");
    let commit = package::git(
        root,
        &[
            "rev-parse",
            "--verify",
            &format!("refs/tags/{tag}^{{commit}}"),
        ],
    )?;
    let source = source_name(&version);
    let downloads = crate::release_files::Local::open(dist, REPO, &tag, &commit)?;
    let src_hash = downloads.digest(&source)?;
    let src = source_tree(root, work.path(), dist, &version, &commit)?;
    let expected = sdk::expected(&src)?;
    ensure!(
        expected.version == version,
        "source version does not match tag"
    );
    let mut binaries = BTreeMap::new();
    let mut paired = None;
    for cpu in arches("linux") {
        let archive = tar_name(cpu);
        let hash = downloads.digest(&archive)?;
        let filename = record(cpu);
        let provenance: Provenance = serde_json::from_str(&downloads.record(&filename)?)?;
        let stage = work.path().join(cpu);
        unpack_desktop(&dist.join(&archive), &stage, cpu)?;
        let info = BuildInfo {
            version: version.clone(),
            sdk: expected.sdk.clone(),
            workspace_ipc: provenance.workspace_ipc,
            workspace_contract: provenance.workspace_contract.clone(),
        };
        info.validate()?;
        let req: serde_json::Value = serde_json::from_reader(File::open(stage.join(REQUIRES))?)?;
        ensure!(
            provenance.repository == REPO
                && provenance.commit == commit
                && provenance.tag == tag
                && provenance.profile == "release"
                && provenance.platform == format!("linux-{cpu}")
                && provenance.version == info.version
                && provenance.sdk == info.sdk
                && req == info.requirements()
                && provenance.asset_sha256.get(&archive) == Some(&hash)
                && provenance.asset_sha256.get(&source) == Some(&src_hash)
                && provenance.binary_sha256
                    == Hashes::from([(NAME.into(), sha256(&stage.join(BIN))?)]),
            "desktop provenance or runtime mismatch for {cpu}"
        );
        ensure!(
            paired.as_ref().is_none_or(|p| p == &info),
            "architectures disagree on runtime"
        );
        binaries.insert(cpu, hash);
        paired = Some(info);
    }
    Ok(Verified {
        info: paired.context("no native desktop builds")?,
        source: src_hash,
        binaries,
    })
}

fn collect(builds: &Path, dist: &Path, version: &str) -> Result<BTreeSet<String>> {
    let mut all = BTreeSet::new();
    for cpu in arches("linux") {
        let dir = builds.join(format!("desktop-{cpu}"));
        let files = assets(version, cpu)?;
        let names: BTreeSet<String> = files
            .iter()
            .cloned()
            .chain([record(cpu)])
            .flat_map(|name| [format!("{name}.sha256"), name])
            .collect();
        let found = fs::read_dir(&dir)?
            .map(|entry| {
                entry?
                    .file_name()
                    .into_string()
                    .map_err(|_| anyhow::anyhow!("invalid asset name"))
            })
            .collect::<Result<BTreeSet<_>>>()?;
        ensure!(found == names, "unexpected or missing {cpu} release assets");
        for name in names {
            let input = dir.join(&name);
            let target = dist.join(&name);
            ensure!(
                input.symlink_metadata()?.is_file(),
                "expected a regular asset"
            );
            if all.insert(name.clone()) {
                fs::copy(input, target)?;
            } else {
                ensure!(
                    sha256(&input)? == sha256(&target)?,
                    "builds disagree on {name}"
                );
            }
        }
        verified(dist, &record(cpu))?;
        let meta: Provenance = serde_json::from_reader(File::open(dist.join(record(cpu)))?)?;
        ensure!(
            meta.asset_sha256.len() == files.len(),
            "unexpected asset count"
        );
        for name in files {
            ensure!(
                meta.asset_sha256.get(&name) == Some(&verified(dist, &name)?),
                "unverified release file {name}"
            );
        }
    }
    Ok(all)
}

fn check_builds(builds: &Path) -> Result<()> {
    let mut expected = BTreeSet::from(crate::TARGETS.map(|(os, cpu)| {
        if os == "linux" {
            format!("desktop-{cpu}")
        } else {
            format!("desktop-{os}-{cpu}")
        }
    }));
    for entry in fs::read_dir(builds)? {
        let entry = entry?;
        ensure!(
            entry.file_type()?.is_dir()
                && expected.remove(entry.file_name().to_string_lossy().as_ref()),
            "unexpected release input {:?}",
            entry.file_name()
        );
    }
    ensure!(expected.is_empty(), "missing release inputs: {expected:?}");
    Ok(())
}

pub fn assemble(root: &Path, builds: &Path, out: &Path) -> Result<()> {
    let version = sdk::expected(root)?.version;
    let tag = format!("v{version}");
    let commit = package::git(root, &["rev-parse", &format!("refs/tags/{tag}^{{commit}}")])?;
    ensure!(
        package::git(root, &["rev-parse", "HEAD"])? == commit,
        "check out {tag} first"
    );
    check_builds(builds)?;
    let info = new_output(out, |stage| {
        let mut files = collect(builds, stage, &version)?;
        let info = verify_archives(root, stage)?.info;
        native::collect(builds, stage, &commit, &info, &mut files)?;
        let mut sums = String::new();
        for name in files.iter().filter(|name| !name.ends_with(".sha256")) {
            sums.push_str(&fs::read_to_string(stage.join(format!("{name}.sha256")))?);
        }
        fs::write(stage.join("SHA256SUMS"), sums)?;
        Ok(info)
    })?;
    eprintln!(
        "Verified Desktop {version}, SDK {}, workspace IPC {}",
        info.sdk, info.workspace_ipc
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // These fixtures exercise metadata and file selection. They are never installed.
    fn builds() -> Result<tempfile::TempDir> {
        let work = tempfile::tempdir()?;
        let binary = work.path().join(NAME);
        fs::write(&binary, "test")?;
        let info = BuildInfo {
            version: "0.10.1".into(),
            sdk: "0.10.1".into(),
            workspace_ipc: 5,
            workspace_contract: "fixture".into(),
        };
        for cpu in arches("linux") {
            let dir = work.path().join(format!("desktop-{cpu}"));
            fs::create_dir(&dir)?;
            for name in assets(&info.version, cpu)? {
                fs::write(dir.join(&name), &name)?;
            }
            write_record(&dir, &info, cpu, "test-commit", &binary)?;
        }
        Ok(work)
    }

    #[test]
    fn assembly_requires_only_the_four_official_builds() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let builds = ["aarch64", "x86_64", "windows-aarch64", "windows-x86_64"]
            .map(|name| root.join(format!("desktop-{name}")));
        for dir in &builds {
            fs::create_dir(dir)?;
        }
        check_builds(root)?;
        for dir in &builds {
            fs::remove_dir(dir)?;
            assert!(check_builds(root).is_err());
            let other = root.join("desktop-macos-aarch64");
            fs::create_dir(&other)?;
            assert!(check_builds(root).is_err());
            fs::remove_dir(other)?;
            fs::create_dir(dir)?;
        }
        for name in [
            "desktop-macos-aarch64",
            "desktop-macos-x86_64",
            "unexpected",
        ] {
            let extra = root.join(name);
            fs::create_dir(&extra)?;
            assert!(check_builds(root).is_err());
            fs::remove_dir(extra)?;
        }
        check_builds(root)
    }

    #[test]
    fn collect_exact_files_and_preserve_existing_output() -> Result<()> {
        let fixture = builds()?;
        let input = fixture.path();
        let out = input.join("out");
        new_output(&out, |dst| {
            let files = collect(input, dst, "0.10.1")?;
            assert_eq!(files.len(), 18);
            for cpu in arches("linux") {
                let record: serde_json::Value =
                    serde_json::from_reader(File::open(dst.join(record(cpu)))?)?;
                assert_eq!(record["version"], "0.10.1");
                assert_eq!(record["sdk"], "0.10.1");
                assert_eq!(record["workspace_ipc"], 5);
                assert!(record.get("core").is_none());
            }
            Ok(())
        })?;
        assert!(new_output::<()>(&out, |_| panic!("overwriting output")).is_err());
        assert_eq!(fs::read_dir(out)?.count(), 18);
        Ok(())
    }

    #[test]
    fn output_created_during_verification_is_not_replaced() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dst = root.path().join("out");
        let result = new_output(&dst, |temp| {
            fs::write(temp.join("asset"), "staged")?;
            fs::create_dir(&dst)?;
            Ok(())
        });
        assert!(result.is_err());
        assert_eq!(fs::read_dir(dst)?.count(), 0);
        Ok(())
    }

    #[test]
    fn reject_extra_or_replaced_files_without_partial_output() -> Result<()> {
        let fixture = builds()?;
        let input = fixture.path();
        let out = input.join("out");
        let check = || new_output(&out, |dst| collect(input, dst, "0.10.1").map(drop));
        let dir = input.join("desktop-aarch64");
        let extra = dir.join("mcbtodo");
        fs::write(&extra, "core must ship separately")?;
        assert!(check().unwrap_err().to_string().contains("unexpected"));
        fs::remove_file(extra)?;
        let archive = tar_name("aarch64");
        fs::write(dir.join(&archive), "replaced")?;
        assert!(check().unwrap_err().to_string().contains("checksum"));
        save_digest(&dir, &archive)?;
        assert!(check().unwrap_err().to_string().contains("unverified"));
        assert!(!out.exists());
        Ok(())
    }

    #[test]
    fn reject_different_sources_even_with_valid_checksum() -> Result<()> {
        let fixture = builds()?;
        let input = fixture.path();
        let dir = input.join("desktop-aarch64");
        let source = source_name("0.10.1");
        fs::write(dir.join(&source), "different source")?;
        save_digest(&dir, &source)?;
        let out = tempfile::tempdir()?;
        let error = collect(input, out.path(), "0.10.1").unwrap_err();
        assert!(error.to_string().contains("disagree"));
        Ok(())
    }
}
