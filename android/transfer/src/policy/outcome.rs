use super::*;
use std::fs::{self, File};

/// Keep the opened file alive until dismissal so that a retry cannot
/// mistake a new export (even one with identical contents) for this one.
/// Calls run under the same IO lock as the owner handoff.
pub struct PrivateCopy {
    file: File,
    name: &'static str,
}

impl PrivateCopy {
    fn open(home: &Path, name: &'static str) -> Result<Self> {
        let path = home.join(name);
        ensure!(path.symlink_metadata()?.is_file());
        Ok(Self {
            file: File::open(path)?,
            name,
        })
    }

    pub fn remove(&self, home: &Path) -> Result<()> {
        let path = home.join(self.name);
        let meta = match path.symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            other => other?,
        };
        ensure!(meta.is_file());
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let original = self.file.metadata()?;
            ensure!((meta.dev(), meta.ino()) == (original.dev(), original.ino()));
            fs::remove_file(path)?;
            Ok(())
        }
        #[cfg(not(unix))]
        bail!("file identity unavailable")
    }
}

/// The primary result and any cleanup warning cross the worker/UI boundary
/// together. A warning never turns an already verified export into a retry.
pub struct Completion {
    pub action: Action,
    pub cleanup_pending: bool,
    pub retry: Option<PrivateCopy>,
}

impl From<Action> for Completion {
    fn from(action: Action) -> Self {
        Self {
            action,
            cleanup_pending: false,
            retry: None,
        }
    }
}

impl Completion {
    pub fn panel(self, flow: Flow, staged: bool) -> Result<Panel> {
        let mut screen = panel(self.action, flow, staged)?;
        if self.cleanup_pending {
            screen
                .message
                .push_str("\n\n应用内仍有临时文件待清理。请保留应用数据，无需因此重复操作。");
        }
        Ok(screen)
    }

    fn cleanup(&mut self, home: &Path, copy: PrivateCopy) {
        if copy.remove(home).is_err() {
            self.cleanup_pending = true;
            self.retry = Some(copy);
        }
    }

    pub fn cleanup_input(mut self, home: &Path) -> Self {
        match PrivateCopy::open(home, INPUT) {
            Ok(copy) => self.cleanup(home, copy),
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound) => {}
            Err(_) => self.cleanup_pending = true,
        }
        self
    }
}

/// Process only a current owner reply. Never delete a previous export on
/// lock contention, rejection, an unexpected reply, or an unknown stage.
pub fn export_archive(
    home: &Path,
    flow: Flow,
    reply: Value,
    doc: &mut impl Document,
) -> Completion {
    let reason = OwnerFailure::from_reply(&reply);
    let mut done = Completion::from(Action::Failed(Problem::Owner(reason)));
    done.cleanup_pending = reply["warning"] == "private_cleanup";
    if !matches!(flow, Flow::Backup | Flow::Lab) {
        return done;
    }
    let receipt = export_receipt(&reply, flow).ok();
    if receipt.is_none()
        && (reason != OwnerFailure::Sync
            || reply.get("sha256").is_some()
            || reply.get("count").is_some())
    {
        return done;
    }
    let copy = match PrivateCopy::open(home, OUTPUT) {
        Ok(copy) => copy,
        Err(error) => {
            if receipt.is_some() {
                done.action = Action::Failed(Problem::File(FileIssue::Source));
            }
            done.cleanup_pending |= !error
                .downcast_ref::<std::io::Error>()
                .is_some_and(|err| err.kind() == std::io::ErrorKind::NotFound);
            return done;
        }
    };
    if let Some((digest, count)) = receipt {
        done.action = match send(&copy.file, doc, digest) {
            Ok(()) => Action::Saved(digest.into(), count),
            Err(error) => Action::Failed(Problem::File(error.issue)),
        };
    }
    done.cleanup(home, copy);
    done
}

#[cfg(all(unix, test))]
#[test]
fn deferred_unlink_does_not_remove_an_identical_replacement() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(OUTPUT);
    fs::write(&path, b"identical")?;
    let pending = PrivateCopy::open(dir.path(), OUTPUT)?;
    fs::remove_file(&path)?;
    fs::write(&path, b"identical")?;
    assert!(pending.remove(dir.path()).is_err());
    assert_eq!(fs::read(path)?, b"identical");
    Ok(())
}
