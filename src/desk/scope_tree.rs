//! Fold by identity, keeping SDK indices for selection and commands.
use mcbtodo_client::model::{Id, workspace::Scope};
use std::collections::{HashMap, HashSet};

/// SDK order is parent-first, but a visible forest can have missing parents.
/// A stale fold on an inaccessible parent must never hide its visible children.
pub(super) fn visible(scopes: &[Scope], collapsed: &HashSet<Id>) -> Vec<usize> {
    let mut hidden_parents = HashSet::new();
    let mut rows = Vec::with_capacity(scopes.len());
    for (index, scope) in scopes.iter().enumerate() {
        let hidden = scope.home.is_some_and(|id| hidden_parents.contains(&id));
        if !hidden {
            rows.push(index);
        }
        if hidden || collapsed.contains(&scope.id) {
            hidden_parents.insert(scope.id);
        }
    }
    rows
}

/// Walk backwards through the parent-first list. Stop at the first missing
/// ancestor. A private parent must not act as a bridge between visible roots.
fn ancestors(scopes: &[Scope], id: Id) -> impl Iterator<Item = Id> + '_ {
    let mut next = Some(id);
    scopes.iter().rev().filter_map(move |scope| {
        if next != Some(scope.id) {
            return None;
        }
        next = scope.home;
        (scope.id != id).then_some(scope.id)
    })
}

#[derive(Default)]
pub(super) struct Folds(HashSet<Id>);

impl Folds {
    pub(super) fn closed(&self, id: Id) -> bool {
        self.0.contains(&id)
    }

    pub(super) fn rows(&self, scopes: &[Scope]) -> Vec<usize> {
        visible(scopes, &self.0)
    }

    /// Offer "expand all" as soon as every visible branch is closed, even
    /// if an ancestor is keeping many individually open branches off screen.
    pub(super) fn expand_all_action(&self, scopes: &[Scope]) -> Option<bool> {
        let parents = scopes.iter().filter_map(|s| s.home).collect::<HashSet<_>>();
        let mut any = false;
        for index in self.rows(scopes) {
            let id = scopes[index].id;
            if parents.contains(&id) {
                if !self.closed(id) {
                    return Some(false);
                }
                any = true;
            }
        }
        any.then_some(true)
    }

