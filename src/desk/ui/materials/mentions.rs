//! Inline suggestions only project authorized metadata already in this window.
//! Keys address a reviewed batch, never a mutable row in a later inventory.
use super::*;

const LIMIT: usize = 12;

/// A successful delayed operation may consume only the exact editor token
/// selected by the user. Merely opening a loading sheet is not success.
pub(in crate::desk::ui) struct PendingMention {
    input: Entity<TextareaState>,
    cursor: usize,
    version: u64,
    sigil: char,
}

impl PendingMention {
    fn capture(app: &Workbench, sigil: char, cx: &App) -> Self {
        Self {
            input: app.input.clone(),
            cursor: app.input.read(cx).cursor(),
            version: app.input_version,
            sigil,
        }
    }

    fn current(&self, app: &Workbench, cx: &App) -> bool {
        self.input == app.input
            && self.version == app.input_version
            && self.cursor == self.input.read(cx).cursor()
            && self.input.read(cx).selected_range().is_empty()
            && !app.chat_input_composing(cx)
    }

    pub(in crate::desk::ui) fn clear(
        &self,
        app: &mut Workbench,
        w: &mut Window,
        cx: &mut Context<Workbench>,
    ) -> bool {
        self.current(app, cx) && app.clear_mention(self.sigil, self.version, w, cx)
    }
}

#[derive(Clone, PartialEq, Eq)]
enum Action {
    Add(Target),
    Browse,
    #[cfg(target_os = "linux")]
    Project,
    #[cfg(target_os = "linux")]
    Path(files::project::Entry),
    #[cfg(all(feature = "team", target_os = "linux"))]
    Skill(String),
}

#[derive(PartialEq, Eq)]
struct Choice {
    title: String,
    detail: String,
    action: Action,
}

pub(super) struct Batch {
    recipient: Recipient,
    seen: Observation,
    version: u64,
    sigil: char,
    query: String,
    token: Id,
    choices: Vec<Choice>,
}

impl Batch {
    fn current(&self, desk: &Desk, version: u64, sigil: char) -> bool {
        self.version == version
            && self.sigil == sigil
            && self.seen.is_current(desk)
            && self.recipient == Recipient::current(desk)
    }

    fn rows(&self) -> Vec<Mention> {
        self.choices
            .iter()
            .enumerate()
            .map(|(i, choice)| Mention {
                key: format!("{}:{i}", self.token),
                title: choice.title.clone(),
                detail: choice.detail.clone(),
            })
            .collect()
    }

    fn action(&self, key: &str) -> Option<Action> {
        let (token, index) = key.split_once(':')?;
        if token != self.token.to_string() {
            return None;
        }
        Some(
            self.choices
                .get(index.parse::<usize>().ok()?)?
                .action
                .clone(),
        )
    }
}

fn rank(title: &str, aliases: &str, query: &str) -> Option<u8> {
    if query.is_empty() {
        return Some(0);
    }
    let text = title.to_lowercase();
    if text == query {
        Some(0)
    } else if text.starts_with(query) {
        Some(1)
    } else if text.contains(query) {
        Some(2)
    } else if aliases
        .split_whitespace()
        .any(|word| word.starts_with(query))
    {
        Some(3)
    } else {
        None
    }
}

fn material_choices(targets: Vec<Target>, query: &str, limit: usize) -> Vec<Choice> {
    let mut hits = targets
        .into_iter()
        .filter_map(|t| {
            let aliases = match t.source {
                SearchSource::Work { .. } => "工作 任务 待办 work task todo",
                SearchSource::Note { .. } => "资料 文档 笔记 note document doc",
                #[cfg(feature = "inbox")]
                SearchSource::Inbox { .. } => "收件 inbox",
            };
            let score = rank(&t.title, aliases, query).or_else(|| {
                let prefix = query.strip_prefix('#')?;
                t.source.id().to_string().starts_with(prefix).then_some(3)
            })?;
            Some((score, t))
        })
        .collect::<Vec<_>>();
    hits.sort_by_key(|(score, _)| *score);
    // Do not let a large work queue completely bury the first document.
    if query.is_empty()
        && limit > 1
        && let Some(i) = hits
            .iter()
            .position(|(_, t)| matches!(t.source, SearchSource::Note { .. }))
        && i > 1
    {
        hits[1..=i].rotate_right(1);
    }
    hits.truncate(limit);
    let ids = hits
        .iter()
        .map(|(_, t)| t.source.id().to_string())
        .collect::<Vec<_>>();
    hits.into_iter()
        .zip(&ids)
        .map(|((_, t), id)| {
            let short = &id[..8];
            let code = if ids
                .iter()
                .any(|other| other != id && other.starts_with(short))
            {
                id
            } else {
                short
            };
            Choice {
                title: crate::reading::plain(&t.title),
                detail: format!("{} · #{code}", t.source.label().0),
                action: Action::Add(t),
            }
        })
        .collect()
}

