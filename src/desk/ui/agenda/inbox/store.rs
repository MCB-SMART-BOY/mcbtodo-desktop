//! Device-only source excerpts and replies. Neither is a work title, an SDK
//! edit, an agent grant or a request to deliver mail.
use super::*;
use anyhow::{Context as _, Result, ensure};
use mcbtodo_client::model::WorkspacePaths;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(in crate::desk) enum Origin {
    Mail,
    Github,
    Local,
    Compute,
}

impl Origin {
    pub(super) const ALL: [Self; 4] = [Self::Mail, Self::Github, Self::Local, Self::Compute];

    pub(in crate::desk::ui) fn label(self) -> &'static str {
        match self {
            Self::Mail => "邮件与日历",
            Self::Github => "GitHub",
            Self::Local => "本地资料",
            Self::Compute => "计算节点",
        }
    }
    pub(super) fn icon(self) -> Icon {
        match self {
            Self::Mail => Icon::Inbox,
            Self::Github => Icon::Graph,
            Self::Local => Icon::File,
            Self::Compute => Icon::Scope,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Evidence {
    pub origin: Origin,
    pub author: String,
    pub text: String,
    /// An attributed quotation still needs independent verification.
    pub reported: bool,
    pub example: bool,
}

pub(super) fn example() -> Vec<Evidence> {
    [
        ("校团委 · 场地管理办公室", "各位影展筹备组成员：\n\n因一号放映厅设备维护，12 月 25 日的校园影展开幕活动调整至二号放映厅。\n\n开幕时间仍为 14:00。请更新宣传海报、入场指引及相关资料，并提前完成设备测试。感谢配合。", false),
        ("日历更新", "地点改为二号厅，原 14:00 开场时间保持不变。", false),
        ("群聊转发", "可能需要提前半小时。", true),
    ].into_iter().map(|(author,text,reported)| Evidence {
        origin: Origin::Mail, author:author.into(),text:text.into(),reported,example:true
    }).collect()
}

#[derive(Clone, Default, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Letter {
    pub address: String,
    pub subject: String,
    pub body: String,
}

impl Letter {
    pub fn copy(&self) -> String {
        format!(
            "收件人  {}\n主题  {}\n\n{}",
            self.address, self.subject, self.body
        )
    }
}

#[derive(Default)]
pub(super) struct Record {
    pub sources: Vec<Evidence>,
    pub raw: Option<String>,
    pub has_reply: bool,
}

/// Each new message gets its own pair of small files, under the SDK's private
/// state directory and its compare-and-write lock. Never identify by title.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Owner {
    root: Id,
    epoch: Id,
    user: Id,
}

impl Owner {
    fn of(desk: &Desk) -> Self {
        Self {
            root: desk.view.cursor.root,
            epoch: desk.view.cursor.epoch,
            user: desk.user_id(),
        }
    }
    fn path(self, paths: &WorkspacePaths, id: Id, kind: &str) -> PathBuf {
        let Self { root, epoch, user } = self;
        paths
            .state_dir()
            .join(format!("desktop-{kind}-{root}-{epoch}-{user}-{id}.json"))
    }
}

fn paths() -> Result<WorkspacePaths> {
    let home = std::env::home_dir().context("无法读取本机主目录")?;
    #[cfg(windows)]
    let home = home.canonicalize()?;
    Ok(WorkspacePaths::from_home(home))
}

fn load<T: serde::de::DeserializeOwned>(
    paths: &WorkspacePaths,
    path: PathBuf,
) -> Result<Option<(T, String)>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    let raw = paths.read_state_file(&path)?;
    Ok(Some((serde_json::from_str(&raw)?, raw)))
}

pub(super) fn encode<T: Serialize + ?Sized>(value: &T) -> Result<String> {
    let raw = serde_json::to_string(value)?;
    // WorkspacePaths bounds each ordinary device state file to 4096 bytes.
    ensure!(raw.len() <= 4096, "本机记录超过 4 KB，请精简正文后再保存。");
    Ok(raw)
}

pub(super) fn read_reply(desk: &Desk, id: Id) -> Result<Option<(Letter, String)>> {
    let paths = paths()?;
    load(&paths, Owner::of(desk).path(&paths, id, "reply"))
}

pub(super) fn save_reply(
    desk: &Desk,
    id: Id,
    expected: Option<&str>,
    value: &Letter,
) -> Result<()> {
    let paths = paths()?;
    let path = Owner::of(desk).path(&paths, id, "reply");
    paths
        .compare_write_state(&path, expected, encode(value)?.as_bytes())
        .context("未保存。请先复制正文，重新打开草稿并核对本机版本。")
}

#[derive(Default)]
pub(in crate::desk::ui) struct Inventory {
    records: HashMap<Id, Record>,
    pub(super) failed: HashSet<Id>,
}