    pub(super) fn filtered(&self, scopes: &[Scope], query: &str) -> Vec<usize> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return self.rows(scopes);
        }
        scopes
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.name.to_lowercase().contains(&query).then_some(i))
            .collect()
    }

    /// The outermost folded ancestor is the row representing a hidden cursor.
    /// This is a visual anchor only, never the target of a business operation.
    pub(super) fn anchor(&self, scopes: &[Scope], id: Id) -> Id {
        if self.0.is_empty() {
            return id;
        }
        ancestors(scopes, id)
            .filter(|p| self.closed(*p))
            .last()
            .unwrap_or(id)
    }

    pub(super) fn reveal(&mut self, scopes: &[Scope], id: Id) {
        for parent in ancestors(scopes, id) {
            self.0.remove(&parent);
        }
    }

    pub(super) fn set(&mut self, scopes: &[Scope], branch: Option<Id>, expand: bool) {
        match branch {
            Some(id) if expand => {
                self.0.remove(&id);
            }
            Some(id) if scopes.iter().any(|s| s.home == Some(id)) => {
                self.0.insert(id);
            }
            Some(_) => (),
            None if expand => self.0.clear(),
            None => {
                let parents = scopes.iter().filter_map(|s| s.home).collect::<HashSet<_>>();
                self.0 = scopes
                    .iter()
                    .map(|s| s.id)
                    .filter(|id| parents.contains(id))
                    .collect();
            }
        }
    }

    /// Left on an open branch folds it. On a leaf or closed branch it
    /// folds the parent without entering that scope. Right opens one level.
    pub(super) fn branch_for_key(&self, scopes: &[Scope], id: Id, expand: bool) -> Option<Id> {
        let row = self.anchor(scopes, id);
        if expand {
            self.closed(row).then_some(row)
        } else if !self.closed(row) && scopes.iter().any(|s| s.home == Some(row)) {
            Some(row)
        } else {
            ancestors(scopes, row).next()
        }
    }

    pub(super) fn neighbor(&self, scopes: &[Scope], id: Id, by: isize) -> Option<Id> {
        let rows = self.rows(scopes);
        let anchor = self.anchor(scopes, id);
        let pos = rows.iter().position(|&i| scopes[i].id == anchor)?;
        let &next = rows.get(pos.checked_add_signed(by)?)?;
        Some(scopes[next].id)
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Count {
    pub(super) local: usize,
    pub(super) total: usize,
}

/// Roll up unique visible owners first. A collection contributes only to
/// the scope containing that link, never again to all of its ancestors.
pub(super) fn counts(
    scopes: &[Scope],
    work: impl Iterator<Item = (Id, Id)>,
    collections: impl Iterator<Item = (Id, Id)>,
) -> HashMap<Id, Count> {
    let mut parents = HashMap::with_capacity(scopes.len());
    for scope in scopes {
        let parent = scope.home.filter(|id| parents.contains_key(id));
        parents.insert(scope.id, parent);
    }
    let work: HashMap<_, _> = work.collect();
    let mut counts = HashMap::<Id, Count>::new();
    for &home in work.values().filter(|home| parents.contains_key(*home)) {
        let count = counts.entry(home).or_default();
        count.local += 1;
        count.total += 1;
    }
    for scope in scopes.iter().rev() {
        if let Some(parent) = parents[&scope.id]
            && let Some(total) = counts.get(&scope.id).map(|c| c.total)
        {
            counts.entry(parent).or_default().total += total;
        }
    }
    let mut seen = HashSet::new();
    for (scope, item) in collections {
        let Some(&home) = work.get(&item) else {
            continue;
        };
        if home == scope || !parents.contains_key(&scope) || !seen.insert((scope, item)) {
            continue;
        }
        let count = counts.entry(scope).or_default();
        count.local += 1;
        let mut at = parents.get(&home).copied().flatten();
        while let Some(id) = at {
            if id == scope {
                break;
            }
            at = parents[&id];
        }
        if at.is_none() {
            count.total += 1;
        }
    }
    counts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn scope(n: u128, home: u128, name: &str) -> Scope {
        Scope {
            id: id(n),
            home: (home != 0).then(|| id(home)),
            rev: 1,
            name: name.into(),
            project: None,
        }
    }

    fn forest() -> Vec<Scope> {
        vec![
            scope(1, 0, "工作室"),
            scope(2, 1, "影展"),
            scope(3, 2, "片单"),
            scope(4, 3, "Film 评审"),
            scope(5, 1, "展册"),
            scope(6, 5, "封面"),
            scope(7, 99, "共享"),
            scope(8, 7, "片单"),
            scope(9, 2, "映后交流"),
        ]
    }

    #[test]
    fn projection_preserves_source_indices_and_respects_missing_ancestors() {
        let scopes = forest();
        let mut folds = Folds(HashSet::from([id(2), id(99)]));
        assert_eq!(folds.rows(&scopes), [0, 1, 4, 5, 6, 7]);
        assert_eq!(folds.anchor(&scopes, id(8)), id(8));
        folds.set(&scopes, Some(id(1)), false);
        assert_eq!(folds.rows(&scopes), [0, 6, 7]);
        assert_eq!(folds.anchor(&scopes, id(4)), id(1));
        folds.set(&scopes, Some(id(1)), true);
        assert_eq!(folds.anchor(&scopes, id(4)), id(2));
        assert_eq!(folds.rows(&scopes), [0, 1, 4, 5, 6, 7]);
    }

    #[test]
    fn revealing_a_destination_keeps_its_children_and_other_subtrees_folded() {
        let scopes = forest();
        let mut folds = Folds::default();
        folds.set(&scopes, None, false);
        assert_eq!(folds.rows(&scopes), [0, 6]);
        assert!(!folds.closed(id(99)));
        assert!(!folds.closed(id(4)));
        folds.reveal(&scopes, id(3));
        assert_eq!(folds.rows(&scopes), [0, 1, 2, 4, 6, 8]);
        assert_eq!(folds.anchor(&scopes, id(4)), id(3));
        folds.set(&scopes, None, true);
        assert_eq!(folds.rows(&scopes), (0..scopes.len()).collect::<Vec<_>>());
    }

    #[test]
    fn search_sees_hidden_descendants_without_touching_either_tree() {
        let scopes = forest();
        let directory = Folds(HashSet::from([id(5)]));
        let picker = Folds(HashSet::from([id(1), id(7)]));
        assert_eq!(picker.filtered(&scopes, " film "), [3]);
        assert_eq!(picker.filtered(&scopes, "片单"), [2, 7]);
        assert!(picker.filtered(&scopes, "无匹配").is_empty());
        assert_eq!(picker.filtered(&scopes, " "), [0, 6]);
        assert_eq!(directory.rows(&scopes), [0, 1, 2, 3, 4, 6, 7, 8]);
    }

    #[test]
    fn bulk_action_tracks_outer_folds_and_ignores_inaccessible_parents() {
        let scopes = forest();
        let mut folds = Folds::default();
        assert_eq!(folds.expand_all_action(&scopes[6..7]), None);
        assert_eq!(folds.expand_all_action(&scopes), Some(false));
        folds.set(&scopes, Some(id(1)), false);
        assert_eq!(folds.expand_all_action(&scopes), Some(false));
        folds.set(&scopes, Some(id(7)), false);
        assert_eq!(folds.expand_all_action(&scopes), Some(true));
        assert!(!folds.closed(id(2)));
    }

    #[test]
    fn arrows_and_neighbor_moves_use_the_visible_anchor() {
        let scopes = forest();
        let mut folds = Folds::default();
        let current = id(4);
        for n in [3, 2, 1] {
            let branch = folds.branch_for_key(&scopes, current, false);
            assert_eq!(branch, Some(id(n)));
            folds.set(&scopes, branch, false);
        }
        assert_eq!(folds.neighbor(&scopes, current, -1), None);
        assert_eq!(folds.neighbor(&scopes, current, 1), Some(id(7)));
        assert_eq!(folds.neighbor(&scopes, id(7), -1), Some(id(1)));
        assert_eq!(folds.branch_for_key(&scopes, current, false), None);
        assert_eq!(folds.branch_for_key(&scopes, current, true), Some(id(1)));
        folds.set(&scopes, Some(id(1)), true);
        assert_eq!(folds.neighbor(&scopes, current, 1), Some(id(5)));
        assert_eq!(folds.neighbor(&scopes, id(8), 1), None);
    }

    #[test]
    fn namesakes_under_different_identically_named_parents_get_original_numbers() {
        let mut desk = crate::desk::tests::desk();
        desk.scopes = vec![
            scope(1, 0, "工作室"),
            scope(2, 1, "影展"),
            scope(3, 2, "片单"),
            scope(4, 1, "影展"),
            scope(5, 4, "片单"),
            scope(6, 1, "专题"),
            scope(7, 6, "片单"),
        ];
        use crate::desk::ui::scope_caption;
        assert_eq!(scope_caption(&desk, id(3)), "工作室 / 影展 / 片单  ·  #3");
        assert_eq!(scope_caption(&desk, id(5)), "工作室 / 影展 / 片单  ·  #5");
        assert_eq!(scope_caption(&desk, id(7)), "工作室 / 专题 / 片单");
    }

    #[test]
    fn directory_counts_reach_parents_with_no_direct_work_and_stop_at_missing_parents() {
        let scopes = forest();
        let work = [(id(101), id(4)), (id(102), id(9)), (id(103), id(8))];
        let n = counts(&scopes, work.into_iter(), std::iter::empty());
        assert_eq!(n[&id(1)], Count { local: 0, total: 2 });
        assert_eq!(n[&id(2)], Count { local: 0, total: 2 });
        assert_eq!(n[&id(3)], Count { local: 0, total: 1 });
        assert_eq!(n[&id(7)], Count { local: 0, total: 1 });
        assert!(!n.contains_key(&id(99)));
        assert!(!n.contains_key(&id(5)));
    }

    #[test]
    fn directory_counts_deduplicate_direct_collections_and_descendant_ownership() {
        let scopes = forest();
        let work = [(id(101), id(4)), (id(102), id(6)), (id(103), id(8))];
        let links = [
            (id(4), id(101)),
            (id(2), id(101)),
            (id(2), id(101)),
            (id(2), id(102)),
            (id(2), id(103)),
            (id(2), id(103)),
            (id(2), id(999)),
            (id(99), id(102)),
        ];
        let n = counts(&scopes, work.into_iter(), links.into_iter());
        assert_eq!(n[&id(4)], Count { local: 1, total: 1 });
        assert_eq!(n[&id(2)], Count { local: 3, total: 3 });
        assert_eq!(n[&id(1)], Count { local: 0, total: 2 });
        assert!(!n.contains_key(&id(99)));
    }
}
