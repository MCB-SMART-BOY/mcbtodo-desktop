//! Ephemeral, revision-bound document mentions. An inventory entry alone is
//! never a reason to publish an edge: read each revision through the SDK first.
use super::*;

pub(super) struct Mentions {
    pub(super) revision: Id,
    title: Option<String>,
    links: Vec<String>,
    targets: Vec<String>,
    partial: bool,
}

impl Mentions {
    pub(super) fn from_outline(revision: Id, outline: &Outline) -> Self {
        Self {
            revision,
            title: outline.title.clone(),
            links: outline.links.clone(),
            targets: outline.targets(),
            partial: outline.partial,
        }
    }
}

#[derive(Default)]
struct Coverage {
    total: usize,
    scanned: usize,
    partial: usize,
    missing_names: usize,
    failed: usize,
}

// Rebuilt from the currently authorised environment once per render. Both
// the graph and the inspector use this same title resolution and edge set.
pub(super) struct References<'a> {
    pub(super) docs: Vec<Id>,
    pub(super) titles: links::Titles<'a>,
    pub(super) edges: BTreeSet<(Id, Id)>,
    pub(super) checking_titles: bool,
    coverage: Coverage,
}

impl References<'_> {
    pub(super) fn incomplete(&self) -> bool {
        let c = &self.coverage;
        c.scanned < c.total || c.partial > 0 || c.missing_names > 0
    }
}

impl Library {
    pub(in crate::desk::ui::scopes) fn anchors(&self, id: Id, revision: Id) -> &[String] {
        self.mentions
            .get(&id)
            .filter(|m| m.revision == revision)
            .map_or(&[], |m| &m.targets)
    }
    pub(super) fn title<'a>(&'a self, env: &'a Environment, id: Id) -> Option<&'a str> {
        if let Some(title) = env.labels.get(&id) {
            return Some(title);
        }
        if !env.editable {
            return None;
        }
        let entry = self.mentions.get(&id)?;
        env.resources
            .iter()
            .any(|r| r.id == id && r.revision == entry.revision)
            .then_some(entry.title.as_deref())
            .flatten()
    }
    pub(in crate::desk::ui::scopes) fn link_titles<'a>(
        &'a self,
        env: &'a Environment,
        scope: Id,
    ) -> Option<links::Titles<'a>> {
        let docs = visible_entries(env, scope).collect::<Vec<_>>();
        self.titles(env, &docs)
    }
    fn titles<'a>(
        &'a self,
        env: &'a Environment,
        docs: &[VisibleDocument],
    ) -> Option<links::Titles<'a>> {
        let mut names = links::Titles::new();
        for doc in docs {
            if let Some(name) = self.title(env, doc.id) {
                names.entry(name).or_default().push(doc.id);
            } else if env.editable
                && doc.markdown
                && self
                    .mentions
                    .get(&doc.id)
                    .is_none_or(|m| m.revision != doc.revision)
            {
                // A yet-unread revision might have the same title. Do not guess.
                return None;
            }
        }
        Some(names)
    }
    pub(super) fn references<'a>(&'a self, env: &'a Environment, scope: Id) -> References<'a> {
        let entries = visible_entries(env, scope).collect::<Vec<_>>();
        let docs = entries.iter().map(|item| item.id).collect::<Vec<_>>();
        let names = self.titles(env, &entries);
        let checking_titles = names.is_none();
        let titles = names.unwrap_or_default();
        let mut coverage = Coverage::default();
        let mut edges = BTreeSet::new();
        for doc in entries {
            if self.title(env, doc.id).is_none() {
                coverage.missing_names += 1;
            }
            if !doc.markdown {
                continue;
            }
            coverage.total += 1;
            let Some(index) = self
                .mentions
                .get(&doc.id)
                .filter(|m| m.revision == doc.revision)
            else {
                coverage.failed += usize::from(self.failed.get(&doc.id) == Some(&doc.revision));
                continue;
            };
            coverage.scanned += 1;
            coverage.partial += usize::from(index.partial);
            for title in &index.links {
                if let Some([id]) = titles.get(title.as_str()).map(Vec::as_slice)
                    && *id != doc.id
                {
                    edges.insert((doc.id, *id));
                }
            }
        }
        References {
            checking_titles,
            docs,
            titles,
            edges,
            coverage,
        }
    }
}

