use super::*;
use std::{fs::File, io};

/// Keep the provider's cause until the UI boundary. Do not forward it to
/// the Activity, the workbench, logcat or the clipboard.
pub struct FileError {
    pub issue: FileIssue,
    source: Option<anyhow::Error>,
}

impl FileError {
    fn at(issue: FileIssue) -> impl FnOnce(anyhow::Error) -> Self {
        move |source| Self {
            issue,
            source: Some(source),
        }
    }
}
impl From<FileIssue> for FileError {
    fn from(issue: FileIssue) -> Self {
        Self {
            issue,
            source: None,
        }
    }
}
impl std::fmt::Debug for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.issue.fmt(f)
    }
}
impl std::fmt::Display for FileError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.issue)
    }
}
impl std::error::Error for FileError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.source.as_ref().map(|cause| cause.as_ref())
    }
}

fn preflight(doc: &mut impl Document) -> Result<(), FileError> {
    let empty = doc
        .read(|r| Ok(r.read(&mut [0])? == 0))
        .map_err(FileError::at(FileIssue::Unreadable))?;
    if !empty {
        return Err(FileIssue::Occupied.into());
    }
    Ok(())
}

pub fn send(mut source: &File, doc: &mut impl Document, expected: &str) -> Result<(), FileError> {
    use FileIssue::*;
    (|| -> Result<()> {
        ensure!(source.metadata()?.is_file());
        ensure!(copy_hash(&mut source, io::sink(), LIMIT)? == expected);
        io::Seek::rewind(&mut source)?;
        Ok(())
    })()
    .map_err(FileError::at(Source))?;
    preflight(doc)?;
    // The provider may truncate on open. From here on, even a close
    // failure after all bytes were sent is an unconfirmed write.
    let sent = doc
        .write(|w| copy_hash(&mut source, w, LIMIT))
        .map_err(FileError::at(Unconfirmed))?;
    if sent != expected {
        return Err(Unconfirmed.into());
    }
    verify(doc, None, expected)
}

/// Compare only after the provider has acknowledged the read stream's close.
/// Unlike a workspace archive, an empty text revision is legitimate.
fn verify(
    doc: &mut impl Document,
    text_len: Option<usize>,
    expected: &str,
) -> Result<(), FileError> {
    let matches = doc
        .read(|r| {
            let mut digest = Sha256::new();
            let mut buf = [0u8; 32768];
            let mut length = 0u64;
            let limit = text_len.map_or(LIMIT, |len| len as u64);
            loop {
                let count = r.read(&mut buf)?;
                if count == 0 {
                    break;
                }
                length += count as u64;
                if length > limit {
                    return Ok(false);
                }
                digest.update(&buf[..count]);
            }
            Ok(text_len.is_none_or(|n| n as u64 == length)
                && hex::encode(digest.finalize()) == expected)
        })
        .map_err(FileError::at(FileIssue::Unconfirmed))?;
    if !matches {
        return Err(FileIssue::Mismatch.into());
    }
    Ok(())
}

pub fn export_text(
    doc: &mut impl Document,
    text: &str,
    current: impl Fn() -> bool,
    authorized: impl FnOnce() -> Result<(), Access>,
) -> Result<String, FileError> {
    preflight(doc)?;
    let active = || current().then_some(()).ok_or(Access::Changed);
    active().map_err(FileIssue::Access)?;
    let mut issue = FileIssue::Unreadable;
    doc.write(|w| {
        // Recheck on both sides of the live SDK call. No text is released
        // until access is known, even if opening the output blocked.
        if let Err(denied) = active().and_then(|_| authorized()).and_then(|_| active()) {
            issue = FileIssue::Access(denied);
            bail!("document access not confirmed")
        }
        issue = FileIssue::Unconfirmed;
        w.write_all(text.as_bytes())?;
        w.flush()?;
        Ok(())
    })
    .map_err(FileError::at(issue))?;
    let expected = hex::encode(Sha256::digest(text.as_bytes()));
    verify(doc, Some(text.len()), &expected)?;
    Ok(expected)
}
