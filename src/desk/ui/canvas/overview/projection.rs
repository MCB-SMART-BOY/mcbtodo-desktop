//! Read-only graph projection. Never install these rows on the SDK board.
use super::*;
use mcbtodo_client::desk::environment::Environment;
use mcbtodo_client::model::workspace::RelationKind;
use std::collections::VecDeque;

pub(super) fn rows(desk: &Desk, env: &Environment) -> Vec<Row> {
    project(desk, env, desk.is_owner() && desk.session_id().is_none())
}

fn project(desk: &Desk, env: &Environment, local_owner: bool) -> Vec<Row> {
    if env.cursor != desk.view.cursor
        || env.date != desk.view.date
        || !env.scopes.iter().any(|s| s.id == desk.scope)
    {
        return Vec::new();
    }
    // Home ownership is independent of collection membership. Directory
    // order and repeated names must not affect the selected subtree.
    let expand = local_owner && env.editable;
    let mut homes = HashSet::from([desk.scope]);
    if expand {
        let mut children = HashMap::<Id, Vec<Id>>::new();
        for s in &env.scopes {
            if let Some(parent) = s.home {
                children.entry(parent).or_default().push(s.id);
            }
        }
        let mut pending = VecDeque::from([desk.scope]);
        while let Some(parent) = pending.pop_front() {
            for &child in children.get(&parent).into_iter().flatten() {
                if homes.insert(child) {
                    pending.push_back(child);
                }
            }
        }
    }
    let known: HashMap<_, _> = desk
        .view
        .rows
        .iter()
        .filter(|r| !r.item.inbox)
        .map(|r| (r.item.id, r))
        .collect();
    let mut index = HashMap::new();
    let mut rows = Vec::new();
    for item in &env.items {
        if item.inbox || !homes.contains(&item.home) {
            continue;
        }
        let original = known
            .get(&item.id)
            .filter(|r| r.item.home == item.home && r.item.rev == item.rev);
        // A restricted window may only display its authenticated board.
        if !expand && original.is_none() {
            continue;
        }
        let std::collections::hash_map::Entry::Vacant(slot) = index.entry(item.id) else {
            continue;
        };
        slot.insert(rows.len());
        rows.push(Row {
            item: item.clone(),
            requires: vec![],
            dependents: vec![],
            blocked_by: vec![],
            outside_blockers: if expand {
                None
            } else {
                original.and_then(|r| r.outside_blockers)
            },
            ready: original.is_some_and(|r| r.ready),
            today: env.today.contains(&item.id),
            overdue: original.is_some_and(|r| r.overdue),
            yesterday: original.is_some_and(|r| r.yesterday),
            unscheduled: original.map_or_else(|| item.blocks().next().is_none(), |r| r.unscheduled),
        });
    }
    // Requires(source, target) means target must precede source. Rebuild
    // both adjacency lists so no excluded endpoint survives in the counts.
    let mut seen = HashSet::new();
    // Outside prerequisites do not become clickable nodes. Keep the
    // aggregate blocking hint without disclosing any external ID or title.
    let unfinished: HashSet<_> = env
        .items
        .iter()
        .filter(|i| !i.inbox && i.status != mcbtodo_client::model::WorkItemStatus::Completed)
        .map(|i| i.id)
        .collect();
    for link in &env.relations {
        if link.kind != RelationKind::Requires
            || link.source == link.target
            || !seen.insert((link.source, link.target))
        {
            continue;
        }
        let Some(&after) = index.get(&link.source) else {
            continue;
        };
        if let Some(&before) = index.get(&link.target) {
            rows[after].requires.push(link.target);
            rows[before].dependents.push(link.source);
        } else if expand && unfinished.contains(&link.target) {
            *rows[after].outside_blockers.get_or_insert(0) += 1;
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::ui::graph::tests::fixture;
    use mcbtodo_client::model::workspace::{Relation, Scope};

    fn id(value: u128) -> Id {
        Id::from_u128(value)
    }

    fn tree() -> (Desk, Environment) {
        let mut desk = crate::desk::tests::desk();
        desk.scopes = [(13, 12), (14, 1), (12, 11), (1, 0), (11, 1)]
            .map(|(n, parent)| Scope {
                id: id(n),
                home: (parent != 0).then(|| id(parent)),
                name: "同名".into(),
                project: None,
                rev: 1,
            })
            .into();
        let items: Vec<_> = fixture(6, &[])
            .into_iter()
            .zip([11, 12, 13, 14, 13, 11])
            .enumerate()
            .map(|(n, (r, home))| {
                let mut item = r.item;
                item.id = id(21 + n as u128);
                item.home = id(home);
                item.inbox = n == 5;
                item
            })
            .collect();
        let relations = [(23, 21), (23, 21), (24, 23), (23, 26), (23, 99), (25, 22)]
            .into_iter()
            .enumerate()
            .map(|(n, (source, target))| Relation {
                id: id(41 + n as u128),
                home: items[(source - 21) as usize].home,
                rev: 1,
                kind: if n == 5 {
                    RelationKind::Describes
                } else {
                    RelationKind::Requires
                },
                source: id(source),
                target: id(target),
                binding: None,
            })
            .collect();
        let env = Environment {
            cursor: desk.view.cursor.clone(),
            date: desk.view.date,
            scopes: desk.scopes.clone(),
            items,
            relations,
            members: vec![Member {
                scope: id(11),
                item: id(24),
            }],
            resources: vec![],
            today: Default::default(),
            labels: Default::default(),
            editable: true,
        };
        (desk, env)
    }

    #[test]
    fn empty_root_board_still_shows_cross_branch_edges_and_isolates() {
        let (desk, env) = tree();
        assert!(desk.view.rows.is_empty());
        let graph = project(&desk, &env, true);
        assert_eq!(graph.len(), 5);
        assert_eq!(graph[0].dependents, [id(23)]);
        assert_eq!(graph[2].requires, [id(21)]);
        assert_eq!(graph[2].dependents, [id(24)]);
        assert_eq!(graph[3].requires, [id(23)]);
        assert!(graph[4].unscheduled && graph[4].requires.is_empty());
        assert!(graph.iter().all(|r| !r.ready));
    }

    #[test]
    fn parent_and_leaf_exclude_foreign_collections_and_hidden_endpoints() {
        let (mut desk, env) = tree();
        desk.scope = id(11);
        let graph = project(&desk, &env, true);
        assert_eq!(
            graph.iter().map(|r| r.item.id).collect::<Vec<_>>(),
            [21, 22, 23, 25].map(id)
        );
        assert_eq!(graph[2].requires, [id(21)]);
        assert!(graph[2].dependents.is_empty());
        desk.scope = id(13);
        let leaf = project(&desk, &env, true);
        assert_eq!(leaf.len(), 2);
        assert_eq!(leaf[0].outside_blockers, Some(1));
        assert!(
            leaf.iter()
                .all(|r| r.requires.is_empty() && r.dependents.is_empty())
        );
    }

    #[test]
    fn inventory_refresh_and_access_loss_drop_cached_graph_rows() {
        let (desk, env) = tree();
        let mut room = crate::desk::ui::scopes::Room::default();
        room.accept_inventory(&desk, env.clone());
        room.graph_rows
            .get_or_init(|| Arc::new(project(&desk, &env, true)));
        assert_eq!(room.graph_rows.get().unwrap().len(), 5);
        let mut reduced = env.clone();
        reduced.items.clear();
        room.accept_inventory(&desk, reduced);
        assert!(room.graph_rows.get().is_none());
        room.graph_rows.get_or_init(|| Arc::new(Vec::new()));
        room.invalidate_access();
        assert!(room.graph_rows.get().is_none() && room.visible_env(&desk).is_none());
    }

    #[test]
    fn restricted_or_stale_inventory_cannot_expand_the_board() {
        let (mut desk, mut env) = tree();
        desk.scope = id(11);
        let mut board = fixture(1, &[]);
        board[0].item = env.items[0].clone();
        board[0].dependents.push(id(23));
        Arc::make_mut(&mut desk.view).rows = board;
        let graph = rows(&desk, &env);
        assert_eq!(graph.len(), 1);
        assert!(graph[0].ready && graph[0].dependents.is_empty());
        assert_eq!(desk.view.rows[0].dependents, [id(23)]);
        env.editable = false;
        assert_eq!(project(&desk, &env, true), graph);
        env.editable = true;
        env.cursor.seq += 1;
        assert!(project(&desk, &env, true).is_empty());
        env.cursor = desk.view.cursor.clone();
        env.date = env.date.succ_opt().unwrap();
        assert!(project(&desk, &env, true).is_empty());
        env.date = desk.view.date;
        env.scopes.retain(|s| s.id != desk.scope);
        assert!(project(&desk, &env, true).is_empty());
    }
}
