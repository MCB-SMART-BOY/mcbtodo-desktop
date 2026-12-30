//! A transient projection for one query. Never retain bodies, tool messages,
//! credentials or draft fields here. The daemon chooses the readable set.
use super::*;
use anyhow::ensure;
use mcbtodo_client::model::{
    planning::{DayPlan, PlanSummary},
    workspace::WorkItem,
};
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    Ready(SearchSource),
    OtherScope,
    NoText,
}

#[derive(Default)]
pub(super) struct Documents {
    pub(super) titles: Vec<(Id, String)>,
    pub(super) excerpts: HashMap<Target, String>,
    pub(super) extra: Vec<Hit>,
    pub(super) literal: String,
    positions: HashMap<Id, (usize, usize)>,
    passages: HashMap<Id, Passage>,
    homes: HashMap<Id, String>,
    readable: HashSet<Id>,
    pub(super) options: HashMap<Target, Choice>,
}

impl Documents {
    fn document(&mut self, q: &Query, id: Id, title: Option<&str>, body: Option<&str>) {
        self.titles
            .push((id, materials::note_title(id, title, body)));
        if let Some(text) = body {
            self.readable.insert(id);
            self.match_body(q, id, text);
        }
    }

    fn match_body(&mut self, q: &Query, id: Id, text: &str) {
        if let Some(hit) = q.excerpt(text) {
            // The reader uses zero-based source lines, never folded row numbers.
            // A fuzzy match has no reliable literal position.
            if !self.literal.is_empty() {
                let mut matches = text.match_indices(&self.literal);
                if let Some((at, _)) = matches.next() {
                    let line = text[..at].bytes().filter(|&b| b == b'\n').count();
                    self.positions.insert(id, (line, 1 + matches.count()));
                }
            }
            self.excerpts.insert(Target::Resource(id), hit);
        }
    }

    // scan_materials has already counted local documents, including formats
    // for which it returns only metadata. Never extend a ticket's Notes budget.
    pub(super) fn complete_inventory(
        &mut self,
        desk: &Desk,
        env: &Environment,
        q: &Query,
        coverage: &mut Coverage,
        branch_docs: bool,
        mut read: impl FnMut(Id, Id) -> anyhow::Result<Option<String>>,
    ) -> anyhow::Result<()> {
        use mcbtodo_client::model::workspace::RelationKind;
        // The authorized forest is parent-first. Never bridge an absent
        // ancestor through a saved fold, collection or description link.
        let mut branch = HashSet::new();
        if branch_docs {
            for scope in &env.scopes {
                if scope.id == desk.scope || scope.home.is_some_and(|id| branch.contains(&id)) {
                    branch.insert(scope.id);
                }
            }
            let ids: HashSet<_> = env
                .resources
                .iter()
                .filter(|r| branch.contains(&r.home))
                .map(|r| r.id)
                .collect();
            self.titles.retain(|(id, _)| ids.contains(id));
            self.readable.retain(|id| ids.contains(id));
            self.excerpts
                .retain(|target, _| matches!(target, Target::Resource(id) if ids.contains(id)));
            coverage.documents = self.titles.len();
            coverage.bodies = self.readable.len();
        }
        let mut local: HashSet<_> = self.titles.iter().map(|(id, _)| *id).collect();
        let scopes: HashSet<_> = env.scopes.iter().map(|s| s.id).collect();
        let mut descriptions = HashMap::new();
        for link in &env.relations {
            if link.kind == RelationKind::Describes {
                let kind = if scopes.contains(&link.source) {
                    "范围说明"
                } else {
                    "工作说明"
                };
                descriptions.entry(link.target).or_insert(kind);
            }
        }
        let mut names = HashMap::new();
        for doc in &env.resources {
            if branch_docs && !branch.contains(&doc.home) {
                continue;
            }
            let id = doc.id;
            let target = Target::Resource(id);
            let media = doc.media.split(';').next().unwrap_or_default().trim();
            let typst = matches!(media, "text/typst" | "text/x-typst" | "application/typst");
            let missing = env.editable && local.insert(id);
            if missing {
                coverage.documents += 1;
                let title = env.labels.get(&id).map(String::as_str);
                let body = if matches!(media, "text/plain" | "text/markdown") {
                    read(id, doc.revision)?
                } else {
                    None
                };
                coverage.bodies += usize::from(body.is_some());
                self.document(q, id, title, body.as_deref());
            }
            let home = names
                .entry(doc.home)
                .or_insert_with(|| agenda::scope_name(desk, doc.home));
            let context = descriptions
                .get(&id)
                .map_or_else(|| home.clone(), |kind| format!("{home} · {kind}"));
            self.homes.insert(id, context);
            // Never infer Markdown headings from Typst, evaluate source,
            // or offer it as an AI attachment.
            if typst
                && env.editable
                && !self.readable.contains(&id)
                && let Some(text) = read(id, doc.revision)?
            {
                coverage.bodies += 1;
                self.match_body(q, id, &text);
            }
            if let Some((line, count)) = self.positions.remove(&id) {
                self.passages.insert(
                    id,
                    Passage {
                        revision: doc.revision,
                        line,
                        count,
                    },
                );
            }
            if branch_docs || typst {
                continue;
            }
            let option = if doc.home != desk.scope {
                Choice::OtherScope
            } else if !self.readable.contains(&id) {
                Choice::NoText
            } else {
                Choice::Ready(SearchSource::Note {
                    id,
                    revision: doc.revision,
                })
            };
            self.options.insert(target, option);
        }
        Ok(())
    }

