use super::*;
fn rank(q: &str, id: Id, title: &str) -> Option<u8> {
    Query::new(q).rank(id, title)
}
fn excerpt(text: &str, q: &str) -> Option<String> {
    Query::new(q).excerpt(text)
}
const A: Id = Id::from_u128(1);
const B: Id = Id::from_u128(2);
#[test]
fn unicode_and_latin_width_are_normalized_without_rewriting_the_source() {
    assert_eq!(rank("CAFÉ", A, "Ｃａｆｅ\u{301}"), Some(1));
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
            hit(Target::Plan(A, B)),
            hit(Target::Work(A)),
        ],
        1,
    );
    assert!(more.any());
    assert_eq!(
        rows.iter().map(|r| r.target).collect::<Vec<_>>(),
        [Target::Work(A), Target::Plan(A, B)]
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
            extra_blocks: vec![],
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
            agent_delivery: None,
            review_assigned_by: None,
        });
    }
    Sources::new(Arc::new(desk))
}

#[test]
fn only_available_sources_contribute_and_current_text_can_match() {
    let mut src = fixture(2);
    src.docs.titles.push((B, "说明".into()));
    src.docs.excerpts.insert(Target::Resource(A), "影展".into()); // missing from the visible resource list
    src.docs.excerpts.insert(Target::Resource(B), "影展".into());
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
                let src = Sources::new(sources.desk.clone());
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
            assert_eq!(rank(q, id, "同名"), Some(0));
        }
    }
    assert_eq!(rank("abcdef1", a, "同名"), None);
    for id in [Id::from_u128(0x23beef), Id::from_u128(0x56beef)] {
        assert_eq!(rank("#BEEF", id, "同名"), Some(0));
        assert_eq!(rank("…beef", id, "同名"), Some(0));
    }
    assert_eq!(rank("#beef", a, "同名"), None);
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
            hit(Target::Plan(A, B), 4),
            hit(Target::Plan(A, A), 0),
        ],
        PAGE,
    );
    assert_eq!(
        hits.into_iter().map(|h| h.target).collect::<Vec<_>>(),
        [Target::Plan(A, A), Target::Plan(A, B), Target::Work(A)]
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
    let (mut first, mut more) = page(hits, PAGE);
    assert!(!more.after(&first, 6));
    assert!(more.after(&first, 7));
    assert!(!more.after(&first, 8));
    let old = Some(first[7].target);
    first.append(&mut more.0);
    let (second, more) = page(first, PAGE * 2);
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
    assert_eq!(Results.cycle(false, false, true, true), Include);
    assert_eq!(Include.cycle(false, true, true, true), Ask);
    assert_eq!(Ask.cycle(true, false, false, true), Results);
    assert_eq!(Results.cycle(false, true, false, false), Coverage);
    assert_eq!(Coverage.cycle(false, true, false, false), More);
    assert_eq!(More.cycle(false, true, false, false), Results);
    assert_eq!(Results.cycle(true, true, false, false), More);
    assert_eq!(More.cycle(true, true, false, false), Coverage);
    assert_eq!(Coverage.cycle(true, true, false, false), Results);
    assert_eq!(Results.cycle(true, false, false, false), Coverage);
    assert_eq!(Coverage.cycle(false, false, false, false), Results);
}

#[test]
#[ignore = "requires MCB_RUNTIME_DIR with a matching core binary"]
fn unopened_material_and_unselected_plan_are_searchable_in_a_live_workspace() -> anyhow::Result<()>
{
    use anyhow::{Context, ensure};
    use mcbtodo_client::{
        desk::{DeskAction, environment::ResourceEdit, workspace::Target as WorkspaceTarget},
        model::WorkspacePaths,
    };
    ensure!(std::env::var_os("MCB_RUNTIME_DIR").is_some());
    ensure!(std::env::var_os("MCB_SESSION").is_none() && std::env::var_os("MCB_VAULT").is_none());
    let home = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(home.path().canonicalize()?);
    let root = paths.home_dir().join("查找");
    let ws = WorkspaceTarget::discover(&paths, Some(&root))?;
    let mut desk = ws
        .connect(
            &paths,
            Some(chrono_tz::UTC),
            Some("2026-12-19".parse()?),
            "查找",
        )
        .1?;
    desk.edit_resource(
        desk.view.cursor.clone(),
        ResourceEdit::Create {
            home: desk.scope,
            markdown: true,
            text: "# 材料\n未打开正文专项验收".into(),
        },
    )?;
    let doc = desk.environment()?.resources[0].clone();
    desk.execute(DeskAction::Notes)?;
    desk.execute(DeskAction::Add("会议".into()))?;
    let id = desk.view.rows[0].item.id;
    desk.propose_slots(&[id], "13:27 14:57")?;
    let plan = desk.plan.as_ref().context("no draft")?;
    let first = plan.id;
    assert_eq!(plan.basis.as_ref().unwrap().notes[0].revision, doc.revision);
    desk.propose_slots(&[id], "09:00 10:00")?;
    assert_ne!(desk.plan.as_ref().unwrap().id, first);
    let mut src = Sources::new(Arc::new(desk.clone()));
    let (_, status, _) = src.full_text("专项验收", || false)?;
    assert!(status.contains("正文 1/1") && status.contains("计划明细 2/2"));
    let hits = src.scan("专项验收", PAGE).0;
    assert!(hits.iter().any(|h| h.target == Target::Resource(doc.id)));
    let mut src = Sources::new(Arc::new(desk.clone()));
    src.full_text("13:27", || false)?;
    let hits = src.scan("13:27", PAGE).0;
    assert!(
        hits.iter()
            .any(|h| h.target == Target::Plan(desk.scope, first))
    );
    desk.execute(DeskAction::NewChat("影展专场回顾".into()))?;
    let target = Target::Chat(desk.scope, desk.conversation_id());
    assert_eq!(desk.conversations()[0].count, 0);
    let src = Sources::new(Arc::new(desk.clone()));
    assert!(
        src.scan("影展专场回顾", PAGE)
            .0
            .iter()
            .any(|h| h.target == target)
    );
    let original = desk.view.cursor.clone();
    let mut other = desk.independent_view();
    other.execute(DeskAction::Add("无关工作".into()))?;
    let update = ResourceEdit::Revise {
        expected_revision: Some(doc.revision),
        home: desk.scope,
        id: doc.id,
        media: doc.media,
        text: "# 新版".into(),
    };
    desk.edit_resource(original.clone(), update.clone())?;
    assert!(other.edit_resource(original, update).is_err());
    desk.select_plan(first)?;
    assert!(desk.execute(DeskAction::Review).is_err());
    assert!(desk.propose_slots(&[id], "10:00 11:00").is_err());
    desk.execute(DeskAction::Notes)?;
    desk.propose_slots(&[id], "10:00 11:00")?;
    desk.execute(DeskAction::Review)?;
    desk.execute(DeskAction::Confirm)?;
    assert!(
        desk.view
            .rows
            .iter()
            .any(|r| r.item.id == id && r.item.block.is_some())
    );
    desk.send_ephemeral("/notes off")?;
    desk.execute(DeskAction::Add("另一项工作".into()))?;
    let other = desk
        .view
        .rows
        .iter()
        .find(|r| r.item.title == "另一项工作")
        .unwrap()
        .item
        .id;
    desk.propose_slots(&[other], "16:00 17:00")?;
    assert!(desk.plan.as_ref().unwrap().basis.is_none());
    Ok(())
}

