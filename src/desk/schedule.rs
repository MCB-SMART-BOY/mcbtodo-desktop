//! A window-local calendar lens. The SDK board stays bound to its original
//! write scope. In particular, widening the lens cannot supply a write target.
use super::*;
use mcbtodo_client::{
    desk::environment::Environment,
    model::{WorkItemStatus, workspace::RelationKind},
};
use std::collections::HashSet;

mod selection;
pub(super) use selection::Selection;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    None,
    All,
    Reset,
    Only(Id),
    Toggle(Id),
    ToggleHome(Id),
    Expand(Option<Id>, bool),
}

#[derive(Default)]
pub(super) struct Ranges {
    pub keys: bool,
    pub revision: usize,
    pub suspended: bool,
    pub selection: Selection,
    created: Option<(Observation, Id)>,
    pub colors: HashMap<Id, usize>,
    pub folds: scope_tree::Folds,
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

impl Ranges {
    // Only the drawer cursor follows a fold. Leave the board and its projection alone.
    pub fn fold(
        &mut self,
        desk: &Desk,
        branch: Option<Id>,
        expand: bool,
        focus: Option<Id>,
    ) -> Option<Id> {
        self.folds.set(&desk.scopes, branch, expand);
        focus.map(|id| self.folds.anchor(&desk.scopes, id))
    }

    pub fn toggle(&mut self, id: Id, desk: &Desk) {
        self.set(self.selection.toggle(desk, id, false));
    }

    pub fn toggle_home(&mut self, id: Id, desk: &Desk) {
        self.set(self.selection.toggle(desk, id, true));
    }

    pub fn empty(&self) -> bool {
        self.selection.empty() || self.projection.as_ref().is_some_and(|p| p.homes.is_empty())
    }

    pub fn set(&mut self, selection: Selection) {
        self.revision = self.revision.wrapping_add(1);
        self.selection = selection;
        self.created = None;
        self.projection = None;
    }

