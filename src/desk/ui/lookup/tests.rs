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
        passage: None,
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

#[cfg(target_os = "linux")]
#[test]
fn native_model_search_uses_public_names_and_respects_scope_only_lookup() {
    let mut src = fixture(0);
    src.local_models = vec!["pi", "omp", "private-alias"];
    let (hits, _) = src.scan("ＯＭＰ", PAGE);
    assert!(matches!(
        hits.first().map(|h| h.target),
        Some(Target::Setting("OMP"))
    ));
    assert_eq!(hits.iter().filter(|h| h.title == "OMP").count(), 1);
    let mut src = fixture(0);
    src.local_models = vec!["private-alias"];
    assert!(
        !src.scan("private-alias", PAGE)
            .0
            .iter()
            .any(|h| matches!(h.target, Target::Setting(_)))
    );
    let mut src = fixture(0);
    src.branch_docs = true;
    src.local_models = vec!["omp"];
    assert!(src.scan("omp", PAGE).0.is_empty());
    assert!(
        !fixture(0)
            .scan("omp", PAGE)
            .0
            .iter()
            .any(|h| h.target == Target::Setting("OMP"))
    );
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
        passage: None,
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
            passage: None,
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

fn lighthouse() -> Environment {
    use mcbtodo_client::model::workspace::Scope;
    let id = Id::from_u128;
    let desk = crate::desk::tests::desk();
    let scopes = [
        (1, None, "灯塔"),
        (2, Some(1), "观测"),
        (3, Some(2), "东堤"),
        (4, Some(1), "修缮"),
        (5, None, "隔岸"),
        (6, Some(1), "保管"),
    ]
    .map(|(n, parent, name)| Scope {
        id: id(n),
        home: parent.map(id),
        rev: 1,
        name: name.into(),
        project: None,
    })
    .into();
    let resources = (1..=136)
        .map(|n| {
            let home = match n {
                129 => 1,
                130 | 135 => 2,
                131 | 136 => 3,
                133 => 5,
                134 => 6,
                _ => 4,
            };
            let media = match n {
                135 => "text/typst",
                128 => "text/plain",
                _ => "text/markdown",
            };
            serde_json::from_value(serde_json::json!({
                "id": id(1000+n), "revision": id(2000+n), "rev": 1, "len": 10,
                "hash": "content", "home": id(home), "media": media
            }))
            .unwrap()
        })
        .collect();
    Environment {
        scopes,
        resources,
        date: desk.view.date,
        cursor: desk.view.cursor.clone(),
        editable: true,
        labels: Default::default(),
        items: vec![],
        members: vec![],
        relations: vec![],
        today: Default::default(),
    }
}

// Self-contained fictional source text. Generate the long appendix at test time.
fn lighthouse_text(n: u128) -> String {
    match n {
        1128 => format!("{}长文尾标", "长文🌿\r\n".repeat(4096)),
        1129 => "# 航行指南\n\n海蓝刻度　来自当前范围说明。实测波长 $\\lambda=2\\pi/k$。\n\n## 测量方法\n\n收起这节时，下面的推导和两个三级标题都应隐藏。\n\n### 校准\n\n$$\n\\int_0^1 2x\\,dx=1\n$$\n\n### 校准\n\n第二个同名标题的专属词为「雾笛回声」。行内代码 `$x^2$` 保持原样。\n\n## 附录\n\n这一节保持可见。\n".into(),
        1130 => "# 当班记录\n\n## 容器\n\n### 读数\n\n海蓝刻度。中文与标点相连，海蓝刻度。\n第一组是 $a_1=2$，第二组是 $a_2=4$。\n\n| 取样 | 数量 |\n|---|---|\n| 浅水 | $2^3$ |\n\n## 注记\n\n```text\n## 看似标题\n费用 $9 和 $18\n$$\na_1\n$$\n```\n\n坏式测试 $\\frac{1}{$。后文的标记是「晚潮未退」。\n".into(),
        1131 => "# 索引\n\n## 罕见字\n\n🌿海蓝刻度与潮汐。只有孙范围记录了「蓝鲸换气」。\n".into(),
        1132 => "# 维修清单\n\n相同词根「海蓝」，没有所查整词。\n".into(),
        1133 => "# 旁站\n\n海蓝刻度。界外孤帆。\n".into(),
        1134 => "# 封存备件\n\n海蓝刻度。封存铆钉。\n".into(),
        1135 => "= 近岸\n#let sample = 3\n$ sum_(i=1)^3 i = 6 $\n原生标识「桅顶星光」。\n".into(),
        1136 => {
            let mut text = String::from("# 批次记录\n");
            for i in 1..=140 {
                text.push_str(&format!("\n## 第 {i:03} 级\n\n小船编号 {i:03}，重复读数 $x_{i}={i}$。\n"));
            }
            text.push_str("\n末段专属词「白鸥落帆」。\n");
            text
        }
        _ => "填充".into(),
    }
}

fn branch_hits(env: &Environment, scope: u128, query: &str) -> Vec<Hit> {
    let mut src = fixture(0);
    src.branch_docs = true;
    src.docs.literal = query.to_owned();
    let desk = Arc::make_mut(&mut src.desk);
    desk.scope = Id::from_u128(scope);
    desk.scopes.clone_from(&env.scopes);
    let mut coverage = Coverage::default();
    src.docs
        .complete_inventory(
            &src.desk,
            env,
            &Query::new(query),
            &mut coverage,
            true,
            |doc, rev| {
                assert_eq!(rev.as_u128(), doc.as_u128() + 1000);
                Ok(Some(lighthouse_text(doc.as_u128())))
            },
        )
        .unwrap();
    assert!(src.docs.options.is_empty());
    assert_eq!(coverage.documents, coverage.bodies);
    let (mut hits, more) = src.scan(query, PAGE);
    assert!(!more.any());
    hits.sort_by_key(|h| h.target);
    hits
}

#[test]
fn branch_search_checks_each_document_count_and_source_line() {
    use mcbtodo_client::model::workspace::{Relation, RelationKind};
    let id = Id::from_u128;
    let mut env = lighthouse();
    env.scopes.retain(|s| s.id != id(6));
    env.resources.retain(|d| d.home != id(6));
    for (source, home, target) in [(1, 1, 1129), (90, 2, 1130), (3, 3, 1131)] {
        env.relations.push(Relation {
            source: id(source),
            home: id(home),
            target: id(target),
            id: id(3000 + target),
            kind: RelationKind::Describes,
            rev: 1,
            binding: None,
        });
    }
    // (resource, literal occurrences, zero-based source line)
    for (scope, query, expected) in [
        (
            1,
            "海蓝刻度",
            vec![(1129, 1, 2), (1130, 2, 6), (1131, 1, 4)],
        ),
        (2, "海蓝刻度", vec![(1130, 2, 6), (1131, 1, 4)]),
        (3, "海蓝刻度", vec![(1131, 1, 4)]),
        (4, "海蓝刻度", vec![]),
        (1, "界外孤帆", vec![]),
        (1, "封存铆钉", vec![]),
        (1, "蓝鲸换气", vec![(1131, 1, 4)]),
        (1, "白鸥落帆", vec![(1136, 1, 562)]),
        (1, "晚潮未退", vec![(1130, 1, 23)]),
        (1, "雾笛回声", vec![(1129, 1, 16)]),
        (5, "界外孤帆", vec![(1133, 1, 2)]),
        (1, "桅顶星光", vec![(1135, 1, 3)]),
        (1, "长文尾标", vec![(1128, 1, 4096)]),
    ] {
        let hits = branch_hits(&env, scope, query);
        assert_eq!(hits.len(), expected.len(), "{scope} {query}");
        for (hit, (n, count, line)) in hits.iter().zip(expected) {
            assert_eq!(hit.target, Target::Resource(id(n)));
            assert_eq!(
                hit.passage,
                Some(Passage {
                    revision: id(n + 1000),
                    line,
                    count
                })
            );
            assert!(hit.note.contains(query));
            match n {
                1129 | 1131 => assert!(hit.note.contains("范围说明")),
                1130 => assert!(hit.note.contains("工作说明")),
                1135 => assert!(!hit.title.contains("sample")),
                _ => (),
            }
        }
    }
}

#[test]
fn switching_visibility_removes_the_restricted_hit_and_blocks_its_old_destination() {
    let id = Id::from_u128;
    let mut desk = crate::desk::tests::desk();
    desk.scope = A;
    let mut env = lighthouse();
    let full = branch_hits(&env, 1, "海蓝刻度");
    assert_eq!(full.len(), 4);
    assert_eq!(
        full.iter().map(|h| h.passage.unwrap().count).sum::<usize>(),
        5
    );
    let old = full
        .iter()
        .find(|h| h.target == Target::Resource(id(1134)))
        .unwrap();
    assert_eq!(
        old.target.destination(&desk, &env, old.passage),
        Some(id(6))
    );
    // The scope itself stays visible when just its document is withdrawn.
    env.resources.retain(|d| d.id != id(1134));
    assert_eq!(old.target.destination(&desk, &env, old.passage), None);
    assert!(branch_hits(&env, 6, "海蓝刻度").is_empty());
    assert!(branch_hits(&env, 1, "封存铆钉").is_empty());
    let restricted = branch_hits(&env, 1, "海蓝刻度");
    assert_eq!(restricted.len(), 3);
    assert!(
        restricted.iter().all(|h| h.target != old.target
            && !h.title.contains("封存")
            && !h.note.contains("封存"))
    );
    // Removing an intermediate scope severs inheritance, even if its
    // grandchild is independently visible.
    env.scopes.retain(|s| s.id != id(2));
    assert!(branch_hits(&env, 1, "蓝鲸换气").is_empty());
    assert_eq!(branch_hits(&env, 3, "蓝鲸换气").len(), 1);
}

#[test]
fn local_typst_is_counted_once_and_a_scoped_ticket_never_supplements_notes() {
    let mut env = lighthouse();
    env.resources.retain(|r| r.id == Id::from_u128(1135));
    let doc = &env.resources[0];
    let q = Query::new("桅顶星光");
    for editable in [true, false] {
        env.editable = editable;
        let mut src = fixture(0);
        Arc::make_mut(&mut src.desk).scope = doc.home;
        src.docs.titles.push((doc.id, "原生样本".into()));
        let mut coverage = Coverage {
            documents: 1,
            ..Default::default()
        };
        src.docs
            .complete_inventory(&src.desk, &env, &q, &mut coverage, false, |id, rev| {
                assert!(editable);
                assert_eq!((id, rev), (doc.id, doc.revision));
                Ok(Some("桅顶星光".into()))
            })
            .unwrap();
        assert_eq!(coverage.documents, 1);
        assert_eq!(coverage.bodies, usize::from(editable));
        assert!(!src.docs.options.contains_key(&Target::Resource(doc.id)));
        assert_eq!(src.scan("桅顶星光", PAGE).0.len(), usize::from(editable));
    }
}

#[test]
fn branch_refresh_drops_collected_outsiders_and_rechecks_the_current_revision() {
    let id = Id::from_u128;
    let mut env = lighthouse();
    env.resources
        .retain(|d| matches!(d.id.as_u128(), 1130 | 1133));
    let query = "海蓝刻度";
    let q = Query::new(query);
    let original = lighthouse_text(1130);
    let edited = original.replacen(query, "新刻度", 1);
    let mut previous: Option<Hit> = None;
    for (revision, count, text) in [
        (2130, 2, &original),
        (4000, 1, &edited),
        (4001, 2, &original),
        (4002, 0, &original),
    ] {
        env.resources[0].revision = id(revision);
        let mut src = fixture(0);
        src.branch_docs = true;
        src.docs.literal = query.into();
        Arc::make_mut(&mut src.desk).scope = A;
        if let Some(old) = &previous {
            assert_eq!(old.target.destination(&src.desk, &env, old.passage), None);
        }
        // A document collected here but owned by a sibling was already scanned.
        src.docs.titles.push((id(1133), query.into()));
        src.docs
            .excerpts
            .insert(Target::Resource(id(1133)), query.into());
        let mut coverage = Coverage::default();
        env.editable = count != 0;
        src.docs
            .complete_inventory(&src.desk, &env, &q, &mut coverage, true, |doc, rev| {
                assert_eq!(doc, id(1130));
                assert_eq!(rev, id(revision));
                assert_ne!(count, 0);
                Ok(Some(text.clone()))
            })
            .unwrap();
        let (hits, _) = src.scan(query, PAGE);
        if count == 0 {
            assert!(hits.is_empty());
            assert_eq!(coverage.bodies, 0);
        } else {
            assert_eq!(hits.len(), 1);
            assert_eq!(
                hits[0].passage,
                Some(Passage {
                    revision: id(revision),
                    line: 6,
                    count
                })
            );
            previous = hits.into_iter().next();
        }
    }
}