    fn detail(&mut self, q: &Query, scope: Id, p: &DayPlan) {
        let snippet = p
            .rows
            .iter()
            .flat_map(|row| [&row.title, &row.before, &row.after])
            .find_map(|s| q.excerpt(s))
            .or_else(|| {
                p.conflicts
                    .iter()
                    .find_map(|c| q.excerpt(&crate::plan_feedback::conflict_label(c, p)))
            })
            .or_else(|| {
                p.issues
                    .iter()
                    .find_map(|i| q.excerpt(&crate::plan_feedback::issue_label(i, p, false)))
            });
        if let Some(text) = snippet {
            self.excerpts.insert(Target::Plan(scope, p.id), text);
        }
    }
}

pub(super) struct Sources {
    pub(super) branch_docs: bool,
    pub(super) local_models: Vec<&'static str>,
    pub(super) desk: Arc<Desk>,
    pub(super) docs: Documents,
    #[cfg(feature = "team")]
    pub(super) actors: HashMap<Id, String>,
    #[cfg(feature = "inbox")]
    pub(super) inbox: Vec<(Id, String)>,
}

struct Matches<'a> {
    q: &'a Query,
    hits: Vec<Hit>,
}

impl Matches<'_> {
    fn add(&mut self, target: Target, title: &str, note: &str, fragment: Option<String>) {
        let rank = target
            .id()
            .map_or_else(|| self.q.title(title), |id| self.q.rank(id, title));
        let fragment = fragment.or_else(|| self.q.excerpt(note));
        if let Some(rank) = rank.or_else(|| fragment.as_ref().map(|_| 6)) {
            let note = match fragment {
                Some(part) if !note.contains(&part) => match target {
                    Target::Resource(_) => format!("{note} · {part}"),
                    _ => format!("{part} · {note}"),
                },
                _ => note.to_owned(),
            };
            self.hits.push(Hit {
                passage: None,
                target,
                title: title.to_owned(),
                note,
                rank,
            });
        }
    }
    fn plan(&mut self, scope: Id, home: &str, p: &PlanSummary, docs: &Documents) {
        let title = p
            .first_selected
            .as_ref()
            .map(|h| h.title.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&p.source);
        let target = Target::Plan(scope, p.id);
        self.add(
            target,
            title,
            &format!(
                "{home} · {} · 已选 {}/{} 项",
                plan_status(p.status, false),
                p.selected,
                p.total
            ),
            docs.excerpts
                .get(&target)
                .cloned()
                .or_else(|| self.q.excerpt(&p.source)),
        );
    }
    fn conversations(&mut self, desk: &Desk) {
        // A named conversation can be saved before its first message.
        for c in desk
            .conversations()
            .into_iter()
            .filter(|c| c.updated != 0 || c.count > 0)
        {
            self.add(
                Target::Chat(desk.scope, c.id),
                &c.title,
                &format!("{} · {} 条消息", desk.scope_label(), c.count),
                None,
            );
        }
    }

    fn work(&mut self, src: &Sources, item: &WorkItem, state: &str) {
        let desk = &src.desk;
        let home = agenda::scope_name(desk, item.home);
        if item.inbox {
            #[cfg(feature = "inbox")]
            self.add(
                Target::Inbox(item.id),
                &item.title,
                &format!("{home} · 待整理"),
                None,
            );
            return;
        }
        let mut note = format!("{home} · {state}");
        #[cfg(feature = "team")]
        {
            let a = &item.execution.assignment;
            for who in a.executor.iter().chain(&a.reviewer).chain(&a.observers) {
                note.push_str(" · ");
                note.push_str(&src.actor(who, item.execution.assigned_by));
            }
        }
        if let Some(date) = item.due {
            note.push_str(&format!(" · {date} 截止"));
        }
        let mut date_match = None;
        for (i, b) in item.blocks().enumerate() {
            let start = b.start.with_timezone(&desk.zone);
            let end = b.end.with_timezone(&desk.zone);
            let interval = format!(
                "{} – {}",
                start.format("%Y-%m-%d %H:%M"),
                end.format("%Y-%m-%d %H:%M")
            );
            if i == 0 {
                note.push_str(&format!(" · {interval}"));
            }
            if let Some(text) = self.q.excerpt(&interval) {
                date_match = Some(text);
                break;
            }
        }
        self.add(Target::Work(item.id), &item.title, &note, date_match);
        #[cfg(feature = "team")]
        if !self.q.is_empty() {
            for (i, run) in item.execution.runs.iter().enumerate() {
                let actor = src.actor(&run.executor, Some(run.assigned_by));
                let performed = run
                    .started
                    .with_timezone(&desk.zone)
                    .format("%Y-%m-%d %H:%M");
                self.add(
                    Target::Run {
                        home: item.home,
                        item: item.id,
                        run: run.id,
                    },
                    &item.title,
                    &format!(
                        "{home} · 第 {} 次 · {} · {actor} · {performed}",
                        i + 1,
                        team::status(run.status)
                    ),
                    self.q
                        .excerpt(&run.result)
                        .or_else(|| self.q.excerpt(&run.feedback)),
                );
            }
        }
    }
}

