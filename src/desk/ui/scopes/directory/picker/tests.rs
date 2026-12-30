use super::*;
use mcbtodo_client::model::{
    WorkItemStatus,
    workspace::{Member, WorkItem},
};
fn id(n: u128) -> Id {
    Id::from_u128(n)
}
fn inventory() -> Environment {
    let mut env = super::super::super::test_environment(id(1), id(91), id(92));
    for (n, home, name) in [
        (2, 1, "展览"),
        (3, 2, "展厅"),
        (4, 3, "第一场"),
        (5, 1, "展览"),
        (6, 5, "展厅"),
    ] {
        let mut s = env.scopes[0].clone();
        s.id = id(n);
        s.home = Some(id(home));
        s.name = name.into();
        env.scopes.push(s);
    }
    env
}
fn ids(rows: &[Choice], folded: &HashSet<Id>, query: &str) -> Vec<Id> {
    visible(rows, folded, query)
        .into_iter()
        .map(|i| rows[i].id)
        .collect()
}
#[test]
fn moving_excludes_the_entire_owned_subtree_even_in_search() {
    let env = inventory();
    let rows = choices(&env, id(1), Some(id(2)));
    assert_eq!(ids(&rows, &HashSet::new(), ""), [1, 5, 6].map(id));
    assert!(!rows[0].selectable);
    assert!(rows[1].selectable && rows[2].selectable);
    assert!(ids(&rows, &HashSet::new(), "第一场").is_empty());
    assert_eq!(ids(&rows, &HashSet::new(), "展厅"), [id(6)]);
    assert_eq!(ids(&rows, &[id(1)].into(), ""), [id(1)]);
    assert_eq!(ids(&rows, &[id(1)].into(), "展厅"), [id(6)]);
    let mut only = env;
    only.scopes.truncate(4);
    assert!(choices(&only, id(1), Some(id(2))).is_empty());
}

#[test]
fn collecting_is_independent_of_ownership_and_folded_ancestors() {
    let mut env = inventory();
    env.members.push(Member {
        scope: id(1),
        item: id(2),
    });
    let rows = choices(&env, id(1), None);
    let folded = [id(2)].into();
    assert_eq!(ids(&rows, &folded, ""), [1, 91, 2, 5, 6].map(id));
    assert!(!rows[2].selectable);
    assert_eq!(ids(&rows, &folded, "第一场"), [id(4)]);
    assert_eq!(ids(&rows, &folded, "展厅"), [3, 4, 6].map(id));
    assert_eq!(ids(&rows, &folded, ""), [1, 91, 2, 5, 6].map(id));
    assert!(
        rows.iter()
            .filter(|r| r.id == id(3) || r.id == id(6))
            .all(|r| r.repeated)
    );
}
#[test]
fn large_inventory_can_find_the_last_work_by_title_or_exact_id() {
    let mut env = inventory();
    for n in 1..=1215 {
        env.items.push(WorkItem {
            id: id(n + 100),
            home: id(4),
            rev: 1,
            title: format!("**片段**{n}"),
            due: None,
            block: None,
            extra_blocks: vec![],
            execution: Default::default(),
            inbox: false,
            status: WorkItemStatus::Todo,
        });
    }
    env.members.push(Member {
        scope: id(1),
        item: id(101),
    });
    let rows = choices(&env, id(1), None);
    let folded = [id(3)].into();
    assert_eq!(rows.len(), 1214 + 7);
    assert_eq!(ids(&rows, &folded, "  片段1215  "), [id(1315)]);
    assert_eq!(ids(&rows, &folded, &id(1315).to_string()), [id(1315)]);
    assert!(ids(&rows, &folded, &id(101).to_string()).is_empty());
    assert_eq!(ids(&rows, &folded, ""), [1, 91, 2, 3, 5, 6].map(id));
}