#[test]
fn a_question_can_find_an_unopened_document_without_sending_its_contents() {
    let src = fixture(2);
    let q = "请问影展工作什么时候开始？";
    assert!(
        src.scan(q, PAGE)
            .0
            .iter()
            .any(|h| h.target == Target::Work(Id::from_u128(100)))
    );
    assert!(excerpt("讨论片尾字幕的校对。", "请帮我查找片尾字幕？").is_some());
}

#[test]
#[ignore = "requires MCB_RUNTIME_DIR with a matching core binary"]
fn a_sibling_work_and_its_unopened_text_are_found_without_switching() -> anyhow::Result<()> {
    use mcbtodo_client::{
        desk::{DeskAction, environment::ResourceEdit, workspace::Target as WorkspaceTarget},
        model::WorkspacePaths,
    };
    assert!(
        std::env::var_os("MCB_RUNTIME_DIR").is_some() && std::env::var_os("MCB_SESSION").is_none()
    );
    let home = tempfile::tempdir()?;
    let paths = WorkspacePaths::from_home(home.path().canonicalize()?);
    let root = paths.home_dir().join("跨范围");
    let ws = WorkspaceTarget::discover(&paths, Some(&root))?;
    let mut desk = ws
        .connect(
            &paths,
            Some(chrono_tz::UTC),
            Some("2026-12-19".parse()?),
            "影展",
        )
        .1?;
    let root = desk.scope;
    desk.edit_resource(
        desk.view.cursor.clone(),
        ResourceEdit::Child {
            home: root,
            name: "剪辑部".into(),
        },
    )?;
    let sibling = desk.scopes.iter().find(|s| s.name == "剪辑部").unwrap().id;
    desk.enter_scope(sibling)?;
    desk.execute(DeskAction::Add("跨日字幕".into()))?;
    let work = desk.view.rows[0].item.id;
    desk.edit_resource(
        desk.view.cursor.clone(),
        ResourceEdit::Create {
            home: sibling,
            markdown: true,
            text: "# 内页\n来自远处的特殊文字".into(),
        },
    )?;
    let doc = desk.environment()?.resources[0].id;
    desk.propose_slots(&[work], "14:12 14:44")?;
    let plan = desk.plan.as_ref().unwrap().id;
    desk.enter_scope(root)?;
    assert!(desk.view.rows.iter().all(|r| r.item.id != work));
    let original = Observation::capture(&desk);
    let mut src = Sources::new(Arc::new(desk.clone()));
    src.full_text("跨日字幕", || false)?;
    let hits = src.scan("跨日字幕", PAGE).0;
    assert!(hits.iter().any(|h| h.target == Target::Work(work)));
    assert!(hits.iter().any(|h| h.target == Target::Plan(sibling, plan)));
    let mut src = Sources::new(Arc::new(desk.clone()));
    src.full_text("14:44", || false)?;
    assert!(
        src.scan("14:44", PAGE)
            .0
            .iter()
            .any(|h| h.target == Target::Plan(sibling, plan))
    );
    let mut src = Sources::new(Arc::new(desk.clone()));
    src.full_text("特殊文字", || false)?;
    assert_eq!(src.docs.options[&Target::Resource(doc)], Choice::OtherScope);
    assert_eq!(src.docs.options[&Target::Work(work)], Choice::OtherScope);
    assert!(
        src.scan("特殊文字", PAGE)
            .0
            .iter()
            .any(|h| h.target == Target::Resource(doc) && h.note.contains("剪辑部"))
    );
    assert_eq!(original, Observation::capture(&desk));
    assert_eq!(desk.scope, root);
    assert_eq!(desk.environment()?.cursor, desk.view.cursor);
    Ok(())
}
