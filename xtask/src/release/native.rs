//! Recheck each foreign payload on the publishing host without executing it.
use super::{BuildInfo, Hashes, NAME, Provenance, REPO, arches, verified};
use crate::{
    portable::{EXE, WINDOWS_FILES, check_windows},
    sha256,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io,
    path::Path,
};

fn inspect(file: &Path, cpu: &str, info: &BuildInfo) -> Result<String> {
    let stem = format!("{NAME}-windows-{cpu}");
    let mut members = BTreeSet::from(WINDOWS_FILES);
    let work = tempfile::tempdir()?;
    let binary = work.path().join("desktop");
    let mut archive = zip::ZipArchive::new(File::open(file)?)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        ensure!(
            entry.is_file() && !entry.is_symlink(),
            "unexpected zip entry"
        );
        let name = entry.name()?.into_owned();
        let relative = name
            .strip_prefix(&format!("{stem}/"))
            .context("wrong archive root")?;
        ensure!(
            members.remove(relative),
            "duplicate or unexpected member {name}"
        );
        if relative == EXE {
            io::copy(&mut entry, &mut File::create_new(&binary)?)?;
        } else if relative == "requires.json" {
            let value: serde_json::Value = serde_json::from_reader(&mut entry)?;
            ensure!(
                value == info.requirements(),
                "unexpected runtime contract for {stem}"
            );
        } else {
            ensure!(
                io::copy(&mut entry, &mut io::sink())? > 0,
                "empty member {name}"
            );
        }
    }
    ensure!(members.is_empty(), "missing files in {stem}: {members:?}");
    check_windows(&binary, cpu)?;
    sha256(&binary)
}

pub(super) fn collect(
    builds: &Path,
    dist: &Path,
    commit: &str,
    info: &BuildInfo,
    files: &mut BTreeSet<String>,
) -> Result<()> {
    for cpu in arches("windows") {
        let extension = crate::extension("windows");
        let platform = format!("windows-{cpu}");
        let src = builds.join(format!("desktop-{platform}"));
        let archive = format!("{NAME}-{platform}.{extension}");
        let record = format!("provenance-desktop-{platform}.json");
        ensure!(
            fs::read_dir(&src)?.count() == 4,
            "wrong file count for {platform}"
        );
        for file in [&archive, &record] {
            for name in [file.clone(), format!("{file}.sha256")] {
                let input = src.join(&name);
                ensure!(
                    input.symlink_metadata()?.is_file() && files.insert(name.clone()),
                    "invalid asset {name}"
                );
                fs::copy(input, dist.join(name))?;
            }
        }
        verified(dist, &record)?;
        let hash = verified(dist, &archive)?;
        let meta: Provenance = serde_json::from_reader(File::open(dist.join(&record))?)?;
        let binary = inspect(&dist.join(&archive), cpu, info)?;
        ensure!(
            meta.repository == REPO
                && meta.commit == commit
                && meta.platform == platform
                && meta.tag == format!("v{}", info.version)
                && meta.profile == "release"
                && meta.version == info.version
                && meta.sdk == info.sdk
                && meta.workspace_ipc == info.workspace_ipc
                && meta.workspace_contract == info.workspace_contract
                && meta.asset_sha256 == Hashes::from([(archive, hash)])
                && meta.binary_sha256 == Hashes::from([(NAME.into(), binary)]),
            "mismatched {platform} provenance"
        );
    }
    Ok(())
}
