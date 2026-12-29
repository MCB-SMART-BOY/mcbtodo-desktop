//! A window-local calendar lens. The SDK board stays bound to its original
//! write scope. In particular, widening the lens cannot supply a write target.
use super::*;
use mcbtodo_client::{
    desk::environment::Environment,
    model::{
        WorkItemStatus,
        workspace::{RelationKind, Scope},
    },
};
use std::collections::HashSet;

#[derive(Clone, Default, PartialEq)]
pub(super) enum Selection {
    /// The original SDK board, including its direct collections.
    #[default]
    Current,
    All,
    Homes(HashSet<Id>),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    None,
    All,
    Children,
    Reset,
    Only(Id),
    Toggle(Id),
    Expand(Id, bool),
}

#[derive(Default)]
pub(super) struct Ranges {
    pub keys: bool,
    pub revision: usize,
    pub suspended: bool,
    pub selection: Selection,
    created: Option<(Observation, Id)>,
    pub descendants: bool,
    pub colors: HashMap<Id, usize>,
    pub collapsed: HashSet<Id>,
    pub scroll: UniformListScrollHandle,
    pub viewport: ScrollHandle,
    pub show_month: bool,
    projection: Option<Projection>,
}

struct Projection {
    seen: Observation,
    rows: Vec<Row>,
    homes: HashSet<Id>,
    extra: HashSet<Id>,
}

#[derive(Clone, Copy)]
pub(super) struct Schedule<'a> {
    pub desk: &'a Desk,
    pub rows: &'a [Row],
    pub homes: Option<&'a HashSet<Id>>,
}

impl<'a> From<&'a Desk> for Schedule<'a> {
    fn from(desk: &'a Desk) -> Self {
        Self {
            desk,
            rows: &desk.view.rows,
            homes: None,
        }
    }
}

impl Selection {
    pub fn contains(&self, scope: Id, current: Id) -> bool {
        match self {
            Self::Current => scope == current,
            Self::All => true,
            Self::Homes(ids) => ids.contains(&scope),
        }
    }

    // The SDK directory is in parent-first order. Never resolve by name;
    // an inaccessible parent is not a reason to fetch an ancestor.
    fn resolve(&self, scopes: &[Scope], current: Id, descendants: bool) -> HashSet<Id> {
        let mut visible = HashSet::new();
        for s in scopes {
            if self.contains(s.id, current)
                || (descendants && s.home.is_some_and(|id| visible.contains(&id)))
            {
                visible.insert(s.id);
            }
        }
        visible
    }
}

impl Ranges {
    pub fn toggle(&mut self, id: Id, desk: &Desk) {
        // A checkbox changes precisely one row, even after including a
        // subtree. Freeze the other visible choices instead of re-expanding.
        let mut ids = self
            .selection
            .resolve(&desk.scopes, desk.scope, self.descendants);
        if !ids.remove(&id) {
            ids.insert(id);
        }
        self.set(Selection::Homes(ids), false);
    }

    pub fn empty(&self) -> bool {
        matches!(&self.selection, Selection::Homes(ids) if ids.is_empty())
    }

    pub fn set(&mut self, selection: Selection, descendants: bool) {
        self.revision = self.revision.wrapping_add(1);
        self.selection = selection;
        self.created = None;
        self.descendants = descendants;
        self.projection = None;
    }

    pub fn note_created(&mut self, desk: &Desk, id: Id) {
        if !self.filtered()
            || self
                .selection
                .resolve(&desk.scopes, desk.scope, self.descendants)
                .contains(&desk.scope)
        {
            return;
        }
        self.created = Some((Observation::capture(desk), id));
    }

    pub fn hidden_creation(&self, desk: &Desk) -> Option<Id> {
        let (seen, id) = self.created.as_ref()?;
        (seen.is_current(desk)
            && desk
                .view
                .rows
                .iter()
                .any(|r| r.item.id == *id && r.item.home == desk.scope && !r.item.inbox))
        .then_some(*id)
    }

    pub fn include_created_home(&mut self, desk: &Desk) {
        if !matches!(self.selection, Selection::Homes(_)) {
            return;
        }
        let mut homes = self
            .selection
            .resolve(&desk.scopes, desk.scope, self.descendants);
        if homes.insert(desk.scope) {
            // Showing a newly created root item must not bring every sibling
            // project into a view that previously followed just one branch.
            self.set(Selection::Homes(homes), false);
        }
    }

    pub fn waiting(&self) -> bool {
        self.filtered() && self.projection.is_none()
    }
    pub fn filtered(&self) -> bool {
        self.selection != Selection::Current || self.descendants
    }

