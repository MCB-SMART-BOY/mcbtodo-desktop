use super::*;

fn work(n: u128, title: &str) -> Target {
    Target {
        source: SearchSource::Work {
            id: Id::from_u128(n),
            rev: 3,
        },
        title: title.into(),
    }
}

#[test]
fn matching_favors_exact_and_prefix_hits_over_kind_aliases() {
    let targets = vec![
        work(1, "Open task"),
        work(2, "Task notes"),
        work(3, "整理"),
        work(4, "TASK"),
    ];
    let rows = material_choices(targets, "task", LIMIT);
    let titles = rows.iter().map(|r| r.title.as_str()).collect::<Vec<_>>();
    assert_eq!(titles, ["TASK", "Task notes", "Open task", "整理"]);
    assert_eq!(
        material_choices(vec![work(9, "不相关")], "任务", 1).len(),
        1
    );
    assert!(material_choices(vec![work(9, "不相关")], "影片", 1).is_empty());
}

#[test]
fn document_survives_a_large_queue_and_same_short_numbers_are_disambiguated() {
    let mut targets = (1..=1215).map(|i| work(i, "核对")).collect::<Vec<_>>();
    let note = Target {
        source: SearchSource::Note {
            id: Id::from_u128(5000),
            revision: Id::from_u128(5001),
        },
        title: "放映资料".into(),
    };
    targets.push(note.clone());
    for query in ["资料", "doc", "note"] {
        let rows = material_choices(targets.clone(), query, 10);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].action == Action::Add(note.clone()));
    }
    let rows = material_choices(targets, "", 10);
    assert_eq!(rows.len(), 10);
    assert_ne!(rows[0].detail, rows[1].detail);
    assert!(rows[1].action == Action::Add(note));
}

#[test]
fn a_queued_click_cannot_retarget_a_new_batch_or_revision() {
    let mut desk = crate::desk::tests::desk();
    let mut batch = Batch {
        token: Id::new_v4(),
        version: 7,
        recipient: Recipient::current(&desk),
        seen: Observation::capture(&desk),
        sigil: '@',
        query: "片单".into(),
        choices: material_choices(vec![work(1, "片单")], "片单", LIMIT),
    };
    let key = batch.rows().remove(0).key;
    assert!(batch.action(&key) == Some(Action::Add(work(1, "片单"))));
    assert!(batch.current(&desk, 7, '@'));
    assert!(!batch.current(&desk, 8, '@'));
    assert!(!batch.current(&desk, 7, '$'));
    Arc::make_mut(&mut desk.view).cursor.seq += 1;
    assert!(!batch.current(&desk, 7, '@'));
    batch.token = Id::new_v4();
    assert!(batch.action(&key).is_none());
    assert!(batch.action(&format!("{}:10", batch.token)).is_none());
}

#[cfg(all(feature = "team", target_os = "linux"))]
#[test]
fn skills_are_discovered_names_only_and_never_synthesized_from_input() {
    let names = ["film-check".into(), "mcbtodo-weekly-plan".into()];
    let rows = skill_choices(&names, "周");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].title, "周计划");
    assert!(rows[0].action == Action::Skill("mcbtodo-weekly-plan".into()));
    assert_eq!(skill_choices(&names, "check")[0].title, "film-check");
    let empty = skill_choices(&[], "mcbtodo-weekly-plan");
    assert_eq!(empty.len(), 1);
    assert_eq!(empty[0].title, "检索 Vault 技能…");
}

#[test]
fn parking_drops_only_pending_lookups_not_confirmed_material() {
    let desk = crate::desk::tests::desk();
    let mut draft = Materials::default();
    draft.add(work(1, "片单"), "节选", &desk);
    draft.pending = Some(Id::new_v4());
    draft.preparing = Some(Observation::capture(&desk));
    draft.park();
    assert!(draft.pending.is_none() && draft.preparing.is_none());
    assert_eq!(draft.items[0].excerpt, "节选");
    assert!(draft.recipient.as_ref() == Some(&Recipient::current(&desk)));
}
