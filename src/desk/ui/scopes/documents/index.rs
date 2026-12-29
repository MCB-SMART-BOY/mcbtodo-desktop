//! Ephemeral, revision-bound document mentions. An inventory entry alone is
//! never a reason to publish an edge: read each revision through the SDK first.
use super::*;

pub(super) struct Mentions {
    pub(super) revision: Id,
    links: Vec<String>,
    targets: Vec<String>,
    partial: bool,
}

impl Mentions {
    pub(super) fn from_outline(revision: Id, outline: &Outline) -> Self {
        Self {
            revision,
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
    pub(super) fn references<'a>(&self, env: &'a Environment, scope: Id) -> References<'a> {
        let entries = visible_entries(env, scope).collect::<Vec<_>>();
        let docs = entries.iter().map(|item| item.id).collect::<Vec<_>>();
        let titles = links::titles(env, &docs);
        let mut coverage = Coverage::default();
        let mut edges = BTreeSet::new();
        for doc in entries {
            if !env.labels.contains_key(&doc.id) {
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
        if (self.room.document.is_none() && !self.room.is_journal())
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
        let c = &references.coverage;
        let incomplete = references.incomplete();
        let sources = references
            .edges
            .iter()
            .filter_map(|&(source, target)| (target == id).then_some(source))
            .collect::<Vec<_>>();
        let Some(name) = env.labels.get(&id) else {
            return column()
                .child(links::section("反向链接"))
                .child(caption("缺少本文标题，无法匹配。"));
        };
        if references
            .titles
            .get(name.as_str())
            .is_none_or(|v| v.len() != 1)
        {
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
            block = block.child(self.link_target(
                other,
                label(env, other),
                format!("mention-{other}"),
                Some(id),
                cx,
            ));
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
