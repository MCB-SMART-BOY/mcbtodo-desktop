//! Compare hierarchy rules against an independent walk from each visible scope.
use super::*;
use crate::desk::{scope_tree, tests::desk};
use mcbtodo_client::model::workspace::Scope;

fn id(n: u128) -> Id {
    Id::from_u128(n)
}

fn forest() -> Desk {
    let mut d = desk();
    d.scope = id(1);
    // Parent-first but interleaved. 99 is inaccessible. All labels coincide.
    d.scopes = [
        (1, None),
        (2, Some(1)),
        (3, Some(1)),
        (4, Some(99)),
        (5, Some(2)),
        (6, Some(4)),
        (7, Some(5)),
    ]
    .map(|(n, parent)| Scope {
        id: id(n),
        home: parent.map(id),
        name: "展览".into(),
        project: None,
        rev: 1,
    })
    .into();
    d
}

fn family(d: &Desk, root: Id) -> HashSet<Id> {
    d.scopes
        .iter()
        .filter_map(|s| {
            let mut at = s;
            while at.id != root {
                let parent = at.home?;
                at = d.scopes.iter().find(|p| p.id == parent)?;
            }
            Some(s.id)
        })
        .collect()
}

#[test]
fn every_combination_of_checks_agrees_with_the_visible_forest() {
    let d = forest();
    let targets: Vec<_> = d.scopes.iter().map(|s| (s.id, family(&d, s.id))).collect();
    for mask in 0..1usize << d.scopes.len() {
        let mut chosen = Selection::all(false);
        let mut shown = HashSet::new();
        for (i, scope) in d.scopes.iter().enumerate() {
            if mask & (1 << i) != 0 {
                chosen = chosen.toggle(&d, scope.id, true);
                shown.insert(scope.id);
            }
        }
        assert_eq!(chosen.resolve(&d), shown);
        assert!(chosen.toggle(&d, id(99), false) == chosen);
        let marks = chosen.marks(&d);
        assert_eq!(marks.len(), d.scopes.len());
        for (root, branch) in &targets {
            let full = branch.is_subset(&shown);
            let expected = if full {
                Toggled::True
            } else if branch.is_disjoint(&shown) {
                Toggled::False
            } else {
                Toggled::Mixed
            };
            assert_eq!(marks[root], expected);
            let next = chosen.toggle(&d, *root, false);
            assert_eq!(
                next.resolve(&d),
                if full {
                    &shown - branch
                } else {
                    &shown | branch
                }
            );
            assert_eq!(next.marks(&d)[root], (!full).into());
            assert_eq!(
                chosen.toggle(&d, *root, true).resolve(&d),
                &shown ^ &HashSet::from([*root])
            );
        }
    }
}

#[test]
fn totals_folds_and_bulk_filters_use_the_same_visible_ancestry() {
    let d = forest();
    let counts = scope_tree::counts(
        &d.scopes,
        d.scopes.iter().map(|s| (s.id, s.id)),
        std::iter::empty(),
    );
    let all = Selection::all(true);
    for scope in &d.scopes {
        let root = scope.id;
        let mut branch = family(&d, root);
        let rows = scope_tree::visible(&d.scopes, &[root, id(99)].into());
        let visible: HashSet<_> = rows.into_iter().map(|i| d.scopes[i].id).collect();
        assert_eq!(counts[&root].local, 1);
        assert_eq!(counts[&root].total, branch.len());
        assert_eq!(
            Selection::all(false).toggle(&d, root, false).resolve(&d),
            branch
        );
        let cleared = all.toggle(&d, root, false);
        assert_eq!(cleared.resolve(&d), &all.resolve(&d) - &branch);
        assert_eq!(cleared.toggle(&d, root, false).resolve(&d), all.resolve(&d));
        branch.remove(&root);
        assert_eq!(visible, &all.resolve(&d) - &branch);
    }
}

#[test]
fn revocation_breaks_inheritance_and_moving_a_visible_branch_recomputes_it() {
    let mut d = forest();
    let chosen = Selection::Current.toggle(&d, d.scope, false);
    assert_eq!(chosen.resolve(&d), [1, 2, 3, 5, 7].map(id).into());
    d.scopes.retain(|s| s.id != id(2));
    assert_eq!(chosen.resolve(&d), [1, 3].map(id).into());
    assert_eq!(chosen.marks(&d)[&id(5)], Toggled::False);
    let moved = d.scopes.iter_mut().find(|s| s.id == id(5)).unwrap();
    moved.home = Some(id(3));
    assert_eq!(chosen.resolve(&d), [1, 3, 5, 7].map(id).into());
    d.scopes.retain(|s| s.id != id(1));
    assert!(chosen.resolve(&d).is_empty());
    assert!(Selection::Current.resolve(&d).is_empty());
}

