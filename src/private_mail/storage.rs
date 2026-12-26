//! A bounded snapshot per principal. Readers use an atomic snapshot, writers
//! serialize the compare-and-swap on the opened private directory. A crash
//! may leave a single unpublished staging file, never an executable outbox.
use super::*;
use anyhow::bail;
use rustix::{
    fs::{
        AtFlags, CWD, Mode, OFlags, RenameFlags, ResolveFlags, openat, openat2, renameat_with,
        unlinkat,
    },
    io::Errno,
    process::geteuid,
};
use std::{
    collections::HashSet,
    fs::File,
    io::{Read, Write},
    os::unix::fs::MetadataExt,
};

const MAX_BYTES: usize = 16 * 1024 * 1024;

fn private_dir(dir: &Path) -> Result<(File, (u64, u64))> {
    ensure!(dir.is_absolute(), "私人摘录需要本机状态目录的绝对路径");
    let handle = File::from(
        openat2(
            CWD,
            dir,
            OFlags::RDONLY | OFlags::CLOEXEC | OFlags::DIRECTORY,
            Mode::empty(),
            ResolveFlags::NO_SYMLINKS,
        )
        .context("无法打开私人摘录目录，请检查路径和权限")?,
    );
    let meta = handle.metadata()?;
    ensure!(
        meta.uid() == geteuid().as_raw() && meta.mode() & 0o077 == 0,
        "私人摘录目录必须归当前用户所有且仅本人可读写"
    );
    Ok((handle, (meta.dev(), meta.ino())))
}

impl Store {
    pub(super) fn bind(dir: &Path, owner: Owner) -> Result<Self> {
        ensure!(
            [owner.user, owner.root, owner.epoch, owner.scope]
                .iter()
                .all(|id| !id.is_nil()),
            "尚未确认私人摘录的工作区及账号"
        );
        let (_, directory_id) = private_dir(dir)?;
        Ok(Self {
            owner,
            dir: dir.to_owned(),
            directory_id,
        })
    }

    fn directory(&self) -> Result<File> {
        let (dir, id) = private_dir(&self.dir)?;
        ensure!(
            id == self.directory_id,
            "私人摘录目录已更换，请重新核对账号"
        );
        Ok(dir)
    }
    pub(super) fn filename(&self) -> String {
        let Owner {
            root,
            epoch,
            user,
            scope,
        } = self.owner;
        format!("private-excerpts-{root}-{epoch}-{user}-{scope}.json")
    }

    fn load(&self, dir: &File) -> Result<Snapshot> {
        let file = match openat(
            dir,
            self.filename(),
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        ) {
            Ok(fd) => File::from(fd),
            Err(Errno::NOENT) => {
                return Ok(Snapshot {
                    version: 1,
                    owner: self.owner,
                    entries: vec![],
                });
            }
            Err(e) => return Err(e).context("私人摘录暂不可读"),
        };
        let meta = file.metadata()?;
        ensure!(
            meta.is_file()
                && meta.uid() == geteuid().as_raw()
                && meta.nlink() == 1
                && meta.mode() & 0o077 == 0,
            "私人摘录文件必须为当前用户独占的普通文件"
        );
        let mut bytes = Vec::new();
        file.take((MAX_BYTES + 1) as u64).read_to_end(&mut bytes)?;
        ensure!(bytes.len() <= MAX_BYTES, "私人摘录文件超过 16 MiB，未写入");
        let data: Snapshot = serde_json::from_slice(&bytes)
            .map_err(|_| anyhow::anyhow!("私人摘录损坏或版本不兼容，保留原文件"))?;
        ensure!(
            data.version == 1 && data.owner == self.owner,
            "私人摘录版本、账号或工作范围不匹配"
        );
        data.check()?;
        Ok(data)
    }

    pub(super) fn read(&self) -> Result<Snapshot> {
        self.load(&self.directory()?)
    }