impl Workbench {
    // Limit concurrent reads to one, prioritise the document itself. When
    // the view closes, no further reads are queued. Keep no extra bodies.
    pub(in crate::desk::ui::scopes) fn index_documents(&mut self, cx: &mut Context<Self>) {
        if (self.room.document.is_none()
            && (!self.room.is_journal()
                || (!self.room.journal.has_links() && self.room.editor.is_none())))
            || self.read_denied
            || self.offline.is_some()
            || self.room.library.indexing.is_some()
            || self.room.loading.is_some()
        {
            return;
        }
        if self.room.visible_env(&self.shown).is_none() {
            return;
        }
        let scope = self.shown.scope;
        let lib = &mut self.room.library;
        let (id, rev) = loop {
            let Some((id, rev)) = lib.pending_index.pop() else {
                return;
            };
            if !lib.mentions.contains_key(&id) {
                break (id, rev);
            }
        };
        let ticket = (self.room.load, id, rev);
        self.room.library.indexing = Some(ticket);
        let desk = self.shown.clone();
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    desk.read_resource(id, rev)
                        .ok()
                        .map(|text| Mentions::from_outline(rev, &outline_of(&text, true)))
                })
                .await;
            let _ = this.update(cx, |a, cx| {
                if a.room.library.indexing != Some(ticket) {
                    return;
                }
                a.room.library.indexing = None;
                if a.read_denied
                    || a.room.load != ticket.0
                    || a.shown.scope != scope
                    || !a.room.visible_env(&a.shown).is_some_and(|env| {
                        visible_entries(env, scope)
                            .any(|d| d.id == id && d.revision == rev && d.markdown)
                    })
                {
                    return;
                }
                let lib = &mut a.room.library;
                if let Some(links) = result {
                    lib.mentions.insert(id, links);
                } else if !lib.mentions.contains_key(&id) {
                    lib.failed.insert(id, rev);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn backlinks(
        &self,
        env: &Environment,
        references: &References,
        id: Id,
        cx: &mut Context<Self>,
    ) -> Div {
        if references.checking_titles {
            return column()
                .child(links::section("反向链接"))
                .child(caption("尚有资料标题未核实，暂不匹配同名链接。"));
        }
        let c = &references.coverage;
        let incomplete = references.incomplete();
        let sources = references
            .edges
            .iter()
            .filter_map(|&(source, target)| (target == id).then_some(source))
            .collect::<Vec<_>>();
        let Some(name) = self.room.library.title(env, id) else {
            return column()
                .child(links::section("反向链接"))
                .child(caption("缺少本文标题，无法匹配。"));
        };
        if references.titles.get(name).is_none_or(|v| v.len() != 1) {
            return column().child(links::section("反向链接")).child(
                caption("当前范围存在同名资料，无法确认指向哪一篇。")
                    .text_color(rgb(colors().amber)),
            );
        }
        let heading = if incomplete {
            format!("反向链接 · 已发现 {} 条", sources.len())
        } else {
            format!("反向链接  {}", sources.len())
        };
        let mut block = column().flex_none().child(links::section(&heading));
        if incomplete {
            block = block.child(caption(format!(
                "已索引 {}/{} 篇 Markdown",
                c.scanned, c.total
            )));
            if c.partial > 0 {
                block = block.child(
                    caption(format!("{} 篇超出链接索引上限。", c.partial))
                        .text_color(rgb(colors().amber)),
                );
            }
            if c.missing_names > 0 {
                block = block.child(caption(format!("{} 篇缺少标题。", c.missing_names)));
            }
            if c.failed > 0 {
                block = block.child(
                    control("retry-document-index")
                        .child(format!("{} 篇未读到 · 重试", c.failed))
                        .on_click(cx.listener(|a, _, _, cx| {
                            let lib = &mut a.room.library;
                            lib.pending_index.extend(std::mem::take(&mut lib.failed));
                            cx.notify();
                        })),
                );
            }
        }
        if !incomplete && sources.is_empty() {
            block = block.child(caption("暂无反向链接"));
        }
        let count = sources.len();
        for other in sources.into_iter().take(self.link_limit(2, id, count)) {
            block = block.child(
                self.link_target(
                    other,
                    self.room
                        .library
                        .title(env, other)
                        .map_or_else(|| label(env, other), str::to_owned),
                    format!("mention-{other}"),
                    Some(id),
                    cx,
                ),
            );
        }
        block.children(self.more_links(2, id, count, cx))
    }
}

#[test]
fn links_are_scoped_revision_bound_unambiguous_and_independent_of_reading_order() {
    let [scope, doc, rev, source, copy, other] = [1, 2, 3, 4, 5, 6].map(Id::from_u128);
    let mut env = super::super::test_environment(scope, doc, rev);
    let mut r = env.resources[0].clone();
    r.id = source;
    env.resources.push(r.clone());
    env.labels.insert(source, "原文".into());
    env.labels.insert(doc, "项目".into());
    let mut lib = Library::default();
    lib.mentions.insert(
        source,
        Mentions::from_outline(rev, &outline_of("[[项目]]", true)),
    );
    assert_eq!(
        lib.references(&env, scope).edges,
        BTreeSet::from([(source, doc)])
    );
    assert_eq!(lib.references(&env, scope).coverage.scanned, 1);
    assert!(lib.references(&env, scope).incomplete());
    lib.loaded(doc, rev, "# 项目", true);
    assert!(!lib.references(&env, scope).incomplete());
    assert_eq!(
        lib.references(&env, scope).edges,
        BTreeSet::from([(source, doc)])
    );
    assert_eq!(lib.references(&env, scope).coverage.scanned, 2);
    r.id = copy;
    env.resources.push(r);
    env.labels.insert(copy, "项目".into());
    assert!(lib.references(&env, scope).edges.is_empty());
    env.resources[2].home = other;
    assert_eq!(lib.references(&env, scope).edges.len(), 1);
    env.resources[1].revision = Id::new_v4();
    assert!(lib.references(&env, scope).edges.is_empty());
    assert_eq!(lib.references(&env, scope).coverage.scanned, 1);
    env.resources[1].revision = rev;
    env.resources[1].home = other;
    lib.reconcile(&env, scope);
    assert!(!lib.mentions.contains_key(&source));
    assert!(lib.references(&env, scope).edges.is_empty());
}

#[test]
fn beyond_inventory_label_budget_never_guesses_a_duplicate_or_reuses_revoked_titles() {
    let [scope, doc, rev, other] = [4, 5, 6, 7].map(Id::from_u128);
    let mut env = super::super::test_environment(scope, doc, rev);
    env.labels.insert(doc, "音轨".into());
    let mut lib = Library::default();
    for no in 1..=128 {
        let mut extra = env.resources[0].clone();
        extra.id = Id::from_u128(1000 + no);
        if no < 128 {
            env.labels.insert(extra.id, format!("场次 {no}"));
        }
        env.resources.push(extra);
    }
    let extra = env.resources[128].id;
    assert!(lib.link_titles(&env, scope).is_none());
    lib.loaded(extra, rev, "# 音轨", true);
    assert_eq!(lib.link_titles(&env, scope).unwrap()["音轨"], [doc, extra]);
    env.editable = false;
    assert_eq!(lib.title(&env, extra), None);
    env.editable = true;
    env.resources[128].revision = Id::new_v4();
    assert_eq!(lib.title(&env, extra), None);
    env.resources[128].home = other;
    assert_eq!(lib.link_titles(&env, scope).unwrap()["音轨"], [doc]);
    env.resources.pop();
    lib.reconcile(&env, scope);
    assert!(lib.anchors(extra, rev).is_empty());
}
