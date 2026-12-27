//! Data outlives every installer. Read source bytes without opening its SQLite
//! database after stopping the old writer.
use crate::{output, sha256};
use anyhow::{Context, Result, ensure};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

const SELECTION: &str = ".mcbtodo/state/workspace.json";
const PREFS: &str = ".mcbtodo/state/desktop-preferences";
const DARK: &str = "appearance=dark\nctrl_enter=true\nexpand_tools=false\nshow_context=true\n";
const TITLE: &str = "升级前 · old release";

fn tree(root: &Path) -> Result<BTreeMap<PathBuf, String>> {
    let mut files = BTreeMap::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in fs::read_dir(path)? {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type()?.is_dir() {
                stack.push(path);
            } else {
                ensure!(
                    entry.file_type()?.is_file(),
                    "unexpected entry in generated workspace"
                );
                files.insert(path.strip_prefix(root)?.to_path_buf(), sha256(&path)?);
            }
        }
    }
    ensure!(!files.is_empty(), "empty workspace");
    Ok(files)
}

pub(super) fn isolated(home: &Path, binary: &Path) -> Command {
    let mut cmd = Command::new(binary);
    cmd.current_dir(home)
        .env_clear()
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("APPDATA", home)
        .env("LOCALAPPDATA", home);
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin")
        .env("XDG_RUNTIME_DIR", home);
    #[cfg(windows)]
    for name in ["SystemRoot", "SystemDrive", "WINDIR"] {
        if let Some(value) = std::env::var_os(name) {
            cmd.env(name, value);
        }
    }
    cmd.env("TEMP", home).env("TMP", home).env("TMPDIR", home);
    cmd
}

fn workspace(home: &Path, binary: &Path, vault: &Path, args: &[&str]) -> Result<Value> {
    let raw = output(
        isolated(home, binary)
            .arg("--vault")
            .arg(vault)
            .arg("workspace")
            .args(args),
    )?;
    Ok(serde_json::from_str(&raw)?)
}

pub(crate) struct History {
    pub home: PathBuf,
    pub source: PathBuf,
    pub destination: PathBuf,
    selection: String,
    before: Value,
    receipt: Value,
    sealed: BTreeMap<PathBuf, String>,
    after: Option<BTreeMap<PathBuf, String>>,
}

impl History {
    pub fn seed(dir: &Path, core: &Path) -> Result<Self> {
        let home = dir.join("home");
        fs::create_dir_all(&home)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&home, fs::Permissions::from_mode(0o700))?;
        }
        let source = home.join("历史 workspace");
        // Let the actual old writer establish the private state directory
        // and its platform-specific permissions (including the Windows DACL).
        workspace(&home, core, &source, &["init", "Release"])?;
        workspace(&home, core, &source, &["use"])?;
        fs::write(home.join(PREFS), DARK)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(home.join(PREFS), fs::Permissions::from_mode(0o600))?;
        }
        let mut parent = home.join(".mcbtodo");
        if cfg!(windows) {
            while parent.to_string_lossy().encode_utf16().count() < 265 {
                parent.push("long workspace path");
            }
            fs::create_dir_all(&parent)?;
        }
        let destination = parent.join("升级副本");
        let receipt = workspace(&home, core, &source, &["add", TITLE])?;
        let before = workspace(&home, core, &source, &["show"])?;
        ensure!(
            before["items"][0]["title"] == TITLE
                && before["items"][0]["id"].is_string()
                && before["cursor"] == receipt["cursor"],
            "old writer did not persist the item"
        );
        let sealed = tree(&source)?;
        Ok(Self {
            selection: sha256(&home.join(SELECTION))?,
            home,
            source,
            destination,
            before,
            receipt,
            sealed,
            after: None,
        })
    }

    pub fn migrate(&mut self, core: &Path) -> Result<()> {
        self.unchanged()?;
        let raw = output(
            isolated(&self.home, core)
                .arg("upgrade")
                .arg(&self.source)
                .arg(&self.destination),
        )?;
        let report: Value = serde_json::from_str(&raw)?;
        let before = &self.before["cursor"];
        let after = &report["head"];
        ensure!(
            report["source"] == *before
                && before["root"].is_string()
                && before["root"] == after["root"]
                && before["epoch"].is_string()
                && after["epoch"].is_string()
                && before["epoch"] != after["epoch"]
                && after["digest"].is_string()
                && after["digest"] != before["digest"]
                && after["seq"].is_u64()
                && after["seq"].as_u64()
                    == before["seq"]
                        .as_u64()
                        .context("missing sequence")?
                        .checked_add(1),
            "invalid upgrade cutover"
        );
        let read = |args: &[&str]| workspace(&self.home, core, &self.destination, args);
        let restored = read(&["show"])?;
        ensure!(
            restored["cursor"] == *after && restored["items"] == self.before["items"],
            "upgraded item changed"
        );
        let id = self.receipt["request_id"]
            .as_str()
            .context("missing request id")?;
        let actual = read(&["receipt", id])?;
        let mut expected = self.receipt.clone();
        // Replaying the old event stream recalculates its projection digest.
        ensure!(
            actual["cursor"]["digest"].is_string(),
            "missing replay digest"
        );
        expected["cursor"]["digest"] = actual["cursor"]["digest"].clone();
        ensure!(actual == expected, "lost historical receipt");
        let added = read(&["add", "升级后 · new release"])?;
        let reopened = read(&["show"])?;
        ensure!(
            reopened["cursor"] == added["cursor"]
                && reopened["items"]
                    .as_array()
                    .is_some_and(|items| items.len() == 2
                        && items.contains(&self.before["items"][0])
                        && items.iter().any(|item| item["id"] == added["created"][0])),
            "reopen lost old or new work"
        );
        self.after = Some(tree(&self.destination)?);
        self.unchanged()?;
        println!(
            "Reopened the upgraded copy with both items and the old receipt. Source, selection and preferences are unchanged."
        );
        Ok(())
    }

    pub fn unchanged(&self) -> Result<()> {
        ensure!(
            fs::read_to_string(self.home.join(PREFS))? == DARK
                && sha256(&self.home.join(SELECTION))? == self.selection
                && tree(&self.source)? == self.sealed,
            "transaction changed the original workspace, selection or Desktop preferences"
        );
        if let Some(after) = &self.after {
            ensure!(
                &tree(&self.destination)? == after,
                "transaction changed upgraded workspace"
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_contents_and_names_both_matter() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p = dir.path();
        fs::write(p.join("a"), "first")?;
        let before = tree(p)?;
        fs::write(p.join("a"), "other")?;
        assert_ne!(tree(p)?, before);
        fs::write(p.join("b"), "first")?;
        fs::remove_file(p.join("a"))?;
        assert_ne!(tree(p)?, before);
        Ok(())
    }

    #[test]
    #[ignore = "supply the verified v0.10.1 and candidate core binaries"]
    fn real_writers_preserve_work_during_replacement() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let old = PathBuf::from(std::env::var_os("MCB_TEST_OLD_CORE").context("missing old core")?);
        let new =
            PathBuf::from(std::env::var_os("MCB_TEST_NEW_CORE").context("missing candidate")?);
        let mut history = History::seed(dir.path(), &old)?;
        history.migrate(&new)?;
        fs::write(history.home.join(PREFS), "changed")?;
        assert!(history.unchanged().is_err());
        Ok(())
    }
}