impl Sources {
    #[cfg(feature = "team")]
    fn actor(&self, person: &mcbtodo_client::desk::Performer, by: Option<Id>) -> String {
        use mcbtodo_client::desk::Performer;
        let actor = team::actor(person, by, self.desk.user_id());
        match &actor {
            Performer::Me => format!("我 · {}", self.desk.user_name()),
            Performer::Member(id) if self.actors.contains_key(id) => self.actors[id].clone(),
            _ => team::label(&actor),
        }
    }

    pub(super) fn new(desk: Arc<Desk>) -> Self {
        Self {
            desk,
            branch_docs: false,
            local_models: Vec::new(),
            docs: Documents::default(),
            #[cfg(feature = "team")]
            actors: HashMap::new(),
            #[cfg(feature = "inbox")]
            inbox: vec![],
        }
    }

    pub(super) fn suggestions(&mut self) -> anyhow::Result<()> {
        let env = self.desk.environment()?;
        let scope = self.desk.scope;
        self.docs.titles = mcbtodo_client::desk::environment::visible_documents(&env, scope)
            .into_iter()
            .filter_map(|id| Some((id, env.labels.get(&id)?.clone())))
            .collect();
        #[cfg(feature = "inbox")]
        {
            self.inbox = agenda::inbox_indices(&env, scope)
                .into_iter()
                .map(|n| (env.items[n].id, env.items[n].title.clone()))
                .collect();
        }
        Ok(())
    }

