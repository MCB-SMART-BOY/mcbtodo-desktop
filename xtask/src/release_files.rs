//! Read the same single file linked from the release. File names used for
//! writes are selected by our callers, never by the remote index.
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::{collections::BTreeMap, fs, path::Path, process::Command};

const NAME: &str = "SHA256SUMS.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    repository: String,
    tag: String,
    commit: String,
    sha256: BTreeMap<String, String>,
    records: BTreeMap<String, Record>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    sha256: String,
    #[serde(default)]
    ending: String,
    data: Box<RawValue>,
}

fn safe(name: &str) -> bool {
    name.len() < 180
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn sum(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Index {
    fn parse(bytes: &[u8], repo: &str, tag: &str, commit: Option<&str>) -> Result<Self> {
        ensure!(bytes.len() <= 4 * 1024 * 1024, "oversized release index");
        let index: Self = serde_json::from_slice(bytes)?;
        ensure!(
            index.repository == repo
                && index.tag == tag
                && index.commit.len() == 40
                && index.commit.bytes().all(|b| b.is_ascii_hexdigit())
                && commit.is_none_or(|c| index.commit == c),
            "unrelated release index"
        );
        ensure!(
            !index.sha256.is_empty() && index.sha256.iter().all(|(n, h)| safe(n) && sum(h)),
            "invalid download table"
        );
        for (n, r) in &index.records {
            ensure!(
                safe(n)
                    && !index.sha256.contains_key(n)
                    && (n.starts_with("provenance-") && n.ends_with(".json")
                        || n.ends_with(".winget.yaml"))
                    && sum(&r.sha256),
                "invalid build record"
            );
            ensure!(
                matches!(r.ending.as_str(), "" | "\n" | "\r\n"),
                "invalid record ending"
            );
            ensure!(
                crate::digest(index.contents(n)?.as_bytes())? == r.sha256,
                "checksum mismatch for {n}"
            );
        }
        Ok(index)
    }
    fn contents(&self, name: &str) -> Result<String> {
        let r = self
            .records
            .get(name)
            .with_context(|| format!("missing release record {name}"))?;
        if name.ends_with(".json") {
            Ok(format!("{}{}", r.data.get(), r.ending))
        } else {
            Ok(serde_json::from_str(r.data.get())?)
        }
    }
    fn hash(&self, name: &str) -> Result<&str> {
        self.sha256
            .get(name)
            .map(String::as_str)
            .or_else(|| self.records.get(name).map(|r| r.sha256.as_str()))
            .with_context(|| format!("no published checksum for {name}"))
    }
    fn msix_sums(&self) -> Result<String> {
        let product = match self.repository.as_str() {
            "MCB-SMART-BOY/mcbtodo" => "cli",
            "MCB-SMART-BOY/mcbtodo-desktop" => "desktop",
            _ => anyhow::bail!("unrecognized MSIX publisher"),
        };
        let mut names = [
            format!("mcbtodo-{product}-windows-aarch64.msix"),
            format!("mcbtodo-{product}-windows-x86_64.msix"),
            format!("mcbtodo-{product}-windows.msixbundle"),
            "mcbtodo-windows-msix.cer".into(),
            "provenance-windows-msix.json".into(),
        ];
        names.sort_unstable();
        let mut rows = String::new();
        for n in names {
            rows.push_str(&format!("{}  {n}\n", self.hash(&n)?));
        }
        Ok(rows)
    }
}

// Public download folders are read-only inputs. In CI the original
// per-build files are available before the final release index is assembled.
pub(crate) struct Local<'a> {
    dir: &'a Path,
    index: Option<Index>,
}

impl<'a> Local<'a> {
    pub(crate) fn open(dir: &'a Path, repo: &str, tag: &str, commit: &str) -> Result<Self> {
        let path = dir.join(NAME);
        let index = if path.try_exists()? {
            let meta = path.symlink_metadata()?;
            ensure!(
                meta.is_file() && meta.len() <= 4 * 1024 * 1024,
                "invalid index file"
            );
            Some(Index::parse(&fs::read(path)?, repo, tag, Some(commit))?)
        } else {
            None
        };
        Ok(Self { dir, index })
    }

    pub(crate) fn indexed(&self) -> bool {
        self.index.is_some()
    }

    pub(crate) fn digest(&self, name: &str) -> Result<String> {
        ensure!(safe(name), "invalid input filename");
        let Some(ref index) = self.index else {
            return crate::verified(self.dir, name);
        };
        let path = self.dir.join(name);
        ensure!(path.symlink_metadata()?.is_file(), "not a regular file");
        let actual = crate::sha256(&path)?;
        ensure!(
            index.sha256.get(name) == Some(&actual),
            "invalid input {name}"
        );
        Ok(actual)
    }

    pub(crate) fn record(&self, name: &str) -> Result<String> {
        ensure!(safe(name), "invalid record name");
        if let Some(ref index) = self.index {
            return index.contents(name);
        }
        crate::verified(self.dir, name)?;
        Ok(fs::read_to_string(self.dir.join(name))?)
    }
}

fn curl() -> Command {
    let mut c = Command::new(if cfg!(windows) { "curl.exe" } else { "curl" });
    c.env_remove("GH_TOKEN").env_remove("GITHUB_TOKEN").args([
        "-q",
        "-sSL",
        "--retry",
        "3",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--max-time",
        "240",
    ]);
    c
}

pub(crate) struct Download {
    base: String,
    index: Option<Index>,
}

impl Download {
    pub(crate) fn open(repo: &str, tag: &str, commit: Option<&str>) -> Result<Self> {
        ensure!(
            matches!(
                repo,
                "MCB-SMART-BOY/mcbtodo" | "MCB-SMART-BOY/mcbtodo-desktop"
            ) && safe(tag),
            "unexpected release"
        );
        let base = format!("https://github.com/{repo}/releases/download/{tag}");
        let temp = tempfile::tempdir()?;
        let path = temp.path().join(NAME);
        let status = crate::output(
            curl()
                .args(["--max-filesize", "4194304", "-w", "%{http_code}", "-o"])
                .arg(&path)
                .arg(format!("{base}/{NAME}")),
        )?;
        let index = match status.as_str() {
            "200" => {
                let index = Index::parse(&fs::read(path)?, repo, tag, commit)?;
                println!("Read {NAME} for {repo} {tag}");
                Some(index)
            }
            // During a coordinated build the final table cannot exist until
            // the signed MSIX and the Android build have both been tested.
            "404" => None,
            _ => anyhow::bail!("HTTP {status} while fetching {NAME}"),
        };
        Ok(Self { base, index })
    }
    pub(crate) fn indexed(&self) -> bool {
        self.index.is_some()
    }

    pub(crate) fn fetch(&self, dir: &Path, name: &str) -> Result<()> {
        ensure!(safe(name), "invalid release filename");
        let path = dir.join(name);
        if let Some(index) = &self.index {
            if let Some(n) = name.strip_suffix(".sha256") {
                fs::write(path, format!("{}  {n}\n", index.hash(n)?))?;
                return Ok(());
            }
            if name == "SHA256SUMS-windows-msix" {
                fs::write(path, index.msix_sums()?)?;
                return Ok(());
            }
            if index.records.contains_key(name) {
                fs::write(path, index.contents(name)?)?;
                return Ok(());
            }
            ensure!(index.sha256.contains_key(name), "missing {name} in {NAME}");
        }
        crate::run(
            curl()
                .arg("-f")
                .arg(format!("{}/{name}", self.base))
                .arg("-o")
                .arg(&path),
        )?;
        if let Some(index) = &self.index {
            ensure!(
                crate::sha256(&path)? == index.hash(name)?,
                "invalid download {name}"
            );
        }
        Ok(())
    }
    pub(crate) fn verified(&self, dir: &Path, name: &str) -> Result<String> {
        self.fetch(dir, name)?;
        self.fetch(dir, &format!("{name}.sha256"))?;
        let hash = crate::verified(dir, name)?;
        println!("{hash}  {name}");
        Ok(hash)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn public_folder_is_read_only_and_rejects_stale_or_mixed_inputs() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let repo = "MCB-SMART-BOY/mcbtodo-desktop";
        let sha = "b".repeat(40);
        let target = "mcbtodo-desktop-linux-aarch64.tar.gz";
        let build = "provenance-desktop-linux-aarch64.json";
        let data = b"test input";
        fs::write(root.join(target), data)?;
        let hash = crate::digest(data.as_slice())?;
        let meta = json!({"repository":repo,"tag":"v1.0.0","commit":sha,
            "sha256":{(target):hash},"records":{(build):{"data":{},"ending":"\n","sha256":crate::digest(b"{}\n".as_slice())?}}});
        fs::write(root.join(NAME), meta.to_string())?;
        let open = || Local::open(root, repo, "v1.0.0", &sha);
        let local = open()?;
        assert_eq!(local.record(build)?, "{}\n");
        assert_eq!(local.digest(target)?, hash);
        assert_eq!(fs::read_dir(root)?.count(), 2);
        assert!(Local::open(root, repo, "v2.0.0", &sha).is_err());
        assert!(local.record("../etc").is_err());
        fs::write(root.join(target), b"changed")?;
        crate::save_digest(root, target)?;
        assert!(local.digest(target).is_err());
        fs::write(root.join(NAME), "{")?;
        assert!(open().is_err());
        Ok(())
    }

    #[test]
    fn windows_list_uses_the_matching_repo_and_restores_yaml_bytes() -> Result<()> {
        let sha = "a".repeat(40);
        let hash = "1".repeat(64);
        let product = "mcbtodo-cli-windows";
        let manifest = "mcbtodo-cli-windows-x86_64.winget.yaml";
        let yaml = "ManifestType: singleton\r\n";
        let mut view = json!({
            "repository":"MCB-SMART-BOY/mcbtodo", "tag":"v1.0.0", "commit":sha,
            "sha256":{"mcbtodo-windows-msix.cer":hash},
            "records":{
                "provenance-windows-msix.json":{"data":{},"sha256":crate::digest(b"{}".as_slice())?},
                (manifest):{"data":yaml,"sha256":crate::digest(yaml.as_bytes())?}
            }
        });
        for suffix in ["-aarch64.msix", "-x86_64.msix", ".msixbundle"] {
            view["sha256"][format!("{product}{suffix}")] = json!(hash);
        }
        let idx = Index::parse(
            view.to_string().as_bytes(),
            "MCB-SMART-BOY/mcbtodo",
            "v1.0.0",
            Some(&sha),
        )?;
        assert_eq!(idx.contents(manifest)?, yaml);
        assert_eq!(idx.msix_sums()?.lines().count(), 5);
        let mut wrong = idx;
        wrong.sha256.remove("mcbtodo-cli-windows-aarch64.msix");
        wrong
            .sha256
            .insert("mcbtodo-desktop-windows-aarch64.msix".into(), hash);
        assert!(wrong.msix_sums().is_err());
        Ok(())
    }

    #[test]
    fn records_preserve_signed_bytes_and_cannot_supply_programs() -> Result<()> {
        let repo = "MCB-SMART-BOY/mcbtodo";
        let sha = "b".repeat(40);
        let hash = crate::digest(b"{}\r\n".as_slice())?;
        let mut meta = json!({"repository":repo,"tag":"v1.0.0","commit":sha,
            "sha256":{"cli.msix":"a".repeat(64)},"records":{"provenance-foo.json":{"data":{},"ending":"\r\n","sha256":hash}}});
        let parse = |v: &serde_json::Value| {
            Index::parse(v.to_string().as_bytes(), repo, "v1.0.0", Some(&sha))
        };
        let index = parse(&meta)?;
        assert!(index.msix_sums().is_err());
        let d = Download {
            base: "invalid".into(),
            index: Some(index),
        };
        let tmp = tempfile::tempdir()?;
        assert!(d.indexed());
        assert_eq!(d.verified(tmp.path(), "provenance-foo.json")?, hash);
        assert!(d.fetch(tmp.path(), "other.msix").is_err());
        assert!(d.fetch(tmp.path(), "../outside").is_err());
        for key in ["repository", "commit", "tag"] {
            let mut wrong = meta.clone();
            wrong[key] = json!("other");
            assert!(parse(&wrong).is_err());
        }
        let r = meta["records"]["provenance-foo.json"].take();
        for key in [
            "../escape.json",
            "exe.msix",
            "cli.msix",
            "provenance-/a.json",
        ] {
            meta["records"] = json!({(key):r});
            assert!(parse(&meta).is_err());
        }
        meta["records"] = json!({"provenance-foo.json":r});
        meta["records"]["provenance-foo.json"]["ending"] = json!("\n");
        assert!(parse(&meta).is_err());
        Ok(())
    }
}