    pub fn note_created(&mut self, desk: &Desk, id: Id) {
        if !self.filtered() || self.selection.resolve(desk).contains(&desk.scope) {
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
        if self.filtered() && !self.selection.resolve(desk).contains(&desk.scope) {
            self.toggle_home(desk.scope, desk);
        }
    }

    pub fn waiting(&self) -> bool {
        self.filtered() && self.projection.is_none()
    }
    pub fn filtered(&self) -> bool {
        self.selection != Selection::Current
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
        if local_owner && env.is_none() && !self.selection.resolve(desk).is_empty() {
            self.projection = None;
            return;
        }
        if self.projection.as_ref().is_some_and(|p| p.seen == seen) {
            return;
        }
        self.projection = None;
        let mut homes = self.selection.resolve(desk);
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
                .resolve(&self.shown)
                .contains(&r.item.home)
        {
            self.nav.ranges.set(Selection::Current);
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
    use gpui_kit::accesskit::Toggled;
    use mcbtodo_client::model::workspace::Scope;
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
        let mut desk = tree();
        assert_eq!(Selection::only(id(2)).resolve(&desk), [id(2)].into());
        assert_eq!(Selection::all(true).resolve(&desk).len(), 5);
        assert_eq!(Selection::Current.resolve(&desk), [desk.scope].into());
        let spring = Selection::all(false).toggle(&desk, id(2), false);
        assert_eq!(spring.resolve(&desk), [id(2), id(3)].into());
        desk.scopes.retain(|s| s.id != id(2));
        assert!(spring.resolve(&desk).is_empty());
        assert!(spring.toggle(&desk, id(2), false).resolve(&desk).is_empty());
    }

    #[test]
    fn checking_a_collapsed_parent_selects_its_entire_branch_and_preserves_siblings() {
        let mut desk = tree();
        let mut leaf = desk.scopes[2].clone();
        leaf.id = id(6);
        leaf.home = Some(id(3));
        leaf.name = "试音".into();
        desk.scopes.push(leaf);
        let mut ranges = Ranges::default();
        ranges.set(Selection::only(id(5)));
        ranges.folds.set(&desk.scopes, Some(id(2)), false);
        ranges.toggle(id(2), &desk);
        assert_eq!(ranges.selection.resolve(&desk), [2, 3, 5, 6].map(id).into());
        ranges.toggle(id(2), &desk);
        assert_eq!(ranges.selection.resolve(&desk), [id(5)].into());
        assert!(ranges.folds.closed(id(2)));
    }

    #[test]
    fn arrows_follow_the_parent_without_crossing_a_missing_scope() {
        let mut desk = tree();
        let mut ranges = Ranges::default();
        let mut focus = id(3);
        assert_eq!(ranges.folds.branch_for_key(&desk.scopes, focus, true), None);
        for parent in [id(2), id(1)] {
            let branch = ranges.folds.branch_for_key(&desk.scopes, focus, false);
            assert_eq!(branch, Some(parent));
            focus = ranges.fold(&desk, branch, false, Some(focus)).unwrap();
            assert_eq!(focus, parent);
        }
        assert!(!ranges.folds.closed(id(3)));
        let branch = ranges.folds.branch_for_key(&desk.scopes, focus, true);
        assert_eq!(branch, Some(id(1)));
        assert_eq!(ranges.fold(&desk, branch, true, Some(focus)), Some(focus));
        assert_eq!(ranges.folds.rows(&desk.scopes), [0, 1, 3, 4]);
        desk.scopes.retain(|s| s.id != id(2));
        assert_eq!(
            ranges.folds.branch_for_key(&desk.scopes, id(3), false),
            None
        );
        assert_eq!(ranges.fold(&desk, None, false, Some(id(3))), Some(id(3)));
        assert_eq!(ranges.folds.rows(&desk.scopes), [0, 1]);
    }

    #[test]
    fn bulk_folds_preserve_partial_checks_and_the_member_board() {
        let desk = tree();
        let mut nav = Navigation::default();
        let home = desk.scope;
        nav.ranges.set(Selection::only(home));
        nav.ranges.toggle(id(2), &desk);
        nav.ranges.sync(&desk, None);
        let revision = nav.ranges.revision;
        for expand in [false, true] {
            assert_eq!(
                nav.ranges.folds.expand_all_action(&desk.scopes),
                Some(expand)
            );
            assert_eq!(
                nav.ranges.fold(&desk, None, expand, Some(id(5))),
                Some(if expand { id(5) } else { id(1) })
            );
            assert_eq!(
                nav.ranges.selection.resolve(&desk),
                [home, id(2), id(3)].into()
            );
            assert_eq!(nav.ranges.selection.marks(&desk)[&id(1)], Toggled::Mixed);
            assert_eq!(nav.ranges.revision, revision);
            assert_eq!(nav.schedule(&desk).homes, Some(&HashSet::from([home])));
            assert_eq!(desk.scope, home);
        }
    }

    #[test]
    fn a_partial_branch_selects_all_then_clears_and_keeps_other_branches() {
        let desk = tree();
        let mut ranges = Ranges::default();
        assert_eq!(ranges.selection.marks(&desk)[&id(1)], Toggled::Mixed);
        ranges.toggle(id(1), &desk);
        assert!(
            ranges
                .selection
                .marks(&desk)
                .values()
                .all(|m| *m == Toggled::True)
        );
        ranges.toggle(id(3), &desk);
        let marks = ranges.selection.marks(&desk);
        assert_eq!(marks[&id(1)], Toggled::Mixed);
        assert_eq!(marks[&id(2)], Toggled::Mixed);
        assert_eq!(marks[&id(3)], Toggled::False);
        assert_eq!(marks[&id(4)], Toggled::True);
        assert_eq!(ranges.selection.resolve(&desk), [1, 2, 4, 5].map(id).into());
        ranges.toggle(id(2), &desk);
        assert_eq!(ranges.selection.marks(&desk)[&id(1)], Toggled::True);
        ranges.toggle(id(2), &desk);
        assert_eq!(ranges.selection.resolve(&desk), [1, 4, 5].map(id).into());
        ranges.toggle(id(1), &desk);
        ranges.toggle(id(1), &desk);
        ranges.sync(&desk, None);
        assert!(ranges.empty() && ranges.filtered());
    }

    #[test]
    fn new_children_follow_their_branch_and_single_home_changes_do_not_cascade() {
        let mut desk = tree();
        let branch = Selection::all(false).toggle(&desk, id(2), false);
        let child_only = branch.toggle(&desk, id(2), true);
        assert_eq!(child_only.resolve(&desk), [id(3)].into());
        assert_eq!(child_only.marks(&desk)[&id(2)], Toggled::Mixed);
        let mut leaf = desk.scopes[2].clone();
        leaf.id = id(6);
        desk.scopes.push(leaf);
        assert_eq!(child_only.resolve(&desk), [id(3), id(6)].into());
        assert_eq!(branch.resolve(&desk), [2, 3, 6].map(id).into());
        desk.scopes.last_mut().unwrap().home = Some(id(4));
        assert_eq!(branch.resolve(&desk), [id(2), id(3)].into());
    }

    #[test]
    fn showing_a_new_root_item_does_not_pull_in_unrelated_projects() {
        let desk = tree();
        let mut ranges = Ranges::default();
        ranges.set(Selection::all(false));
        ranges.toggle(id(2), &desk);
        ranges.include_created_home(&desk);
        assert_eq!(ranges.selection.resolve(&desk), [1, 2, 3].map(id).into());
        let revision = ranges.revision;
        ranges.include_created_home(&desk);
        assert_eq!(ranges.revision, revision);
    }

    #[test]
    fn a_non_owner_never_gains_a_foreign_board_and_stale_projections_are_unavailable() {
        let mut desk = tree();
        let mut nav = Navigation::default();
        nav.ranges.set(Selection::all(true));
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
        nav.ranges.set(Selection::Current);
        assert!(nav.schedule(&desk).homes.is_none());
    }
}
