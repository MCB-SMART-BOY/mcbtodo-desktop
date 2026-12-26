//! Private, explicitly kept excerpts. Browsing an upstream archive never enters
//! this module. A record's source, account and key are personal labels, not
//! credentials, transient search results or row numbers from an archive.
mod decisions;
mod storage;
#[cfg(test)]
mod tests;

use anyhow::{Context, Result, ensure};
use mcbtodo_client::{Pending, desk::Desk, model::Id};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

const MAX_EXCERPT: usize = 8192;
const MAX_DRAFT: usize = 64 * 1024;
const MAX_RECORDS: usize = 4096;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Incoming {
    pub source: String,
    pub account: String,
    pub id: String,
    pub revision: u64,
    pub subject: String,
    pub body: String,
}

impl Incoming {
    fn key(&self) -> (&str, &str, &str) {
        (&self.source, &self.account, &self.id)
    }
    fn check(&self) -> Result<()> {
        for label in [&self.source, &self.account, &self.id] {
            ensure!(
                !label.is_empty()
                    && label.len() <= 512
                    && label.trim() == label
                    && !label.chars().any(char::is_control),
                "来源、账号和私人标识需填写简短的单行文字"
            );
        }
        ensure!(
            self.subject.len() <= 4096 && !self.subject.chars().any(char::is_control),
            "私人摘录的标题须为单行，最多 4096 字节"
        );
        ensure!(
            !self.body.trim().is_empty()
                && self.body.len() <= 128 * 1024
                && !self.body.contains('\0'),
            "请保留非空的纯文本摘录，最多 128 KiB"
        );
        Ok(())
    }
    fn verify(&self, selected: &str) -> Result<()> {
        ensure!(
            !selected.trim().is_empty()
                && selected.len() <= MAX_EXCERPT
                && self.body.contains(selected),
            "请选择当前摘录中的一段原文，最多 8192 字节"
        );
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    New,
    Archived,
    Later,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Pending,
    Shared,
    Linked,
    Rejected,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Decision {
    pub revision: u64,
    pub excerpt: String,
    pub scope: Id,
    pub work: Id,
    pub state: Delivery,
    /// The lookup carries neither credentials nor a request body.
    /// The SDK cannot turn it back into a write.
    request: Option<String>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: Id,
    pub message: Incoming,
    pub status: Status,
    pub previous: Vec<Incoming>,
    pub decisions: Vec<Decision>,
    pub draft: String,
    pub draft_revision: Option<u64>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Owner {
    root: Id,
    epoch: Id,
    user: Id,
    scope: Id,
}
impl Owner {
    fn from_desk(desk: &Desk) -> Self {
        let head = &desk.view.cursor;
        Self {
            root: head.root,
            epoch: head.epoch,
            user: desk.user_id(),
            scope: desk.scope,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    version: u8,
    owner: Owner,
    entries: Vec<Entry>,
}

impl Entry {
    fn replace(&mut self, message: Incoming) {
        self.previous
            .push(std::mem::replace(&mut self.message, message));
        self.status = Status::New;
    }
}

impl Snapshot {
    // Compare the full selected record under the writer lock, not a list
    // index or source revision alone. Independent edits can still proceed.
    fn current(&mut self, seen: &Entry) -> Result<&mut Entry> {
        self.entries
            .iter_mut()
            .find(|e| **e == *seen)
            .context("私人摘录已更改或移除，请重新载入再核对")
    }
}

#[derive(Clone)]
pub struct Store {
    owner: Owner,
    dir: PathBuf,
    directory_id: (u64, u64),
}

impl Store {
    /// Use a trusted, private device state directory outside the workspace.
    pub fn open(state_dir: &Path, desk: &Desk) -> Result<Self> {
        Self::bind(state_dir, Owner::from_desk(desk))
    }

    pub fn list(&self) -> Result<Vec<Entry>> {
        Ok(self.read()?.entries)
    }

    /// Commit an entire selected batch or none. The labels identify a
    /// personal excerpt; a correction preserves every earlier decision.
    pub fn import(&self, messages: Vec<Incoming>, history: bool) -> Result<usize> {
        ensure!(messages.len() <= MAX_RECORDS, "单次最多导入 4096 条摘录");
        self.update(|data| {
            let rows = &mut data.entries;
            let mut index: HashMap<_, _> = rows
                .iter()
                .enumerate()
                .map(|(i, e)| {
                    (
                        (
                            e.message.source.clone(),
                            e.message.account.clone(),
                            e.message.id.clone(),
                        ),
                        i,
                    )
                })
                .collect();
            let mut changed = HashMap::new();
            for (order, message) in messages.into_iter().enumerate() {
                message.check()?;
                let key = (
                    message.source.clone(),
                    message.account.clone(),
                    message.id.clone(),
                );
                let item = if let Some(&i) = index.get(&key) {
                    let item = &mut rows[i];
                    if message.revision <= item.message.revision {
                        if let Some(known) = std::iter::once(&item.message)
                            .chain(item.previous.iter())
                            .find(|m| m.revision == message.revision)
                        {
                            ensure!(
                                *known == message,
                                "标识和修订相同，内容却不同。请核对后更换标识或增加修订号"
                            );
                        }
                        continue;
                    }
                    item.replace(message);
                    item.id
                } else {
                    let id = Id::new_v4();
                    index.insert(key, rows.len());
                    rows.push(Entry {
                        id,
                        message,
                        status: if history {
                            Status::History
                        } else {
                            Status::New
                        },
                        previous: Vec::new(),
                        decisions: Vec::new(),
                        draft: String::new(),
                        draft_revision: None,
                    });
                    id
                };
                changed.insert(item, order);
            }
            rows.sort_by_key(|e| std::cmp::Reverse(changed.get(&e.id).copied()));
            Ok(changed.len())
        })
    }

    // The UI deliberately keeps no persistent external message ID. Match
    // exact personal selections under the same lock as the insertion.
    pub(crate) fn keep_selection(&self, message: Incoming) -> Result<Id> {
        message.check()?;
        self.update(|data| {
            let same = |m: &Incoming| {
                m.source == message.source
                    && m.account == message.account
                    && m.subject == message.subject
                    && m.body == message.body
            };
            if let Some(entry) = data.entries.iter().find(|e| same(&e.message)) {
                return Ok(entry.id);
            }
            ensure!(
                !data.entries.iter().any(|e| e.previous.iter().any(&same)),
                "相同选段已经更正，请核对原摘录"
            );
            let id = Id::new_v4();
            data.entries.insert(
                0,
                Entry {
                    id,
                    message,
                    status: Status::New,
                    previous: Vec::new(),
                    decisions: Vec::new(),
                    draft: String::new(),
                    draft_revision: None,
                },
            );
            Ok(id)
        })
    }

    /// Only edit a still-present record. A forgotten message cannot be
    /// resurrected by an old editor in another window.
    pub fn revise(&self, seen: &Entry, subject: &str, body: &str) -> Result<()> {
        self.update(|data| {
            let row = data.current(seen)?;
            let current = &row.message;
            ensure!(
                current.subject != subject || current.body != body,
                "摘录没有变化"
            );
            let message = Incoming {
                source: current.source.clone(),
                account: current.account.clone(),
                id: current.id.clone(),
                revision: current.revision.checked_add(1).context("修订已达上限")?,
                subject: subject.to_owned(),
                body: body.to_owned(),
            };
            message.check()?;
            row.replace(message);
            data.entries.sort_by_key(|e| e.id != seen.id);
            Ok(())
        })
    }

    pub fn mark(&self, seen: &Entry, status: Status) -> Result<()> {
        self.update(|data| {
            data.current(seen)?.status = status;
            Ok(())
        })
    }

    pub fn save_draft(&self, seen: &Entry, text: &str) -> Result<()> {
        ensure!(
            text.len() <= MAX_DRAFT && !text.contains('\0'),
            "私人草稿限 64 KiB 纯文本"
        );
        self.update(|data| {
            let row = data.current(seen)?;
            row.draft = text.to_owned();
            row.draft_revision = (!text.is_empty()).then_some(row.message.revision);
            Ok(())
        })
    }

    /// Delete the saved excerpts, drafts and private links. An outstanding
    /// write must remain traceable even if the server has stopped responding.
    pub fn forget(&self, seen: &Entry) -> Result<()> {
        self.update(|data| {
            let item = data.current(seen)?;
            ensure!(
                !item.decisions.iter().any(|d| d.state == Delivery::Pending),
                "还有一项工作收件尚待核对，请先核对原回执"
            );
            data.entries.retain(|r| r.id != seen.id);
            Ok(())
        })
    }

    /// Pure local sentence selection. Never run a model, command or tool;
    /// neither a suggestion nor a selection is persisted here.
    pub fn analyze(&self, seen: &Entry, excerpt: &str) -> Result<String> {
        self.read()?.current(seen)?.message.verify(excerpt)?;
        let terms = [
            "请", "需要", "更正", "改至", "调整", "改为", "确认", "截止", "务必", "取消", "变更",
        ];
        let line = excerpt
            .split(['。', '！', '？', '\n', '；', '!', '?'])
            .map(str::trim)
            .find(|s| terms.iter().any(|t| s.contains(t)))
            .unwrap_or_else(|| excerpt.trim().lines().next().unwrap_or_default());
        let mut chars = line.chars();
        let mut text = chars.by_ref().take(100).collect::<String>();
        if chars.next().is_some() {
            text.push('…');
        }
        Ok(format!("核对{text}"))
    }
}