#[cfg(all(feature = "team", target_os = "linux"))]
fn skill_choices(names: &[String], query: &str) -> Vec<Choice> {
    let mut matches = names
        .iter()
        .filter_map(|name| {
            let title = agents::skill_name(name);
            Some((
                rank(title, "", query).or_else(|| rank(name, "", query))?,
                Choice {
                    title: title.to_owned(),
                    detail: format!("技能 · {name} · 查看全文"),
                    action: Action::Skill(name.clone()),
                },
            ))
        })
        .collect::<Vec<_>>();
    matches.sort_by_key(|(score, _)| *score);
    let mut rows = matches
        .into_iter()
        .take(LIMIT - 1)
        .map(|(_, choice)| choice)
        .collect::<Vec<_>>();
    rows.push(Choice {
        title: "检索 Vault 技能…".into(),
        detail: "核对原文后选用".into(),
        action: Action::Skill(query.to_owned()),
    });
    rows
}

impl Workbench {
    pub(in crate::desk::ui) fn ready_for_mentions(&self) -> bool {
        self.page == Page::Chat
            && !self.sending
            && !self.parked()
            && !self.read_denied
            && self.offline.is_none()
            && self.materials.pending.is_none()
            && !self.materials.open
            && !self.workspace_open
            && !self.checking_vault_permission()
    }

    pub(in crate::desk::ui) fn permits_material(&self) -> bool {
        (self.shown.agent_name() == "local" || self.shown.agent_access().blocked(true).is_none())
            && self
                .materials
                .recipient
                .as_ref()
                .is_none_or(|r| *r == Recipient::current(&self.shown))
    }

    pub(in crate::desk::ui) fn prepare_mentions(
        &mut self,
        _query: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ready_for_mentions() || !self.permits_material() || self.chat_input_composing(cx) {
            return;
        }
        #[cfg(target_os = "linux")]
        self.prepare_project_mentions(_query, cx);
        if self.room.visible_env(&self.shown).is_some()
            || self
                .materials
                .preparing
                .as_ref()
                .is_some_and(|seen| seen.is_current(&self.shown))
        {
            return;
        }
        self.materials.preparing = Some(Observation::capture(&self.shown));
        self.refresh_room(w, cx);
    }

    #[cfg(all(feature = "team", target_os = "linux"))]
    pub(in crate::desk::ui) fn skills_available(&self) -> bool {
        self.shown.agent_name() != "local"
            && self.shown.is_owner()
            && self.shown.session_id().is_none()
            && self.shown.agent_access().blocked(true).is_none()
    }

    fn mention_choices(&self, sigil: char, query: &str) -> Vec<Choice> {
        let q = query.trim().to_lowercase();
        #[cfg(all(feature = "team", target_os = "linux"))]
        if sigil == '$' && self.skills_available() {
            return skill_choices(self.visible_skill_names(), &q);
        }
        if sigil != '@' {
            return Vec::new();
        }
        let mut actions = Vec::new();
        #[cfg(target_os = "linux")]
        if self.project_mentions_allowed() && files::project::mention_path(query).is_some() {
            actions.push(Choice {
                title: "浏览项目文件…".into(),
                detail: "在已选项目查找，点选后读取".into(),
                action: Action::Project,
            });
        }
        actions.push(Choice {
            title: "浏览全部材料…".into(),
            detail: "工作、资料与已选材料".into(),
            action: Action::Browse,
        });
        if !self.permits_material() {
            return actions;
        }
        let mut targets = self.targets();
        targets.retain(|t| {
            !self
                .materials
                .items
                .iter()
                .any(|m| m.target.source.id() == t.source.id())
        });
        let mut rows = Vec::new();
        #[cfg(target_os = "linux")]
        if self.project_mentions_allowed() {
            let limit = if q.is_empty() {
                3
            } else if q.contains('/') {
                LIMIT - actions.len()
            } else {
                6
            };
            for entry in self.project_matches(query).iter().take(limit) {
                rows.push(Choice {
                    title: format!(
                        "{}{}",
                        entry.path.display(),
                        if entry.directory { "/" } else { "" }
                    ),
                    detail: if entry.directory {
                        "项目目录 · 继续查找"
                    } else {
                        "项目文件 · 核对快照"
                    }
                    .into(),
                    action: Action::Path(entry.clone()),
                });
            }
        }
        let cards = material_choices(targets, &q, LIMIT - actions.len() - rows.len());
        if q.is_empty() {
            // Include both material kinds and a project entry above the fold.
            let mut cards = cards.into_iter();
            rows.splice(0..0, cards.by_ref().take(2));
            rows.extend(cards);
        } else {
            rows.extend(cards);
            if !q.contains('/') {
                rows.sort_by_key(|row| rank(row.title.trim_end_matches('/'), "", &q).unwrap_or(3));
            }
        }
        rows.extend(actions);
        rows
    }

