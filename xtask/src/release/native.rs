//! Recheck each foreign payload on the publishing host without executing it.
use super::{BuildInfo, Hashes, NAME, Provenance, REPO, finish_tar, open_tar, verified};
use crate::{
    portable::{MAC_ICON, check_machine, macos},
    sha256,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, Read},
    path::Path,
};

fn inspect(file: &Path, os: &str, cpu: &str, info: &BuildInfo) -> Result<String> {
    let stem = format!("{NAME}-{os}-{cpu}");
    let exe = match os {
        "macos" => "mcbtodo-desktop.app/Contents/MacOS/mcbtodo-desktop",
        _ => "mcbtodo-desktop.exe",
    };
    let mut members = BTreeSet::from([
        "README.md",
        "LICENSE",
        "third-party-notices.md",
        "requires.json",
        exe,
    ]);
    if os == "macos" {
        members.extend([
            macos::PLIST,
            MAC_ICON,
            "mcbtodo-desktop.app/Contents/_CodeSignature/CodeResources",
        ]);
    }
    let work = tempfile::tempdir()?;
    let binary = work.path().join("desktop");
    let mut check = |name: &str, data: &mut dyn Read| -> Result<()> {
        let relative = name
            .strip_prefix(&format!("{stem}/"))
            .context("wrong archive root")?;
        ensure!(
            members.remove(relative),
            "duplicate or unexpected member {name}"
        );
        if relative == exe {
            io::copy(data, &mut File::create_new(&binary)?)?;
        } else if relative == macos::PLIST {
            let expected = macos::plist(&info.version);
            let mut actual = String::new();
            data.take(expected.len() as u64 + 1)
                .read_to_string(&mut actual)?;
            ensure!(actual == expected, "unexpected Desktop Info.plist");
        } else if relative == "requires.json" {
            let value: serde_json::Value = serde_json::from_reader(data)?;
            ensure!(
                value == info.requirements(),
                "unexpected runtime contract for {stem}"
            );
        } else {
            ensure!(io::copy(data, &mut io::sink())? > 0, "empty member {name}");
        }
        Ok(())
    };
    if os == "macos" {
        let mut archive = open_tar(file)?;
        for entry in archive.entries()? {
            let mut entry = entry?;
            ensure!(
                entry.header().entry_type().is_file(),
                "unexpected tar entry"
            );
            let name = entry.path()?.to_string_lossy().into_owned();
            if name.ends_with(exe) {
                ensure!(
                    entry.header().mode()? & 0o111 != 0,
                    "macOS app is not executable"
                );
            }
            check(&name, &mut entry)?;
        }
        finish_tar(archive)?;
    } else {
        let mut archive = zip::ZipArchive::new(File::open(file)?)?;
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            ensure!(
                entry.is_file() && !entry.is_symlink(),
                "unexpected zip entry"
            );
            let name = entry.name()?.into_owned();
            check(&name, &mut entry)?;
        }
    }
    ensure!(members.is_empty(), "missing files in {stem}: {members:?}");
    check_machine(&binary, os, cpu)?;
    if os == "macos" {
        macos::check_deployment(&binary)?;
    }
    sha256(&binary)
}

pub(super) fn collect(
    builds: &Path,
    dist: &Path,
    commit: &str,
    info: &BuildInfo,
    files: &mut BTreeSet<String>,
) -> Result<()> {
    for (os, cpu) in crate::TARGETS {
        if os == "linux" {
            continue;
        }
        let extension = crate::extension(os);
        let platform = format!("{os}-{cpu}");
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
        let binary = inspect(&dist.join(&archive), os, cpu, info)?;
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