    pub fn sync(&mut self, desk: &Desk, env: Option<&Environment>) {
        if !self.filtered() {
            self.projection = None;
            return;
        }
        let seen = Observation::capture(desk);
        let local_owner = desk.is_owner() && desk.session_id().is_none();
        let env =
            env.filter(|e| e.editable && e.cursor == desk.view.cursor && e.date == desk.view.date);
        if local_owner && env.is_none() && !self.empty() {
            self.projection = None;
            return;
        }
        if self.projection.as_ref().is_some_and(|p| p.seen == seen) {
            return;
        }
        self.projection = None;
        let mut homes = self
            .selection
            .resolve(&desk.scopes, desk.scope, self.descendants);
        // A member's session has exactly one board. Never replace its ready
        // flags, outside-blocker counts or visible work with the owner's data.
        if !local_owner {
            homes.retain(|id| *id == desk.scope);
        }
        let mut extra = HashSet::new();
        let mut rows = Vec::new();
        if homes.is_empty() {
            // All unchecked, including after the last visible scope disappears.
        } else if local_owner {
            let Some(env) = env else { return };

            let known: HashMap<_, _> = desk.view.rows.iter().map(|r| (r.item.id, r)).collect();
            let completed: HashSet<_> = env
                .items
                .iter()
                .filter(|i| i.status == WorkItemStatus::Completed)
                .map(|i| i.id)
                .collect();
            let blocked: HashSet<_> = env
                .relations
                .iter()
                .filter(|r| r.kind == RelationKind::Requires && !completed.contains(&r.target))
                .map(|r| r.source)
                .collect();
            // Inventory has one record per home, including all segments. A
            // collection is not a second owner and must not double the totals.
            for item in env
                .items
                .iter()
                .filter(|i| !i.inbox && homes.contains(&i.home))
            {
                if let Some(original) = known.get(&item.id) {
                    rows.push((*original).clone());
                    continue;
                }
                extra.insert(item.id);
                let active = item.status.is_active();
                let ends = || {
                    item.blocks().map(|b| {
                        (b.end - chrono::Duration::nanoseconds(1))
                            .with_timezone(&desk.zone)
                            .date_naive()
                    })
                };
                rows.push(Row {
                    item: item.clone(),
                    ready: matches!(
                        item.status,
                        WorkItemStatus::Todo | WorkItemStatus::InProgress
                    ) && !blocked.contains(&item.id),
                    today: env.today.contains(&item.id),
                    overdue: active && item.due.is_some_and(|d| d < env.date),
                    yesterday: active && ends().any(|d| Some(d) == env.date.pred_opt()),
                    unscheduled: active && ends().all(|d| d < env.date),
                    // This is a read-only preview. Relationship details and
                    // actions require an explicit visit to the real home.
                    requires: vec![],
                    dependents: vec![],
                    blocked_by: vec![],
                    outside_blockers: None,
                });
            }
            rows.sort_unstable_by(Row::board_order);
        } else {
            rows.extend(
                desk.view
                    .rows
                    .iter()
                    .filter(|r| homes.contains(&r.item.home))
                    .cloned(),
            );
        }
        self.projection = Some(Projection {
            seen,
            rows,
            homes,
            extra,
        });
    }
}

impl Navigation {
    pub fn filtering(&self) -> bool {
        !self.ranges.suspended
            && self.ranges.filtered()
            && !self.in_inbox()
            && self.mode != Mode::Graph
    }

    pub fn schedule<'a>(&'a self, desk: &'a Desk) -> Schedule<'a> {
        if !self.filtering() {
            return desk.into();
        }
        match self
            .ranges
            .projection
            .as_ref()
            .filter(|p| p.seen.is_current(desk))
        {
            Some(p) => Schedule {
                desk,
                rows: &p.rows,
                homes: Some(&p.homes),
            },
            None => {
                static EMPTY: std::sync::LazyLock<HashSet<Id>> =
                    std::sync::LazyLock::new(HashSet::new);
                Schedule {
                    desk,
                    rows: &[],
                    homes: Some(&EMPTY),
                }
            }
        }
    }

    pub fn rows<'a>(&'a self, desk: &'a Desk) -> &'a [Row] {
        self.schedule(desk).rows
    }

    pub fn preview(&self, id: Id) -> bool {
        self.filtering()
            && self
                .ranges
                .projection
                .as_ref()
                .is_some_and(|p| p.extra.contains(&id))
    }
}

