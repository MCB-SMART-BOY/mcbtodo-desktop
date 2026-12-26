//! One release contract for native builds, Arch recipes and the tag workflow.
use crate::system::{BIN, NAME, REQUIRES};
use crate::{
    BuildInfo, FILES, deb_arch, new_output, package, run, sdk, sha256, system, verify_elf,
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
const ARCHES: [&str; 2] = ["x86_64", "aarch64"];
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

fn verified(dir: &Path, name: &str) -> Result<String> {
    let file = dir.join(name);
    let sum = dir.join(format!("{name}.sha256"));
    ensure!(
        file.symlink_metadata()?.is_file() && sum.symlink_metadata()?.is_file(),
        "unexpected link for {name}"
    );
    let digest = sha256(&file)?;
    ensure!(
        fs::read_to_string(sum)?.trim_end() == format!("{digest}  {name}"),
        "checksum mismatch for {name}"
    );
    Ok(digest)
}

fn save_digest(dir: &Path, name: &str) -> Result<String> {
    let hash = sha256(&dir.join(name))?;
    fs::write(
        dir.join(format!("{name}.sha256")),
        format!("{hash}  {name}\n"),
    )?;
    Ok(hash)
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
    let src_hash = verified(dist, &source)?;
    let src = source_tree(root, work.path(), dist, &version, &commit)?;
    let expected = sdk::expected(&src)?;
    ensure!(
        expected.version == version,
        "source version does not match tag"
    );
    let mut binaries = BTreeMap::new();
    let mut paired = None;
    for cpu in ARCHES {
        let archive = tar_name(cpu);
        let hash = verified(dist, &archive)?;
        let filename = record(cpu);
        verified(dist, &filename)?;
        let provenance: Provenance = serde_json::from_reader(File::open(dist.join(filename))?)?;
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
    for cpu in ARCHES {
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

pub fn assemble(root: &Path, builds: &Path, out: &Path, publish: bool) -> Result<()> {
    let version = sdk::expected(root)?.version;
    let tag = format!("v{version}");
    let commit = package::git(root, &["rev-parse", &format!("refs/tags/{tag}^{{commit}}")])?;
    ensure!(
        package::git(root, &["rev-parse", "HEAD"])? == commit,
        "check out {tag} first"
    );
    if publish {
        let reference = format!("refs/tags/{tag}");
        for (key, expected) in [
            ("GITHUB_REPOSITORY", REPO),
            ("GITHUB_SHA", commit.as_str()),
            ("GITHUB_REF", reference.as_str()),
            ("GITHUB_EVENT_NAME", "push"),
        ] {
            ensure!(
                std::env::var(key).as_deref() == Ok(expected),
                "publishing requires the original tagged push (missing or incorrect {key})"
            );
        }
    }
    let (files, info) = new_output(out, |stage| {
        let mut files = collect(builds, stage, &version)?;
        let info = verify_archives(root, stage)?.info;
        native::collect(builds, stage, &commit, &info, &mut files)?;
        let mut sums = String::new();
        for name in files.iter().filter(|name| !name.ends_with(".sha256")) {
            sums.push_str(&fs::read_to_string(stage.join(format!("{name}.sha256")))?);
        }
        fs::write(stage.join("SHA256SUMS"), sums)?;
        files.insert("SHA256SUMS".to_string());
        Ok((files, info))
    })?;
    eprintln!(
        "Verified Desktop {version}, SDK {}, workspace IPC {}",
        info.sdk, info.workspace_ipc
    );
    if publish {
        let download = format!("https://github.com/{REPO}/releases/download/{tag}");
        let notes = format!(
            r#"## 本次更新

本版支持跨范围的周视图、多时段排期、远端独立窗口和整组计划核对。Linux 工作台可从 Vault 查阅资料和关联跨库引用，私人摘录需经确认才会共享。安装前请用两端的 `--build-info` 确认工作区 IPC 同为 {ipc}，且 `workspace_contract` 都是 `{contract}`。两个 IPC 11 预览版均不能混用。

升级现有 SQLite 工作区前，请先核对未确认写入、停服并保留旧程序和完整数据。Linux、macOS 和 Windows 均可从启动向导升级旧库或恢复备份，请核对新目录和副本信息后再确认切换。Windows 的 SQLite 工作区须位于本机 NTFS 卷。请复核管理授权、名册和备份后的撤权记录，按需重新签发票据。回退时请使用升级前的备份。

## 选择桌面下载

按系统和处理器选择桌面程序。首次安装或现有核心契约不匹配时，请同时下载[同架构核心](https://github.com/MCB-SMART-BOY/mcbtodo/releases)。

| 系统 | x64 · Intel / AMD | ARM64 |
| --- | --- | --- |
| Windows | [ZIP]({download}/{NAME}-windows-x86_64.zip) | [ZIP]({download}/{NAME}-windows-aarch64.zip) |
| macOS | [Intel]({download}/{NAME}-macos-x86_64.tar.gz) | [Apple Silicon]({download}/{NAME}-macos-aarch64.tar.gz) |
| Ubuntu / Debian | [DEB]({download}/{NAME}_{version}-1_amd64.deb) | [DEB]({download}/{NAME}_{version}-1_arm64.deb) |
| Fedora | [RPM]({download}/{NAME}-{version}-1.x86_64.rpm) | [RPM]({download}/{NAME}-{version}-1.aarch64.rpm) |
| 其他 Linux | [tar.gz]({download}/{NAME}-linux-x86_64.tar.gz) | [tar.gz]({download}/{NAME}-linux-aarch64.tar.gz) |

[安装和启动](https://github.com/{REPO}/blob/{tag}/README.md) · [校验和]({download}/SHA256SUMS) · [SDK {sdk}](https://crates.io/crates/mcbtodo-client/{sdk})

Windows 将 `mcbtodo.exe` 放在桌面程序旁，macOS 将 `mcbtodo` 放在 .app 旁。也可以将 `MCB_RUNTIME_DIR` 设为核心所在目录。用 `mcbtodo --build-info` 查看核心契约。外部接口和协议不变时，核心可独立升级。

三个系统共用 GPUI 桌面和 SQLite 工作区，默认支持收件整理、工作指派、实际执行记录和复核。同窗切换账号、常驻服务、原生与后台 Agent、Markdown 服务和桌面升级恢复限 Linux。

macOS 和 Windows 使用私有子进程。macOS 使用临时签名，未经 Apple 公证。Windows 需要本地 NTFS，程序无发布者签名。"#,
            ipc = info.workspace_ipc,
            contract = info.workspace_contract,
            sdk = info.sdk
        );
        run(Command::new("gh")
            .args([
                "release",
                "create",
                &tag,
                "--repo",
                REPO,
                "--verify-tag",
                "--title",
                &format!("{NAME} {tag}"),
                "--notes",
                &notes,
            ])
            .args(files.iter().map(|f| out.join(f))))?;
    }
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
        for cpu in ARCHES {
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
    fn collect_exact_files_and_preserve_existing_output() -> Result<()> {
        let fixture = builds()?;
        let input = fixture.path();
        let out = input.join("out");
        new_output(&out, |dst| {
            let files = collect(input, dst, "0.10.1")?;
            assert_eq!(files.len(), 18);
            for cpu in ARCHES {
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
