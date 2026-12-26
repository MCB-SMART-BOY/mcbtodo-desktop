use super::*;
const A: Id = Id::from_u128(1);
const B: Id = Id::from_u128(2);
#[test]
fn unicode_and_latin_width_are_normalized_without_rewriting_the_source() {
    assert_eq!(rank(&fold("CAFÉ"), A, "Ｃａｆｅ\u{301}"), Some(1));
    assert_eq!(rank("影展", A, "影展会议"), Some(2));
    assert_eq!(rank("影展", A, "参加影展会议"), Some(3));
    assert_eq!(rank("影展", A, "电影策展"), Some(4));
    assert_eq!(rank("展影", A, "电影策展"), None);
    assert_eq!(rank(&A.to_string(), A, "第二个"), Some(0));
    assert_eq!(rank("/done", A, "完成"), None);
}
#[test]
fn equal_names_are_distinct_and_a_large_source_cannot_starve_another() {
    let hit = |target| Hit {
        target,
        rank: 1,
        title: "同名".into(),
        note: String::new(),
    };
    let (rows, more) = page(
        vec![
            hit(Target::Work(B)),
            hit(Target::Plan(B)),
            hit(Target::Work(A)),
        ],
        1,
    );
    assert!(more.any());
    assert_eq!(
        rows.iter().map(|r| r.target).collect::<Vec<_>>(),
        [Target::Work(A), Target::Plan(B)]
    );
}

fn fixture(count: usize) -> Sources {
    use mcbtodo_client::model::{WorkItemStatus, workspace::WorkItem};
    let mut desk = crate::desk::tests::desk();
    let home = desk.scope;
    let rows = &mut Arc::make_mut(&mut desk.view).rows;
    for idx in 0..count {
        let item = WorkItem {
            id: Id::from_u128(100 + idx as u128),
            home,
            rev: 1,
            title: format!("影展工作 {idx} · 上午场次确认"),
            status: WorkItemStatus::Todo,
            inbox: false,
            due: None,
            block: None,
            execution: Default::default(),
        };
        rows.push(Row {
            item,
            requires: vec![],
            dependents: vec![],
            blocked_by: vec![],
            outside_blockers: None,
            ready: true,
            today: false,
            overdue: false,
            yesterday: false,
            unscheduled: true,
        });
    }
    #[cfg(feature = "team")]
    for (index, row) in rows.iter_mut().take(50).enumerate() {
        use mcbtodo_client::desk::{Performer, Run, RunStatus};
        let stamp = "2026-12-19T12:00:00Z".parse().unwrap();
        let actor = Id::from_u128(9);
        row.item.execution.runs.push(Run {
            id: Id::from_u128(4000 + index as u128),
            executor: Performer::Me,
            planned: None,
            assignment: Default::default(),
            assigned_by: actor,
            started: stamp,
            started_by: actor,
            ended: Some(stamp),
            ended_by: Some(actor),
            status: RunStatus::PendingReview,
            result: "校对完毕".repeat(32),
            feedback: "场次表".into(),
            reviewed_by: None,
            reviewed_with: None,
            review_assigned_by: None,
        });
    }
    Sources {
        desk: Arc::new(desk),
        docs: Documents::default(),
        #[cfg(feature = "team")]
        actors: HashMap::new(),
        #[cfg(feature = "inbox")]
        inbox: vec![],
    }
}

#[test]
fn only_available_sources_contribute_and_current_text_can_match() {
    let mut src = fixture(2);
    src.docs.titles.push((B, "说明".into()));
    src.docs.text.insert(A, "影展".into()); // missing from the visible resource list
    src.docs.text.insert(B, "影展".into());
    Arc::make_mut(&mut Arc::make_mut(&mut src.desk).view).rows[0]
        .item
        .inbox = true;
    #[cfg(feature = "inbox")]
    src.inbox.push((Id::from_u128(100), "影展".into()));
    let (rows, more) = src.scan("影展", PAGE);
    assert!(!more.any());
    assert!(rows.iter().any(|h| h.target == Target::Resource(B)));
    assert!(!rows.iter().any(|h| h.target == Target::Resource(A)));
    assert!(
        !rows
            .iter()
            .any(|h| h.target == Target::Work(Id::from_u128(100)))
    );
    #[cfg(feature = "inbox")]
    assert!(
        rows.iter()
            .any(|h| h.target == Target::Inbox(Id::from_u128(100)))
    );
}
#[test]
#[cfg(feature = "team")]
fn the_same_run_id_and_title_in_two_homes_still_give_two_destinations() {
    let mut src = fixture(2);
    let rows = &mut Arc::make_mut(&mut Arc::make_mut(&mut src.desk).view).rows;
    for (row, home) in rows.iter_mut().zip([A, B]) {
        row.item.home = home;
        row.item.title = "核对字幕".into();
        row.item.execution.runs[0].id = B;
    }
    let (hits, more) = src.scan("场次表", PAGE);
    assert!(!more.any());
    assert_eq!(
        hits.iter().map(|h| h.target).collect::<Vec<_>>(),
        [
            Target::Run {
                home: A,
                item: Id::from_u128(100),
                run: B
            },
            Target::Run {
                home: B,
                item: Id::from_u128(101),
                run: B
            }
        ]
    );
}