#[test]
fn hiding_the_last_home_does_not_erase_inheritance_for_new_children() {
    let mut d = forest();
    let new_scopes = d.scopes.split_off(1);
    let home = Selection::all(true).toggle(&d, d.scope, true);
    let branch = Selection::all(true).toggle(&d, d.scope, false);
    assert!(home.resolve(&d).is_empty());
    assert!(branch.resolve(&d).is_empty());
    d.scopes.extend(new_scopes);
    assert_eq!(home.resolve(&d), [2, 3, 4, 5, 6, 7].map(id).into());
    assert_eq!(home.marks(&d)[&d.scope], Toggled::Mixed);
    // A branch rule excludes future descendants but not new visible roots.
    assert_eq!(branch.resolve(&d), [4, 6].map(id).into());
    assert_eq!(branch.marks(&d)[&d.scope], Toggled::False);
    assert!(Selection::all(false).resolve(&d).is_empty());
}

#[test]
fn folded_ancestry_breaks_on_revocation_and_resumes_for_new_descendants() {
    let mut d = forest();
    d.scope = id(7);
    let mut ranges = Ranges::default();
    ranges.set(Selection::all(false));
    ranges.toggle(id(1), &d);
    ranges.fold(&d, Some(id(2)), false, None);
    assert_eq!(
        ranges.fold(&d, Some(id(1)), false, Some(d.scope)),
        Some(id(1))
    );

    let parent = d.scopes.remove(1);
    assert_eq!(ranges.folds.anchor(&d.scopes, d.scope), id(7));
    assert_eq!(ranges.selection.marks(&d)[&id(5)], Toggled::False);
    ranges.toggle_home(id(5), &d);
    let mut child = d.scopes.last().unwrap().clone();
    child.id = id(8);
    child.home = Some(id(7));
    d.scopes.push(child);
    assert_eq!(ranges.selection.resolve(&d), [1, 3, 5].map(id).into());

    d.scopes.insert(1, parent);
    assert_eq!(
        ranges.fold(&d, Some(id(1)), true, Some(d.scope)),
        Some(id(2))
    );
    assert_eq!(
        ranges.selection.resolve(&d),
        [1, 2, 3, 5, 7, 8].map(id).into()
    );
    ranges.sync(&d, None);
    let nav = Navigation {
        ranges,
        ..Default::default()
    };
    assert_eq!(nav.schedule(&d).homes, Some(&HashSet::from([id(7)])));
    // Same scope IDs and sequence in a different vault or a restored epoch.
    let original = d.view.cursor.clone();
    Arc::make_mut(&mut d.view).cursor.root = id(90);
    assert!(nav.schedule(&d).homes.unwrap().is_empty());
    Arc::make_mut(&mut d.view).cursor.root = original.root;
    Arc::make_mut(&mut d.view).cursor.epoch = id(91);
    assert!(nav.schedule(&d).homes.unwrap().is_empty());
}

#[test]
fn entering_week_and_refreshing_the_day_keeps_partial_range_rules() {
    let mut d = forest();
    let mut nav = Navigation::default();
    nav.ranges.toggle(id(1), &d);
    nav.ranges.toggle(id(2), &d);
    nav.ranges.toggle_home(id(7), &d);
    nav.ranges.fold(&d, Some(id(1)), false, None);
    nav.ranges.sync(&d, None);
    let expected = nav.ranges.selection.clone();
    assert_eq!(expected.resolve(&d), [1, 3, 7].map(id).into());

    nav.switch_view(Mode::Week, &mut d);
    Arc::make_mut(&mut d.view).date = d.view.date.succ_opt().unwrap();
    assert!(nav.schedule(&d).homes.unwrap().is_empty());
    nav.ranges.sync(&d, None);
    assert!(nav.ranges.selection == expected);
    assert!(nav.ranges.folds.closed(id(1)));
    assert_eq!(nav.schedule(&d).homes, Some(&HashSet::from([d.scope])));
}
