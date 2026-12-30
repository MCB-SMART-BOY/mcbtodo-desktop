//! Directory by directory, on demand. Never start an agent to index a project.
//! Port of e-agent b5b6c93 path_completion (e-agent + e-tui, MIT,
//! THIRD-PARTY-NOTICES.md). Keep substring matching and directory-first
//! ordering. Return an explicit snapshot rather than an interpolated path.
use super::*;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use rustix::fs::{Dir, FileType};
use std::os::unix::fs::MetadataExt;

mod browser;
mod completion;
pub(in crate::desk::ui::materials) use browser::Browser;
pub(in crate::desk::ui::materials) use completion::Hints;

const INSPECT: usize = 4096;
const DISPLAY: usize = 100;

fn visible(name: &str) -> bool {
    !name.starts_with('.') && !name.is_empty()
        && !name.chars().any(|c| c.is_control() ||
           matches!(c, '"' | '/' | '\\' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'))
        && !matches!(name, "node_modules" | "target" | "__pycache__" | "vendor" | "dist")
}

/// A reply never supplies an absolute path, URI, encoded separator, shell
/// expansion or directory traversal. Use the same reader as the @ picker.
pub(super) fn candidate(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 1024
        && !name.contains(['%', '?', '#', ':', '~'])
        && name
            .split('/')
            .all(|part| visible(part) && part.trim() == part && part.len() <= 255)
        && name.split('/').count() <= 33
        && picture_kind(Path::new(name)).is_ok()
}

pub(super) fn delivery(root: &File, path: &Path) -> Result<TurnAttachment> {
    ensure!(
        path.to_str().is_some_and(candidate),
        "请在当前项目中选择文件"
    );
    let folder = Folder::list(root, path.parent().context("缺少项目文件夹")?)?;
    folder
        .entries
        .iter()
        .find(|entry| !entry.directory && entry.path == path)
        .context("未在可选文件中找到此项")?
        .read(root)
}

fn open(dir: &File, path: &Path, flags: OFlags) -> rustix::io::Result<File> {
    let flags = if flags.contains(OFlags::PATH) {
        flags
    } else {
        flags | OFlags::NONBLOCK | OFlags::NOCTTY
    };
    openat2(
        dir,
        path,
        flags | OFlags::CLOEXEC,
        Mode::empty(),
        ResolveFlags::BENEATH | ResolveFlags::NO_SYMLINKS | ResolveFlags::NO_XDEV,
    )
    .map(File::from)
}

fn rule(dir: &File, here: &Path, budget: &mut u64) -> Result<Gitignore> {
    let mut builder = GitignoreBuilder::new(here);
    for name in [".gitignore", ".ignore"] {
        let file = match open(dir, Path::new(name), OFlags::RDONLY) {
            Err(rustix::io::Errno::NOENT) => continue,
            result => result?,
        };
        let meta = file.metadata()?;
        let limit = (*budget).min(65536);
        ensure!(
            meta.is_file() && meta.nlink() == 1 && meta.len() <= limit,
            "无法安全读取忽略规则"
        );
        let mut lines = String::new();
        file.take(limit + 1).read_to_string(&mut lines)?;
        ensure!(lines.len() as u64 <= limit, "忽略规则过大");
        *budget -= lines.len() as u64;
        for line in lines.lines() {
            builder.add_line(None, line).context("忽略规则无效")?;
        }
    }
    Ok(builder.build()?)
}

struct CheckedDirectory {
    handle: File,
    rules: Vec<Gitignore>,
}
impl CheckedDirectory {
    fn allows(&self, candidate: &Path, directory: bool) -> bool {
        self.rules
            .iter()
            .rev()
            .map(|g| g.matched(candidate, directory))
            .find(|m| !m.is_none())
            .is_none_or(|m| !m.is_ignore())
    }
    fn at(root: &File, path: &Path) -> Result<Self> {
        ensure!(path.components().count() <= 32, "文件夹层级过深");
        let mut budget = 256 * 1024;
        let mut here = PathBuf::new();
        let mut checked = Self {
            handle: root.try_clone()?,
            rules: vec![rule(root, &here, &mut budget)?],
        };
        for piece in path.components() {
            let Component::Normal(name) = piece else {
                bail!("请在当前项目中选择")
            };
            ensure!(name.to_str().is_some_and(visible), "不显示此目录");
            here.push(name);
            ensure!(checked.allows(&here, true), "已忽略此目录");
            checked.handle = open(root, &here, OFlags::RDONLY | OFlags::DIRECTORY)?;
            checked
                .rules
                .push(rule(&checked.handle, &here, &mut budget)?);
        }
        Ok(checked)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(in crate::desk::ui::materials) struct Entry {
    pub(in crate::desk::ui::materials) path: PathBuf,
    pub(in crate::desk::ui::materials) directory: bool,
    inode: u64,
    stamp: (i64, i64),
}

impl Entry {
    fn name(&self) -> &str {
        self.path
            .file_name()
            .and_then(|s| s.to_str())
            .expect("checked entry")
    }
    fn read(&self, root: &File) -> Result<TurnAttachment> {
        ensure!(!self.directory && visible(self.name()), "请明确选择文件");
        let parent = CheckedDirectory::at(root, self.path.parent().context("请选择文件")?)?;
        ensure!(parent.allows(&self.path, false), "此文件已被忽略");
        let file = open(&parent.handle, Path::new(self.name()), OFlags::RDONLY)?;
        let meta = file.metadata()?;
        ensure!(
            meta.is_file()
                && meta.nlink() == 1
                && meta.ino() == self.inode
                && (meta.ctime(), meta.ctime_nsec()) == self.stamp,
            "文件已变化，请重新选择"
        );
        snapshot(file, &self.path)
    }
}

struct Folder {
    path: PathBuf,
    entries: Vec<Entry>,
    truncated: bool,
}

impl Folder {
    fn list(root: &File, path: &Path) -> Result<Self> {
        let dir = CheckedDirectory::at(root, path)?;
        let mut files = Dir::read_from(&dir.handle)?;
        let mut entries = Vec::new();
        for result in files.by_ref().take(INSPECT) {
            let entry = result?;
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            let directory = entry.file_type() == FileType::Directory;
            if !visible(name) || !(directory || entry.file_type() == FileType::RegularFile) {
                continue;
            }
            let here = path.join(name);
            if !dir.allows(&here, directory) || (!directory && picture_kind(&here).is_err()) {
                continue;
            }
            // O_PATH checks the identity without opening content or triggering
            // a special file. Never traverse another filesystem.
            let Ok(info) = open(&dir.handle, Path::new(name), OFlags::PATH)
                .and_then(|f| f.metadata().map_err(|_| rustix::io::Errno::IO))
            else {
                continue;
            };
            if info.ino() != entry.ino()
                || !(if directory {
                    info.is_dir()
                } else {
                    info.is_file() && info.nlink() == 1
                })
            {
                continue;
            }
            entries.push(Entry {
                path: here,
                directory,
                inode: info.ino(),
                stamp: (info.ctime(), info.ctime_nsec()),
            });
        }
        entries.sort_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.name().cmp(b.name()))
        });
        Ok(Self {
            path: path.to_owned(),
            entries,
            truncated: files.next().is_some(),
        })
    }

    fn matches(&self, query: &str) -> Vec<&Entry> {
        let needle = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| needle.is_empty() || e.name().to_lowercase().contains(&needle))
            .take(DISPLAY)
            .collect()
    }
}

/// Never interpret an inline filename as permission to read its contents.
/// Only filter the authorized folder, then require the ordinary file click.
pub(in crate::desk::ui::materials) fn mention_path(query: &str) -> Option<(PathBuf, String)> {
    let query = query.trim();
    if query.len() > 1024 || query.starts_with('/') || query.contains(['%', '?', '#', ':', '~']) {
        return None;
    }
    let (folder, needle) = query.rsplit_once('/').unwrap_or(("", query));
    let valid = |s: &str| s.len() <= 255 && s.trim() == s && visible(s);
    if (!folder.is_empty() && (folder.split('/').count() > 32 || !folder.split('/').all(valid)))
        || (!needle.is_empty() && !valid(needle))
    {
        return None;
    }
    Some((PathBuf::from(folder), needle.to_owned()))
}

#[cfg(test)]
mod tests;