    pub(in crate::desk::ui) fn mentions(&self, sigil: char, query: &str) -> Vec<Mention> {
        if !self.ready_for_mentions() || query.len() > 1024 {
            return vec![];
        }
        let choices = self.mention_choices(sigil, query);
        let mut cache = self.materials.mentions.borrow_mut();
        if let Some(batch) = cache.as_ref()
            && batch.current(&self.shown, self.input_version, sigil)
            && batch.query == query
            && batch.choices == choices
        {
            return batch.rows();
        }
        cache
            .insert(Batch {
                recipient: Recipient::current(&self.shown),
                seen: Observation::capture(&self.shown),
                version: self.input_version,
                sigil,
                query: query.to_owned(),
                token: Id::new_v4(),
                choices,
            })
            .rows()
    }

    pub(in crate::desk::ui) fn choose_mention(
        &mut self,
        sigil: char,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.ready_for_mentions() || self.chat_input_composing(cx) {
            return false;
        }
        let Some(batch) = self
            .materials
            .mentions
            .take()
            .filter(|b| b.current(&self.shown, self.input_version, sigil))
        else {
            return false;
        };
        let Some(action) = batch.action(key) else {
            return false;
        };
        if !self
            .mention_choices(sigil, &batch.query)
            .iter()
            .any(|choice| choice.action == action)
        {
            return false;
        }
        match action {
            Action::Browse => self.open_materials(w, cx),
            #[cfg(target_os = "linux")]
            Action::Project => {
                let Some((folder, needle)) = files::project::mention_path(&batch.query) else {
                    return false;
                };
                let edit = PendingMention::capture(self, sigil, cx);
                self.browse_project_query(folder, needle, Some(edit), w, cx);
                return false;
            }
            #[cfg(target_os = "linux")]
            Action::Path(entry) => {
                if entry.directory {
                    if let Some(text) = entry.inline_directory() {
                        self.replace_mention('@', batch.version, &text, w, cx);
                    } else {
                        let edit = PendingMention::capture(self, sigil, cx);
                        self.browse_project_query(entry.path, String::new(), Some(edit), w, cx);
                    }
                } else {
                    let edit = PendingMention::capture(self, sigil, cx);
                    self.preview_project_file(entry, Some(edit), w, cx);
                }
                return false;
            }
            #[cfg(all(feature = "team", target_os = "linux"))]
            Action::Skill(query) => {
                let edit = PendingMention::capture(self, sigil, cx);
                self.review_skills(false, Some((query, edit)), w, cx);
                return false;
            }
            Action::Add(target) => {
                if let Some(body) = self.material_text(&target) {
                    self.materials.add(target, &body, &self.shown);
                    self.chat_panels.cancel_timing();
                    self.error = None;
                    cx.notify();
                } else {
                    if let SearchSource::Note { id, revision } = target.source {
                        self.read_mention(target, id, revision, w, cx);
                    }
                    return false;
                }
            }
        }
        true
    }

    fn read_mention(
        &mut self,
        t: Target,
        id: Id,
        revision: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ticket = Id::new_v4();
        let edit = PendingMention::capture(self, '@', cx);
        let desk = Arc::clone(&self.shown);
        let recipient = Recipient::current(&desk);
        self.materials.pending = Some(ticket);
        self.chat_panels.cancel_timing();
        cx.notify();
        cx.spawn_in(w, async move |this, cx| {
            let body = cx
                .background_spawn(async move { desk.read_resource(id, revision) })
                .await;
            let _ = this.update_in(cx, |app, w, cx| {
                if app.materials.pending != Some(ticket) {
                    return;
                }
                app.materials.pending = None;
                if !edit.current(app, cx)
                    || !app.ready_for_mentions()
                    || Recipient::current(&app.shown) != recipient
                {
                    cx.notify();
                    return;
                }
                if let Ok(body) = body
                    && app.permits_material()
                    && app.targets().contains(&t)
                    && edit.clear(app, w, cx)
                {
                    app.materials.add(t, &body, &app.shown);
                    app.error = None;
                } else {
                    app.error = Some("资料读取失败，或版本、权限已变化。请重新选择。".into());
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests;