impl Workbench {
    // Explicit global-search or relationship navigation must not leave its
    // real target hidden behind an unrelated calendar filter.
    pub(super) fn reveal_work_home(&mut self, id: Id) {
        if self.nav.ranges.filtered()
            && let Some(r) = self.shown.view.rows.iter().find(|r| r.item.id == id)
            && !self
                .nav
                .ranges
                .selection
                .resolve(
                    &self.shown.scopes,
                    self.shown.scope,
                    self.nav.ranges.descendants,
                )
                .contains(&r.item.home)
        {
            self.nav.ranges.set(Selection::Current, false);
        }
    }
    pub(super) fn agenda_rows(&self) -> &[Row] {
        self.nav.rows(&self.shown)
    }
    pub(super) fn schedule(&self) -> Schedule<'_> {
        self.nav.schedule(&self.shown)
    }
    pub(super) fn sync_schedule(&mut self) {
        self.nav.ranges.suspended = self.page != Page::Board;
        if self.read_denied {
            self.nav.ranges = Ranges::default();
        } else if self.page == Page::Board {
            self.sync_scope_colors();
            self.nav
                .ranges
                .sync(&self.shown, self.room.visible_env(&self.shown));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::tests::desk;
    fn id(n: u128) -> Id {
        Id::from_u128(n)
    }

    fn tree() -> Desk {
        let mut desk = desk();
        desk.scopes = [
            (1, None, "画室"),
            (2, Some(1), "春"),
            (3, Some(2), "展览"),
            (4, Some(1), "冬"),
            (5, Some(4), "展览"),
        ]
        .map(|(n, home, name)| Scope {
            id: id(n),
            home: home.map(id),
            name: name.into(),
            rev: 1,
            project: None,
        })
        .into();
        desk
    }

    #[test]
    fn namesakes_in_different_branches_never_merge_or_select_a_hidden_home() {
        let desk = tree();
        let visible = |sel: Selection, children| sel.resolve(&desk.scopes, desk.scope, children);
        let only = |i| Selection::Homes(HashSet::from([id(i)]));
        assert_eq!(visible(only(2), false), HashSet::from([id(2)]));
        assert_eq!(visible(only(2), true), HashSet::from([id(2), id(3)]));
        assert_eq!(visible(only(5), true), HashSet::from([id(5)]));
        assert!(visible(only(99), true).is_empty());
        assert_eq!(visible(Selection::All, false).len(), 5);
        assert_eq!(
            visible(Selection::Current, false),
            HashSet::from([desk.scope])
        );
    }

    #[test]
    fn unchecking_a_descendant_is_effective_even_when_also_selected_directly() {
        let desk = tree();
        let mut ranges = Ranges::default();
        for n in [vec![2, 4], vec![2, 3, 4]] {
            let original = Selection::Homes(n.into_iter().map(id).collect());
            let homes = original.resolve(&desk.scopes, desk.scope, true);
            ranges.set(original, true);
            ranges.projection = Some(Projection {
                seen: Observation::capture(&desk),
                rows: vec![],
                extra: HashSet::new(),
                homes,
            });
            ranges.toggle(id(3), &desk);
            assert!(!ranges.descendants);
            assert!(ranges.selection == Selection::Homes([2, 4, 5].map(id).into()));
            for n in [4, 5, 2] {
                ranges.toggle(id(n), &desk);
            }
            assert!(ranges.empty() && ranges.filtered());
            ranges.toggle(id(5), &desk);
            assert!(ranges.selection == Selection::Homes([id(5)].into()));
        }
    }

    #[test]
    fn toggling_a_parent_does_not_hide_its_children_or_a_sibling() {
        let desk = tree();
        let mut ranges = Ranges::default();
        ranges.set(Selection::Homes([id(2), id(4)].into()), true);
        ranges.toggle(id(2), &desk);
        assert!(ranges.selection == Selection::Homes([id(3), id(4), id(5)].into()));
        ranges.set(Selection::All, false);
        ranges.toggle(id(3), &desk);
        assert!(ranges.selection == Selection::Homes([1, 2, 4, 5].map(id).into()));
    }

    #[test]
    fn showing_a_new_root_item_does_not_pull_in_unrelated_projects() {
        let desk = tree();
        let mut ranges = Ranges::default();
        ranges.set(Selection::Homes([id(2)].into()), true);
        ranges.include_created_home(&desk);
        assert_eq!(
            ranges
                .selection
                .resolve(&desk.scopes, desk.scope, ranges.descendants),
            [id(1), id(2), id(3)].into()
        );
        ranges.set(Selection::Homes([desk.scope].into()), true);
        ranges.include_created_home(&desk);
        assert!(ranges.descendants);
    }

    #[test]
    fn a_non_owner_never_gains_a_foreign_board_and_stale_projections_are_unavailable() {
        let mut desk = tree();
        let mut nav = Navigation::default();
        nav.ranges.set(Selection::All, false);
        nav.ranges.sync(&desk, None);
        assert_eq!(
            nav.schedule(&desk).homes,
            Some(&HashSet::from([desk.scope]))
        );
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert!(nav.schedule(&desk).homes.unwrap().is_empty());
        nav.ranges.sync(&desk, None);
        Arc::make_mut(&mut desk.view).date = desk.view.date.succ_opt().unwrap();
        assert!(nav.schedule(&desk).homes.unwrap().is_empty());
        nav.ranges.sync(&desk, None);
        desk.scope = id(2);
        assert!(nav.schedule(&desk).homes.unwrap().is_empty());
        nav.ranges.set(Selection::Current, false);
        assert!(nav.schedule(&desk).homes.is_none());
    }
}