    pub(super) fn full_text(
        &mut self,
        query: &str,
        cancelled: impl Fn() -> bool,
    ) -> anyhow::Result<(Environment, String, bool)> {
        let q = Query::new(query);
        let mut docs = Documents {
            literal: query.trim().to_owned(),
            ..Default::default()
        };
        let desk = &self.desk;
        // ScopeNotes decides the exact per-revision body budget for members.
        // It must never be supplemented by a raw owner or filesystem read.
        let (env, mut coverage) = desk.scan_materials(&cancelled, |source| match source {
            Material::Document { id, title, text } => docs.document(&q, id, title, text),
            Material::Plan(p) if !self.branch_docs => docs.detail(&q, desk.scope, p),
            Material::Plan(_) => (),
        })?;
        docs.complete_inventory(
            desk,
            &env,
            &q,
            &mut coverage,
            self.branch_docs,
            |id, revision| {
                ensure!(!cancelled(), "查找已取消");
                Ok(desk.read_resource(id, revision).ok())
            },
        )?;
        if self.branch_docs {
            ensure!(
                !cancelled() && desk.environment()?.cursor == env.cursor,
                "权限或资料已变化"
            );
            let partial = coverage.notes_denied
                || coverage.omitted > 0
                || coverage.documents > coverage.bodies;
            let status = coverage_text(&coverage, true);
            self.docs = docs;
            return Ok((env, status, partial));
        }
        let mut extra = Matches {
            q: &q,
            hits: vec![],
        };
        let mut gaps = 0;
        #[cfg(feature = "team")]
        self.actors.clear();
        let mut chat_gap = desk.conversation_warning().is_some();
        #[cfg(feature = "team")]
        let team_gap = if env.editable {
            match desk.scope_access() {
                Ok(access) if access.cursor == env.cursor && access.scope == desk.scope => {
                    self.actors
                        .extend(access.users.into_iter().map(|u| (u.id, u.name)));
                    false
                }
                _ => true,
            }
        } else {
            match desk.scope_members() {
                Ok(rows) => {
                    self.actors = rows.into_iter().map(|u| (u.id, u.name)).collect();
                    false
                }
                Err(_) => true,
            }
        };
        // Build from the full inventory. The view can be a collected subset
        // and has no inbox. Preserve its readiness only for rows it includes.
        let here: HashSet<_> = desk
            .view
            .rows
            .iter()
            .filter(|r| !r.item.inbox)
            .map(|r| r.item.id)
            .collect();
        #[cfg(feature = "inbox")]
        self.inbox.clear();
        for item in &env.items {
            ensure!(!cancelled(), "查找已取消");
            let (id, rev) = (item.id, item.rev);
            let (target, source) = if item.inbox {
                #[cfg(feature = "inbox")]
                {
                    (Target::Inbox(id), SearchSource::Inbox { id, rev })
                }
                #[cfg(not(feature = "inbox"))]
                continue;
            } else {
                (Target::Work(id), SearchSource::Work { id, rev })
            };
            docs.options.insert(
                target,
                if item.home == desk.scope {
                    Choice::Ready(source)
                } else {
                    Choice::OtherScope
                },
            );
            if !here.contains(&item.id) {
                extra.work(self, item, inspect::work_status(item.status));
            }
        }
        // The authorized directory is one scope for a member. An independent
        // view never changes the live workbench, its selected plan or drafts.
        for scope in &env.scopes {
            ensure!(!cancelled(), "查找已取消");
            let name = desk.scope_path(scope.id);
            let kind = if scope.project.is_some() {
                "项目"
            } else {
                "范围"
            };
            let detail = format!("{kind} · {name}{}", desk.project_dates(scope.id));
            extra.add(Target::Scope(scope.id), &scope.name, &detail, None);
            if !env.editable || scope.id == desk.scope {
                continue;
            }
            let mut other = desk.independent_view();
            if other.enter_scope(scope.id).is_err() {
                gaps += 1;
                continue;
            }
            ensure!(
                other.view.cursor == env.cursor
                    && other.scope == scope.id
                    && Observation::capture(desk).same_identity(&other),
                "范围已变化"
            );
            chat_gap |= other.conversation_warning().is_some();
            extra.conversations(&other);
            let plans = std::mem::take(&mut other.plans);
            for summary in plans {
                ensure!(!cancelled(), "查找已取消");
                if other.plan.as_ref().is_none_or(|p| p.id != summary.id) {
                    other.select_plan(summary.id).ok();
                }
                if let Some(plan) = other.plan.as_ref().filter(|p| p.id == summary.id) {
                    docs.detail(&q, scope.id, plan);
                    coverage.plans += 1;
                } else {
                    coverage.skipped_plans += 1;
                }
                extra.plan(scope.id, &name, &summary, &docs);
            }
        }
        ensure!(
            !cancelled() && desk.environment()?.cursor == env.cursor,
            "权限或资料已变化"
        );
        docs.extra = extra.hits;
        self.docs = docs;
        let mut status = format!(
            "{} 个范围 · 工作 {} · {}",
            env.scopes.len(),
            env.items.iter().filter(|i| !i.inbox).count(),
            coverage_text(&coverage, false)
        );
        #[cfg(feature = "inbox")]
        status.push_str(&format!(
            " · 收件 {}",
            env.items.iter().filter(|i| i.inbox).count()
        ));
        if gaps > 0 {
            status.push_str(&format!(" · {gaps} 个范围的计划和会话未读"));
        }
        if chat_gap {
            status.push_str(" · 部分会话标题不可读");
        }
        #[cfg(feature = "team")]
        if team_gap {
            status.push_str(" · 部分成员名称不可读");
        }
        let partial = gaps > 0
            || chat_gap
            || coverage.notes_denied
            || coverage.omitted > 0
            || coverage.documents > coverage.bodies
            || coverage.skipped_plans > 0;
        #[cfg(feature = "team")]
        let partial = partial || team_gap;
        Ok((env, status, partial))
    }

