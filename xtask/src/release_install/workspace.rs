//! Use only the installed core and a disposable home. Keep the selection,
//! preferences and the bytes of all three directories through removal.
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
const TITLE: &str = "发布验收 · original";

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
    selection: String,
    sealed: BTreeMap<PathBuf, String>,
    backup: PathBuf,
    saved: BTreeMap<PathBuf, String>,
    destination: PathBuf,
    restored: BTreeMap<PathBuf, String>,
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
        let source = home.join("原工作区");
        workspace(&home, core, &source, &["init", "Release"])?;
        workspace(&home, core, &source, &["use"])?;
        fs::write(home.join(PREFS), DARK)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(home.join(PREFS), fs::Permissions::from_mode(0o600))?;
        }
        let selection = sha256(&home.join(SELECTION))?;
        let mut parent = home.join(".mcbtodo");
        if cfg!(windows) {
            while parent.to_string_lossy().encode_utf16().count() < 265 {
                parent.push("long workspace path");
            }
            fs::create_dir_all(&parent)?;
        }
        let backup = home.join("备份");
        let destination = parent.join("恢复副本");
        let receipt = workspace(&home, core, &source, &["add", TITLE])?;
        let original = workspace(&home, core, &source, &["show"])?;
        let before = &original["cursor"];
        ensure!(
            original["items"][0]["title"] == TITLE
                && original["items"][0]["id"].is_string()
                && before == &receipt["cursor"],
            "installed core did not persist the new item"
        );
        let snapshot = output(
            isolated(&home, core)
                .arg("--vault")
                .arg(&source)
                .arg("backup")
                .arg(&backup),
        )?;
        let sealed = tree(&source)?;
        let saved = tree(&backup)?;
        ensure!(
            snapshot
                == output(
                    isolated(&home, core)
                        .args(["backup", "--verify"])
                        .arg(&backup)
                )?,
            "backup verification mismatch"
        );
        let report: Value = serde_json::from_str(&output(
            isolated(&home, core)
                .arg("restore")
                .arg(&backup)
                .arg(&destination),
        )?)?;
        let after = &report["head"];
        ensure!(
            report["snapshot"] == serde_json::from_str::<Value>(&snapshot)?
                && report["snapshot"]["cursor"] == *before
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
            "invalid restored workspace"
        );
        let read = |args: &[&str]| workspace(&home, core, &destination, args);
        let copy = read(&["show"])?;
        ensure!(
            copy["cursor"] == *after && copy["items"] == original["items"],
            "restore changed items"
        );
        let added = read(&["add", "恢复后 · release"])?;
        for item in [&receipt, &added] {
            let id = item["request_id"].as_str().context("missing request id")?;
            ensure!(read(&["receipt", id])? == *item, "lost or changed receipt");
        }
        let reopened = read(&["show"])?;
        ensure!(
            reopened["cursor"] == added["cursor"]
                && reopened["items"]
                    .as_array()
                    .is_some_and(|items| items.len() == 2
                        && items.contains(&original["items"][0])
                        && items.iter().any(|item| item["title"] == "恢复后 · release"
                            && item["id"] == added["created"][0])),
            "reopen lost work"
        );
        let restored = tree(&destination)?;
        let history = Self {
            home,
            source,
            selection,
            sealed,
            backup,
            saved,
            destination,
            restored,
        };
        history.unchanged()?;
        println!(
            "Verified backup, restore, exact receipts and reopened items with the installed core"
        );
        Ok(history)
    }

    pub fn unchanged(&self) -> Result<()> {
        ensure!(
            fs::read_to_string(self.home.join(PREFS))? == DARK
                && sha256(&self.home.join(SELECTION))? == self.selection
                && tree(&self.source)? == self.sealed
                && tree(&self.backup)? == self.saved
                && tree(&self.destination)? == self.restored,
            "transaction changed workspace, backup, restored copy, selection or preferences"
        );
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
    #[ignore = "supply the current verified core in MCB_RUNTIME_DIR"]
    fn installed_core_preserves_data_through_restore() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let bin =
            PathBuf::from(std::env::var_os("MCB_RUNTIME_DIR").context("missing core directory")?)
                .join(format!("mcbtodo{}", std::env::consts::EXE_SUFFIX))
                .canonicalize()?;
        let history = History::seed(dir.path(), &bin)?;
        fs::write(history.home.join(PREFS), "changed")?;
        assert!(history.unchanged().is_err());
        Ok(())
    }
}