    pub(super) fn update<T>(&self, update: impl FnOnce(&mut Snapshot) -> Result<T>) -> Result<T> {
        let dir = self.directory()?;
        dir.lock().context("无法独占私人摘录目录")?;
        let mut data = self.load(&dir)?;
        let result = update(&mut data)?;
        data.check()?;
        self.save(&dir, &data, None)?;
        Ok(result)
    }

    /// A separate, device-private copy. No credentials, source queries or
    /// executable retry material. Forgetting the original cannot recall it.
    pub fn export(&self) -> Result<PathBuf> {
        let dir = self.directory()?;
        dir.lock()?;
        let data = self.load(&dir)?;
        let name = format!("private-export-{}.json", Id::new_v4());
        self.save(&dir, &data, Some(&name))?;
        Ok(self.dir.join(name))
    }

    fn save(&self, dir: &File, data: &Snapshot, export: Option<&str>) -> Result<()> {
        let bytes = serde_json::to_vec(data)?;
        ensure!(
            bytes.len() <= MAX_BYTES,
            "私人摘录合计限 16 MiB，请先导出并精简"
        );
        let live = self.filename();
        let stage = format!(".{live}.tmp");
        match unlinkat(dir, &stage, AtFlags::empty()) {
            Ok(()) | Err(Errno::NOENT) => (),
            Err(e) => return Err(e).context("无法清理未完成的摘录暂存文件"),
        }
        let mut writer = File::from(openat(
            dir,
            &stage,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::RUSR | Mode::WUSR,
        )?);
        let save = || -> Result<()> {
            writer.write_all(&bytes)?;
            writer.sync_all()?;
            drop(writer);
            let flags = if export.is_some() {
                RenameFlags::NOREPLACE
            } else {
                RenameFlags::empty()
            };
            renameat_with(dir, &stage, dir, export.unwrap_or(&live), flags)?;
            dir.sync_all()?;
            Ok(())
        };
        if let Err(error) = save() {
            let _ = unlinkat(dir, &stage, AtFlags::empty());
            return Err(error).context("私人摘录保存未确认，请重读后核对");
        }
        Ok(())
    }
}

impl Snapshot {
    fn check(&self) -> Result<()> {
        ensure!(
            self.entries.len() <= MAX_RECORDS,
            "最多保存 4096 条私人摘录"
        );
        let mut ids = HashSet::new();
        let mut keys = HashSet::new();
        let mut requests = HashSet::new();
        for row in &self.entries {
            let key = row.message.key();
            ensure!(
                !row.id.is_nil() && ids.insert(row.id) && keys.insert(key),
                "私人摘录标识异常"
            );
            let mut versions = HashMap::new();
            let mut previous = None;
            for version in row.previous.iter().chain([&row.message]) {
                version.check()?;
                ensure!(
                    key == version.key() && previous.is_none_or(|v| v < version.revision),
                    "摘录修订次序异常"
                );
                versions.insert(version.revision, version);
                previous = Some(version.revision);
            }
            ensure!(
                row.draft.len() <= MAX_DRAFT
                    && !row.draft.contains('\0')
                    && match row.draft_revision {
                        Some(n) => !row.draft.is_empty() && versions.contains_key(&n),
                        None => row.draft.is_empty(),
                    },
                "草稿或原文修订异常"
            );
            let mut pending = false;
            for d in &row.decisions {
                ensure!(
                    d.scope == self.owner.scope && !d.work.is_nil(),
                    "关联范围或工作标识异常"
                );
                versions
                    .get(&d.revision)
                    .context("缺少原文修订")?
                    .verify(&d.excerpt)?;
                match (d.state, d.request.as_deref()) {
                    (Delivery::Linked, None) => (),
                    (Delivery::Linked, Some(_)) | (_, None) => bail!("私人关联缺少有效核对信息"),
                    (_, Some(token)) => {
                        let p: Pending = token.parse()?;
                        ensure!(requests.insert(p.id()), "重复的私人核对记录");
                    }
                }
                if d.state == Delivery::Pending {
                    ensure!(!pending, "存在重复的待核对收件");
                    pending = true;
                }
            }
        }
        Ok(())
    }
}
