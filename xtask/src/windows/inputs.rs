//! The Desktop CI artifact is optional. Core always comes from its published tag.
use crate::{BuildInfo, output, portable::check_windows, probe, run, sha256, verified};
use anyhow::{Context, Result, ensure};
use semver::Version;
use serde_json::Value;
use std::{
    fs::{self, File},
    io,
    path::Path,
    process::Command,
};

pub(super) fn validate(desktop: &str, core: &str, run_id: Option<&str>) -> Result<()> {
    for tag in [desktop, core] {
        let v = Version::parse(tag.strip_prefix('v').context("expected a v-prefixed tag")?)?;
        ensure!(
            v.pre.is_empty() && v.build.is_empty(),
            "expected a release tag, got {tag}"
        );
    }
    if let Some(id) = run_id {
        ensure!(
            !id.is_empty() && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()),
            "invalid Desktop CI run ID"
        );
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Product {
    Desktop,
    Core,
}

pub(super) struct Verified {
    pub(super) info: Value,
    pub(super) record_hash: String,
}

fn check_run(run: &Value, repo: &str, commit: &str) -> Result<()> {
    ensure!(
        run["repository"]["full_name"] == repo
            && run["head_repository"]["full_name"] == repo
            && run["head_sha"] == commit
            && run["event"] == "push"
            && run["path"] == ".github/workflows/ci.yml",
        "CI run did not build the selected Desktop tag commit"
    );
    Ok(())
}

pub(crate) fn extract(work: &Path, stem: &str, dir: &Path, members: &[&str]) -> Result<()> {
    extract_files(
        &work.join(format!("{stem}.zip")),
        &format!("{stem}/"),
        dir,
        members,
    )
}

pub(crate) fn extract_msix(file: &Path, dir: &Path, members: &[&str]) -> Result<()> {
    extract_files(file, "", dir, members)
}

fn extract_files(file: &Path, prefix: &str, dir: &Path, members: &[&str]) -> Result<()> {
    let mut zip = zip::ZipArchive::new(File::open(file)?)?;
    ensure!(
        !zip.has_duplicate_names(),
        "duplicate Windows package member"
    );
    fs::create_dir(dir)?;
    // The core archive also contains examples. Never use an archive-supplied
    // path as an output name or unpack files outside the MSI allowlist.
    for &member in members {
        let name = format!("{prefix}{member}");
        let mut entry = zip
            .by_name(&name)
            .with_context(|| format!("missing {name}"))?;
        ensure!(
            entry.name()? == name
                && entry.is_file()
                && !entry.is_symlink()
                && (1..=268_435_456).contains(&entry.size()),
            "invalid member {name}"
        );
        let max = entry.size();
        let size = io::copy(
            &mut std::io::Read::take(&mut entry, max + 1),
            &mut File::create_new(dir.join(member))?,
        )?;
        ensure!(size != 0 && size == entry.size(), "incomplete {name}");
    }
    Ok(())
}

impl Product {
    fn repository(self) -> &'static str {
        match self {
            Self::Desktop => "MCB-SMART-BOY/mcbtodo-desktop",
            Self::Core => "MCB-SMART-BOY/mcbtodo",
        }
    }

    fn check_record(self, meta: &Value, tag: &str, commit: &str, arch: &str) -> Result<()> {
        ensure!(
            meta["repository"] == self.repository()
                && meta["tag"] == tag
                && meta["commit"] == commit
                && meta["platform"] == format!("windows-{arch}")
                && meta["profile"] == "release"
                && meta["workspace_ipc"].as_u64().is_some_and(|ipc| ipc > 0)
                && meta["workspace_contract"]
                    .as_str()
                    .is_some_and(|s| !s.trim().is_empty()),
            "wrong repository, tag, commit or platform in provenance"
        );
        Ok(())
    }

    fn check_identity(
        self,
        meta: &Value,
        tag: &str,
        info: &Value,
        requirements: Option<Value>,
    ) -> Result<()> {
        ensure!(
            info["version"] == tag.strip_prefix('v').context("expected a release tag")?
                && info["workspace_ipc"] == meta["workspace_ipc"]
                && info["workspace_contract"] == meta["workspace_contract"],
            "build does not match the release tag or workspace contract"
        );
        match self {
            Self::Desktop => {
                let desktop: BuildInfo = serde_json::from_value(info.clone())?;
                desktop.validate()?;
                ensure!(
                    meta["version"] == desktop.version
                        && meta["sdk"] == desktop.sdk
                        && requirements == Some(desktop.requirements()),
                    "invalid Desktop version, SDK or requires.json"
                );
            }
            Self::Core => ensure!(
                info["program"] == "mcbtodo" && meta["versions"]["mcbtodo"] == info["version"],
                "wrong core identity"
            ),
        }
        Ok(())
    }

    pub(super) fn fetch(
        self,
        work: &Path,
        arch: &str,
        tag: &str,
        run_id: Option<&str>,
    ) -> Result<Verified> {
        let repo = self.repository();
        let (folder, name, record, binary_key, exe) = match self {
            Self::Desktop => (
                "desktop",
                "mcbtodo-desktop",
                "provenance-desktop",
                "mcbtodo-desktop",
                "mcbtodo-desktop.exe",
            ),
            Self::Core => (
                "core",
                "mcbtodo-cli",
                "provenance",
                "mcbtodo.exe",
                "mcbtodo.exe",
            ),
        };
        let stem = format!("{name}-windows-{arch}");

        let record = format!("{record}-windows-{arch}.json");
        let commit = output(
            Command::new("gh")
                .current_dir(work)
                .arg("api")
                .arg(format!("repos/{repo}/commits/refs/tags/{tag}"))
                .args(["--jq", ".sha"]),
        )?;
        ensure!(
            commit.len() == 40
                && commit
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
            "invalid tag commit for {repo} {tag}"
        );
        if let Some(id) = run_id {
            ensure!(self == Self::Desktop, "only Desktop accepts a CI artifact");
            let run_data = output(
                Command::new("gh")
                    .current_dir(work)
                    .arg("api")
                    .arg(format!("repos/{repo}/actions/runs/{id}")),
            )?;
            check_run(&serde_json::from_str(&run_data)?, repo, &commit)?;
            run(Command::new("gh")
                .current_dir(work)
                .args(["run", "download", id, "--repo", repo, "--name"])
                .arg(format!("desktop-windows-{arch}"))
                .args(["--dir", "candidate"]))?;
        }
        let public = if run_id.is_none() {
            Some(crate::release_files::Download::open(
                repo,
                tag,
                Some(&commit),
            )?)
        } else {
            None
        };
        let installed = public.as_ref().is_some_and(|p| p.indexed());
        let archive = format!("{stem}.{}", if installed { "msix" } else { "zip" });
        for name in [&archive, &record] {
            for file in [name.clone(), format!("{name}.sha256")] {
                if let Some(public) = &public {
                    public.fetch(work, &file)?;
                } else {
                    let source = work.join("candidate").join(&file);
                    ensure!(
                        source.symlink_metadata()?.is_file(),
                        "missing CI asset {file}"
                    );
                    fs::copy(source, work.join(&file))?;
                }
            }
        }
        let record_hash = verified(work, &record)?;
        let meta: Value = serde_json::from_reader(File::open(work.join(&record))?)?;
        self.check_record(&meta, tag, &commit, arch)?;
        let hash = verified(work, &archive)?;
        if installed {
            let proof = "provenance-windows-msix.json";
            public
                .as_ref()
                .context("missing public input")?
                .verified(work, proof)?;
            let detail: Value = serde_json::from_reader(File::open(work.join(proof))?)?;
            let source = if self == Self::Core {
                "core_provenance_sha256"
            } else {
                "desktop_provenance_sha256"
            };
            ensure!(
                detail["asset_sha256"][&archive] == hash
                    && detail["inputs"][arch][source] == record_hash,
                "MSIX does not match the source build"
            );
        } else {
            ensure!(
                meta["asset_sha256"][&archive] == hash,
                "archive digest differs from provenance for {archive}"
            );
        }

        let dir = work.join(folder);
        let mut members = vec![exe, "LICENSE", "third-party-notices.md"];
        if self == Self::Desktop {
            members.extend(["requires.json", "README.md"]);
        }
        if installed {
            extract_msix(&work.join(&archive), &dir, &members)?;
        } else {
            extract(work, &stem, &dir, &members)?;
        }
        let binary = dir.join(exe);
        ensure!(
            meta["binary_sha256"][binary_key] == sha256(&binary)?,
            "binary digest differs from provenance for {exe}"
        );
        check_windows(&binary, arch)?;
        let info: Value = serde_json::from_str(&probe(&binary, "--build-info")?)?;
        let requirements = if self == Self::Desktop {
            Some(serde_json::from_reader(File::open(
                dir.join("requires.json"),
            )?)?)
        } else {
            None
        };
        self.check_identity(&meta, tag, &info, requirements)?;
        Ok(Verified { info, record_hash })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn releases_and_ci_runs_are_bound_to_the_selected_tag_and_repository() -> Result<()> {
        validate("v1.2.3", "v1.0.0", Some("123"))?;
        for tag in ["1.2.3", "v1.2", "v1.2.3-rc.1", "v1.2.3+build"] {
            assert!(validate(tag, "v1.0.0", None).is_err());
            assert!(validate("v1.0.0", tag, None).is_err());
        }
        for id in ["0", "02", "-1", "2/3"] {
            assert!(validate("v1.2.3", "v1.0.0", Some(id)).is_err());
        }
        let repo = Product::Desktop.repository();
        let mut run = json!({
            "repository": {"full_name":repo}, "head_repository": {"full_name":repo},
            "event":"push", "path":".github/workflows/ci.yml", "head_sha":"deadbeef"
        });
        check_run(&run, repo, "deadbeef")?;
        assert!(check_run(&run, repo, "different").is_err());
        run["head_repository"]["full_name"] = json!("fork/mcbtodo-desktop");
        assert!(check_run(&run, repo, "deadbeef").is_err());
        Ok(())
    }

    #[test]
    fn provenance_binds_the_desktop_sdk_requirements_and_core_identity() -> Result<()> {
        let desktop = Product::Desktop;
        let mut meta = json!({
            "repository": desktop.repository(), "platform": "windows-aarch64",
            "commit":"first", "tag":"v1.2.3", "profile":"release", "version":"1.2.3",
            "sdk":"1.2.4", "workspace_ipc":12, "workspace_contract":"test-1"
        });
        desktop.check_record(&meta, "v1.2.3", "first", "aarch64")?;
        assert!(
            desktop
                .check_record(&meta, "v1.2.3", "first", "x86_64")
                .is_err()
        );
        assert!(
            desktop
                .check_record(&meta, "v1.2.3", "second", "aarch64")
                .is_err()
        );
        let info = json!({
            "version":"1.2.3", "sdk":"1.2.4", "workspace_ipc":12, "workspace_contract":"test-1"
        });
        let req = json!({"workspace_ipc":12, "workspace_contract":"test-1"});
        desktop.check_identity(&meta, "v1.2.3", &info, Some(req.clone()))?;
        assert!(
            desktop
                .check_identity(&meta, "v1.2.3", &info, Some(json!({})))
                .is_err()
        );
        meta["sdk"] = json!("1.2.3");
        assert!(
            desktop
                .check_identity(&meta, "v1.2.3", &info, Some(req))
                .is_err()
        );
        let core = Product::Core;
        meta["versions"] = json!({"mcbtodo":"1.0.0"});
        let mut cli = json!({
            "program":"mcbtodo", "version":"1.0.0", "workspace_ipc":12, "workspace_contract":"test-1"
        });
        core.check_identity(&meta, "v1.0.0", &cli, None)?;
        cli["program"] = json!("another");
        assert!(core.check_identity(&meta, "v1.0.0", &cli, None).is_err());
        Ok(())
    }

    #[test]
    fn extracts_only_required_regular_members_from_a_verified_zip() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let work = temp.path();
        let file = work.join("bundle.zip");
        let mut zip = zip::ZipWriter::new(File::create_new(&file)?);
        for name in ["bundle/LICENSE", "bundle/example/README.md"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())?;
            zip.write_all(b"body")?;
        }
        drop(zip.finish()?);
        let hash = crate::save_digest(work, "bundle.zip")?;
        assert_eq!(verified(work, "bundle.zip")?, hash);
        fs::write(
            work.join("bundle.zip.sha256"),
            format!("{hash}  other.zip\n"),
        )?;
        assert!(verified(work, "bundle.zip").is_err());
        let out = work.join("out");
        extract(work, "bundle", &out, &["LICENSE"])?;
        assert_eq!(fs::read(out.join("LICENSE"))?, b"body");
        assert_eq!(fs::read_dir(&out)?.count(), 1);
        assert!(extract(work, "bundle", &work.join("missing"), &["README.md"]).is_err());
        Ok(())
    }
}