    pub(super) fn scan(self, query: &str, limit: usize) -> (Vec<Hit>, Continuations) {
        let q = Query::new(query);
        let mut hits = Matches {
            q: &q,
            hits: vec![],
        };
        if !self.branch_docs {
            for row in &self.desk.view.rows {
                if !row.item.inbox {
                    hits.work(&self, &row.item, inspect::status(row).0);
                }
            }
            for p in &self.desk.plans {
                hits.plan(self.desk.scope, &self.desk.scope_label(), p, &self.docs);
            }
            hits.conversations(&self.desk);
        }
        for (id, title) in self.docs.titles {
            let target = Target::Resource(id);
            let fragment = self.docs.excerpts.get(&target).cloned();
            let what = if fragment.is_some() {
                "当前正文"
            } else {
                "标题与编号"
            };
            let note = self
                .docs
                .homes
                .get(&id)
                .map_or_else(|| what.to_owned(), |home| format!("{home} · {what}"));
            hits.add(target, &title, &note, fragment);
            if let Some(passage) = self.docs.passages.get(&id)
                && let Some(hit) = hits.hits.last_mut().filter(|h| h.target == target)
            {
                hit.passage = Some(*passage);
                hit.note = format!(
                    "第 {} 行 · {} 处 · {}",
                    passage.line + 1,
                    passage.count,
                    hit.note
                );
            }
        }
        if self.branch_docs {
            return page(hits.hits, limit);
        }
        #[cfg(feature = "inbox")]
        for (id, title) in self.inbox {
            hits.add(Target::Inbox(id), &title, "待整理", None);
        }
        if !q.is_empty() {
            for &(place, title, aliases) in routes::PAGES {
                if place.available(&self.desk) {
                    hits.add(Target::Page(place), title, "打开页面", q.excerpt(aliases));
                }
            }
            for (key, title, aliases) in settings::setting_targets(&self.local_models) {
                hits.add(Target::Setting(key), title, "前往设置", q.excerpt(aliases));
            }
        }
        hits.hits.extend(self.docs.extra);
        page(hits.hits, limit)
    }
}