impl Inventory {
    /// The calling task discards this snapshot whenever the corresponding SDK
    /// inventory is stale. Only read state for currently authorized messages.
    pub(in crate::desk::ui) fn read(desk: &Desk, env: &Environment, indices: &[usize]) -> Self {
        let mut index = Self::default();
        // A filed receipt retains its original UUID. Include these rows so
        // a saved reply is still reachable from work details after filing.
        let owner = Owner::of(desk);
        let Ok(paths) = paths() else {
            index
                .failed
                .extend(indices.iter().map(|&i| env.items[i].id));
            return index;
        };
        let paths = &paths;
        // Index only mail filenames for the active identity; don't issue two
        // filesystem probes per work on every refresh of a large workspace.
        let prefix = |kind: &str| {
            format!(
                "desktop-{kind}-{}-{}-{}-",
                owner.root, owner.epoch, owner.user
            )
        };
        let prefixes = [prefix("sources"), prefix("reply")];
        let candidates = paths.state_dir().read_dir().ok().map(|entries| {
            entries
                .flatten()
                .filter_map(|file| {
                    let name = file.file_name();
                    let stem = name.to_str()?.strip_suffix(".json")?;
                    prefixes
                        .iter()
                        .find_map(|p| stem.strip_prefix(p)?.parse::<Id>().ok())
                })
                .collect::<HashSet<_>>()
        });
        let visible = indices.iter().map(|&i| env.items[i].id).chain(
            desk.view
                .rows
                .iter()
                .filter(|r| !r.item.inbox)
                .map(|r| r.item.id),
        );
        for id in visible.filter(|id| candidates.as_ref().is_none_or(|set| set.contains(id))) {
            let source = load::<Vec<Evidence>>(paths, owner.path(paths, id, "sources"));
            let reply = owner.path(paths, id, "reply").try_exists();
            if let (Ok(sources), Ok(has_reply)) = (source, reply) {
                if sources.is_some() || has_reply {
                    let (sources, raw) = sources.unzip();
                    index.records.insert(
                        id,
                        Record {
                            sources: sources.unwrap_or_default(),
                            raw,
                            has_reply,
                        },
                    );
                }
            } else {
                index.failed.insert(id);
            }
        }
        index
    }
    pub(super) fn sources(&self, id: Id) -> &[Evidence] {
        self.records.get(&id).map_or(&[], |r| &r.sources)
    }
    pub(super) fn has_reply(&self, id: Id) -> bool {
        self.records.get(&id).is_some_and(|r| r.has_reply)
    }
    pub(super) fn mark_reply(&mut self, id: Id) {
        self.records.entry(id).or_default().has_reply = true;
    }
    pub(super) fn origin(&self, id: Id) -> Origin {
        self.sources(id).first().map_or(Origin::Local, |s| s.origin)
    }
    pub(super) fn matches(&self, id: Id, origin: Option<Origin>) -> bool {
        let sources = self.sources(id);
        origin.is_none_or(|key| {
            if sources.is_empty() {
                key == Origin::Local
            } else {
                sources.iter().any(|s| s.origin == key)
            }
        })
    }
    pub(super) fn attach(&mut self, desk: &Desk, id: Id, more: &[Evidence]) -> Result<()> {
        ensure!(
            !self.failed.contains(&id),
            "无法核对本机原文，请检查文件并重新载入。"
        );
        let record = self.records.entry(id).or_default();
        let mut next = record.sources.clone();
        for source in more {
            if !next.contains(source) {
                next.push(source.clone())
            }
        }
        if next == record.sources {
            return Ok(());
        }
        let paths = paths()?;
        let path = Owner::of(desk).path(&paths, id, "sources");
        let raw = encode(&next)?;
        paths
            .compare_write_state(&path, record.raw.as_deref(), raw.as_bytes())
            .context("原文未保存，请核对本机文件和其他窗口的修改。")?;
        record.sources = next;
        record.raw = Some(raw);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn two_same_subjects_accounts_and_recreated_workspaces_cannot_share_a_reply() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let paths = WorkspacePaths::from_home(dir.path().to_owned());
        let owner = Owner::of(&crate::desk::tests::desk());
        let first = Id::new_v4();
        let path = owner.path(&paths, first, "reply");
        let a = Letter {
            subject: "同名主题".into(),
            body: "原始草稿".into(),
            ..Default::default()
        };
        let b = Letter {
            body: "另一个窗口".into(),
            ..a.clone()
        };
        let raw = encode(&a)?;
        paths.compare_write_state(&path, None, raw.as_bytes())?;
        for other in [
            owner.path(&paths, Id::new_v4(), "reply"),
            Owner {
                user: Id::new_v4(),
                ..owner
            }
            .path(&paths, first, "reply"),
            Owner {
                epoch: Id::new_v4(),
                ..owner
            }
            .path(&paths, first, "reply"),
            Owner {
                root: Id::new_v4(),
                ..owner
            }
            .path(&paths, first, "reply"),
            owner.path(&paths, first, "sources"),
        ] {
            assert!(!other.exists());
        }
        paths.compare_write_state(&path, Some(&raw), encode(&b)?.as_bytes())?;
        assert!(
            paths
                .compare_write_state(&path, Some(&raw), raw.as_bytes())
                .is_err()
        );
        assert_eq!(load::<Letter>(&paths, path)?.unwrap().0, b);
        Ok(())
    }

    #[test]
    fn bounded_input_and_grouped_origins() {
        assert!(encode(&"a".repeat(4096)).is_err());
        let mut index = Inventory::default();
        let id = Id::new_v4();
        assert!(index.matches(id, Some(Origin::Local)));
        let mut sources = example();
        sources[2].origin = Origin::Github;
        index.records.insert(
            id,
            Record {
                sources,
                ..Default::default()
            },
        );
        assert!(index.matches(id, Some(Origin::Github)));
        assert!(index.matches(id, Some(Origin::Mail)));
        assert!(!index.matches(id, Some(Origin::Local)));
    }
}