#[test]
#[cfg(feature = "team")]
#[ignore = "opt-in release timing of the local matcher, excluding view acquisition and drawing"]
fn measure_loaded_lookup() {
    use std::time::Instant;
    for count in [572, 2048] {
        let sources = fixture(count);
        for q in ["影展", "校对", "不存在"] {
            let mut timings = vec![];
            for i in 0..105 {
                let src = Sources {
                    desk: sources.desk.clone(),
                    docs: Documents::default(),
                    actors: HashMap::new(),
                    inbox: vec![],
                };
                let start = Instant::now();
                let (hits, more) = src.scan(std::hint::black_box(q), PAGE);
                let elapsed = start.elapsed().as_micros();
                assert_eq!(more.any(), q != "不存在");
                assert_eq!(
                    hits.len(),
                    match q {
                        "影展" => 2 * PAGE,
                        "校对" => PAGE,
                        _ => 0,
                    }
                );
                if i >= 5 {
                    timings.push(elapsed);
                }
            }
            timings.sort_unstable();
            let case = match q {
                "影展" => "title",
                "校对" => "result",
                _ => "miss",
            };
            println!(
                "rows={count} runs=50 case={case} n={} p50_us={} p95_us={} max_us={}",
                timings.len(),
                timings[49],
                timings[94],
                timings[99]
            );
        }
    }
}

#[test]
fn visible_short_ids_match_with_or_without_a_hash_and_keep_collisions() {
    let a = Id::from_u128(0xabcdef11 << 96);
    let b = Id::from_u128((0xabcdef11 << 96) + 1);
    for q in ["abcdef11", "#ABCDEF11"] {
        for id in [a, b] {
            assert_eq!(rank(&fold(q), id, "同名"), Some(0));
        }
    }
    assert_eq!(rank("abcdef1", a, "同名"), None);
}

#[test]
fn snippets_explain_a_body_match_without_crossing_utf8_boundaries() {
    let body = format!("{}\n字幕校对\n{}", "长".repeat(40), "行".repeat(60));
    let note = excerpt(&body, "字幕").unwrap();
    assert!(note.starts_with('…') && note.ends_with('…') && note.contains("字幕校对"));
    assert!(excerpt("Ｃａｆｅ\u{301}", "café").is_some());
    assert!(!note.contains('\n'));
}

#[test]
fn source_groups_remain_contiguous_and_exact_match_leads() {
    let hit = |target, rank| Hit {
        target,
        rank,
        title: String::new(),
        note: String::new(),
    };
    let (hits, _) = page(
        vec![
            hit(Target::Work(A), 1),
            hit(Target::Plan(B), 4),
            hit(Target::Plan(A), 0),
        ],
        PAGE,
    );
    assert_eq!(
        hits.into_iter().map(|h| h.target).collect::<Vec<_>>(),
        [Target::Plan(A), Target::Plan(B), Target::Work(A)]
    );
}

#[test]
fn expand_preserves_the_id_and_down_reaches_the_ninth_work_before_another_group() {
    let hits = (1..=12)
        .map(|id| Target::Work(Id::from_u128(id)))
        .chain([Target::Resource(A)])
        .map(|target| Hit {
            target,
            rank: 1,
            title: "FilmReview".into(),
            note: String::new(),
        })
        .collect::<Vec<_>>();
    let (first, more) = page(hits.clone(), PAGE);
    assert!(!more.after(&first, 6));
    assert!(more.after(&first, 7));
    assert!(!more.after(&first, 8));
    let old = Some(first[7].target);
    let (second, more) = page(hits, PAGE * 2);
    assert!(!more.any());
    assert_eq!(next_hit(&second, old, Request::Expand), 7);
    assert_eq!(
        second[next_hit(&second, old, Request::Advance)].target,
        Target::Work(Id::from_u128(9))
    );
}

#[test]
fn lookup_tab_and_shift_tab_include_only_visible_actions() {
    use LookupPart::*;
    assert_eq!(Results.cycle(false, true), Coverage);
    assert_eq!(Coverage.cycle(false, true), More);
    assert_eq!(More.cycle(false, true), Results);
    assert_eq!(Results.cycle(true, true), More);
    assert_eq!(More.cycle(true, true), Coverage);
    assert_eq!(Coverage.cycle(true, true), Results);
    assert_eq!(Results.cycle(true, false), Coverage);
    assert_eq!(Coverage.cycle(false, false), Results);
}
