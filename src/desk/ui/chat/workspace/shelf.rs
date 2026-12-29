//! A scope owns a local catalogue. Only explicit marks and group IDs reach
//! disk. Never serialize a title, a transcript, a draft or an agent session.
use super::*;
use anyhow::{Context as _, Result, ensure};
use mcbtodo_client::model::WorkspacePaths;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, io::ErrorKind, path::PathBuf};

#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields, default)]
pub(in crate::desk::ui::chat) struct Mark {
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub follow: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<Id>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Archive {
    v: u8,
    rows: BTreeMap<Id, Mark>,
}

struct Store {
    paths: WorkspacePaths,
    file: PathBuf,
}

impl Store {
    fn for_desk(desk: &Desk) -> Result<Self> {
        let home = std::env::home_dir().context("无法访问设备偏好")?;
        #[cfg(windows)]
        let home = home.canonicalize()?;
        let paths = WorkspacePaths::from_home(home);
        Ok(Self::at(paths, desk))
    }

    fn at(paths: WorkspacePaths, desk: &Desk) -> Self {
        let head = &desk.view.cursor;
        let file = paths.state_dir().join(format!(
            "chat-shelf-{}-{}-{}-{}.json",
            head.root,
            head.epoch,
            desk.user_id(),
            desk.scope
        ));
        Self { paths, file }
    }

    fn read(&self) -> Result<(Archive, Option<String>)> {
        let text = match self.paths.read_state_file(&self.file) {
            Ok(text) => text,
            Err(e)
                if e.downcast_ref::<std::io::Error>()
                    .is_some_and(|e| e.kind() == ErrorKind::NotFound) =>
            {
                return Ok((
                    Archive {
                        v: 1,
                        ..Default::default()
                    },
                    None,
                ));
            }
            Err(e) => return Err(e),
        };
        let data: Archive = serde_json::from_str(&text)?;
        ensure!(data.v == 1, "无法读取此版本的会话分组");
        Ok((data, Some(text)))
    }

    fn save(&self, id: Id, old: Mark, next: Mark) -> Result<Archive> {
        // Merge independent edits from other windows. Never silently undo
        // another window's change to this specific conversation.
        let (mut data, raw) = self.read()?;
        let current = data.rows.get(&id).copied().unwrap_or_default();
        ensure!(current == old || current == next, "会话标记已变化");
        if next == Mark::default() {
            data.rows.remove(&id);
        } else {
            data.rows.insert(id, next);
        }
        let bytes = serde_json::to_vec(&data)?;
        ensure!(bytes.len() <= 4096, "会话标记过多");
        self.paths
            .compare_write_state(&self.file, raw.as_deref(), &bytes)?;
        Ok(data)
    }
}

#[derive(Default)]
pub(super) struct Shelf {
    store: Option<Store>,
    data: Archive,
    pub warning: bool,
}

impl Shelf {
    pub fn load(desk: &Desk) -> Self {
        match Store::for_desk(desk).and_then(|store| Ok((store.read()?.0, store))) {
            Ok((data, store)) => Self {
                store: Some(store),
                data,
                warning: false,
            },
            Err(_) => Self {
                warning: true,
                ..Self::default()
            },
        }
    }
    pub fn get(&self, id: Id) -> Mark {
        self.data.rows.get(&id).copied().unwrap_or_default()
    }
    pub fn set(&mut self, id: Id, next: Mark) {
        let current = self.get(id);
        if current == next {
            return;
        }
        if let Some(store) = &self.store
            && let Ok(saved) = store.save(id, current, next)
        {
            self.data = saved;
            return;
        }
        // Keep an invalid, out-of-date or oversized device file untouched.
        // Retain the user's edits for this window only.
        self.warning = true;
        self.store = None;
        self.data.rows.insert(id, next);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn catalogue_is_private_bounded_and_preserves_unreadable_versions() {
        let dir = tempfile::tempdir().unwrap();
        let paths = WorkspacePaths::from_home(dir.path().to_path_buf());
        let mut desk = crate::desk::tests::desk();
        let store = Store::at(paths.clone(), &desk);
        let id = Id::new_v4();
        let pin = Mark {
            pinned: true,
            ..Mark::default()
        };
        let follow = Mark {
            follow: true,
            ..Mark::default()
        };
        store.save(id, Mark::default(), pin).unwrap();
        let second = Id::new_v4();
        store.save(second, Mark::default(), follow).unwrap();
        assert!(store.save(id, Mark::default(), follow).is_err());
        assert!(store.read().unwrap().0.rows[&id].pinned);
        let (data, old) = store.read().unwrap();
        assert_eq!(data.rows.len(), 2);
        assert!(!old.as_ref().unwrap().contains("title"));
        desk.scope = Id::new_v4();
        assert!(
            Store::at(paths.clone(), &desk)
                .read()
                .unwrap()
                .0
                .rows
                .is_empty()
        );
        paths
            .compare_write_state(&store.file, old.as_deref(), br#"{"v":2,"rows":{}}"#)
            .unwrap();
        assert!(store.save(id, pin, follow).is_err());
        assert_eq!(
            paths.read_state_file(&store.file).unwrap(),
            r#"{"v":2,"rows":{}}"#
        );
    }
}
