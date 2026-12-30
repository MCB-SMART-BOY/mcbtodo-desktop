use super::*;
use crate::desk::tests::desk;
use mcbtodo_client::{
    desk::Message,
    model::workspace::{Scope, WorkItem},
};

fn schedule(desk: &Desk, arg: &str) -> Choices {
    times::schedule(
        desk,
        arg,
        Default::default(),
        "2026-03-01T00:00:00Z".parse().unwrap(),
    )
}

fn work_row(n: u128, title: &str) -> Row {
    Row {
        item: WorkItem {
            id: Id::from_u128(n),
            home: Id::from_u128(1),
            rev: 1,
            title: title.into(),
            status: Default::default(),
            inbox: false,
            due: None,
            block: None,
            extra_blocks: vec![],
            execution: Default::default(),
        },
        requires: vec![],
        dependents: vec![],
        blocked_by: vec![],
        outside_blockers: None,
        ready: false,
        today: false,
        overdue: false,
        yesterday: false,
        unscheduled: true,
    }
}

#[test]
fn work_completion_finds_the_last_row_without_changing_the_original_id() {
    let mut desk = desk();
    let rows = &mut Arc::make_mut(&mut desk.view).rows;
    *rows = (1..=1214).map(|n| work_row(n, "电影筹备")).collect();
    rows.push(work_row(1215, "**电影**策展"));
    rows[0].item.inbox = true;
    let first = work(&desk, "").0;
    assert_eq!(first.len(), 12);
    assert_eq!(first[0].insert, Id::from_u128(2).to_string());
    for query in ["影展", "#1215", "1215", "04bf", "电影策展"] {
        let entries = work(&desk, query).0;
        assert_eq!(
            entries[0].insert,
            Id::from_u128(1215).to_string(),
            "{query}"
        );
        assert_eq!(entries[0].label, "电影策展");
        assert!(entries.len() <= 12);
    }
    assert_eq!(
        work(&desk, &Id::from_u128(1215).to_string()),
        Choices::default()
    );
}

#[test]
fn scope_numbers_and_same_titles_keep_their_own_destinations() {
    let mut desk = desk();
    desk.scopes = ["影展", "导演", "导演"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| Scope {
            id: Id::from_u128(i as u128 + 1),
            home: (i > 0).then_some(Id::from_u128(1)),
            name: name.into(),
            rev: 1,
            project: None,
        })
        .collect();
    let rows = scopes(&desk, "导演").0;
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].detail, rows[1].detail);
    assert_eq!(
        scopes(&desk, "#3").0[0].insert,
        desk.scopes[2].id.to_string()
    );
    assert_eq!(scopes(&desk, "影展 / 导演").0.len(), 2);
}

#[test]
fn sessions_keep_the_sdk_order_when_a_hidden_conversation_is_skipped() {
    let chats = (1..=4)
        .map(|n| Conversation {
            id: Id::from_u128(n),
            title: "核对字幕".into(),
            count: 1,
            updated: 0,
        })
        .collect();
    let rows = sessions("字幕", chats, 3, |id| id.as_u128() <= 2).0;
    assert_eq!(rows.len(), 2);
    assert!(rows[0].detail.starts_with("#3"));
    assert_eq!(rows[0].insert, Id::from_u128(3).to_string());
    assert!(!rows[1].detail.contains("#4"));
}

#[test]
fn branch_points_use_message_numbers_and_never_quote_private_text() {
    let mut desk = desk();
    desk.messages = [true, false, true, false]
        .map(|user| Message {
            user,
            text: "不用于候选".into(),
            actor: None,
            model: None,
            plan: None,
            tools: vec![],
        })
        .to_vec();
    let entries = branch(&desk, "").0;
    assert_eq!(
        entries
            .iter()
            .map(|e| e.insert.as_str())
            .collect::<Vec<_>>(),
        ["end", "3", "1"]
    );
    assert!(!format!("{entries:?}").contains("不用于候选"));
    for point in ["3 新提问", "03 新提问", "5 全文"] {
        assert_eq!(branch(&desk, point), Choices::default());
    }
    assert!(branch(&desk, "2").0.is_empty());
    assert!(branch(&desk, "2 新提问").1.is_some());
    assert!(
        branch(&desk, &format!("end {}", "字".repeat(81)))
            .1
            .is_some()
    );
    desk.messages.pop();
    assert!(!branch(&desk, "").0.iter().any(|e| e.insert == "end"));
}

#[cfg(target_os = "linux")]
#[test]
fn restricted_programs_come_only_from_cached_recipient_names() {
    let mut kit = AgentKit::default();
    for (name, protocol) in [
        ("codex", "codex"),
        ("codex", "codex"),
        ("编辑", "acp"),
        ("未知", "unsupported"),
        ("终端", "tui"),
    ] {
        kit.programs.push(mcbtodo_client::desk::AgentProgram {
            name: name.into(),
            protocol: protocol.into(),
            program: "/synthetic/private/path".into(),
        });
    }
    let rows = programs(&desk(), &kit, false, "").0;
    assert_eq!(
        rows.iter().map(|r| r.insert.as_str()).collect::<Vec<_>>(),
        ["local", "codex", "编辑"]
    );
    assert!(!format!("{rows:?}").contains("private"));
    assert!(!rows[1].detail.contains("codex · codex"));
    assert_eq!(programs(&desk(), &kit, false, "CodeX").0[0].insert, "codex");
    assert!(programs(&desk(), &kit, true, "").0.is_empty());
    for raw in [
        "codex --local",
        "codex --existing",
        "codex --service private",
    ] {
        let choices = programs(&desk(), &kit, false, raw);
        assert!(choices.0.is_empty());
        assert!(!format!("{choices:?}").contains("private"));
    }
}

#[cfg(target_os = "linux")]
#[test]
fn sharing_is_never_offered_for_an_ordinary_question_or_restricted_user() {
    for arg in [
        "",
        "-",
        "--",
        "--foo",
        "核对 --f",
        "--focus",
        "--focus 说明",
        "--f 说明",
    ] {
        assert!(ask(arg, None, true).0.is_empty());
    }
    for input in ["--f", "--fo", "--focus", "--focus 说明"] {
        assert_eq!(ask(input, Some("未授权"), true), hint("未授权"));
    }
    assert!(ask("--f", None, false).0.is_empty());
    assert_eq!(ask("--f", None, true).0[0].insert, "--focus ");
    assert!(shares("--focus 核对"));
    assert!(!shares("核对 --focus"));
}

#[test]
fn due_is_a_calendar_date_and_today_is_a_day_only_alias() {
    let desk = desk();
    assert!(times::date(&desk, "/due", "today").0.is_empty());
    assert_eq!(times::date(&desk, "/day", "今天").0[0].insert, "today");
    assert_eq!(times::date(&desk, "/due", "2028-02-29"), Choices::default());
    assert!(times::date(&desk, "/due", "2027-02-29").1.is_some());
    assert_eq!(times::date(&desk, "/due", "").0[1].insert, "2026-12-20");
}
#[test]
fn schedule_choices_round_trip_across_midnight_and_both_dst_transitions() {
    let mut desk = desk();
    assert_eq!(
        schedule(&desk, "2027-01-01T1").0[0].insert,
        "2027-01-01T10:00 11:00"
    );
    assert_eq!(
        schedule(&desk, "23:50").0[0].insert,
        "23:50 2026-12-20T00:20"
    );
    assert_eq!(schedule(&desk, "12:00 13:00"), Choices::default());
    assert!(schedule(&desk, "12:00 11:00").1.is_some());
    desk.zone = chrono_tz::America::New_York;
    for invalid in ["2026-11-01T01:30", "2026-03-08T02:30"] {
        assert!(schedule(&desk, invalid).0.is_empty());
    }
    for start in ["2026-03-08T01:45", "2026-11-01T01:30:00-04:00"] {
        let rows = schedule(&desk, start).0;
        assert_eq!(rows.len(), 3);
        for (row, minutes) in rows.iter().zip([30, 60, 90]) {
            let (a, b) = row.insert.split_once(' ').unwrap();
            let span = parse_block(a, b, desk.zone).unwrap();
            assert_eq!((span.end() - span.start()).num_minutes(), minutes);
        }
    }
}

#[test]
fn incomplete_clocks_do_not_claim_invalid_dates_or_reversed_ranges() {
    let desk = desk();
    for arg in [
        "2026-1",
        "2026-12-3",
        "2026-12-31T0",
        "09:",
        "09:2",
        "09:30 09:4",
        "09:30 1",
    ] {
        let guide = schedule(&desk, arg).1.unwrap_or_default();
        assert!(
            !["无效", "晚于", "超出", "不存在", "重复时刻"]
                .iter()
                .any(|t| guide.contains(t)),
            "{arg} {guide}"
        );
    }
    for (arg, reason) in [
        ("2026-13-40", "月份"),
        ("2027-02-29", "日期无效"),
        ("2026-02-30T09:10", "日期无效"),
        ("24:00", "小时"),
        ("19:75", "分钟"),
        ("09:00 30:00", "小时"),
        ("12:00 13:60", "分钟"),
        ("09:00 2026-20-01T09:00", "月份"),
        ("09:30 09:30", "晚于"),
        ("23:30 01:30", "2026-12-20T01:30"),
    ] {
        let (rows, guide) = schedule(&desk, arg);
        assert!(rows.is_empty(), "{arg}");
        assert!(
            guide.as_deref().is_some_and(|t| t.contains(reason)),
            "{arg} {guide:?}"
        );
    }
}

#[test]
fn default_slots_use_local_now_preferred_hours_and_all_visible_active_segments() {
    use crate::appearance::layers::Hours;
    let mut desk = desk();
    let zone = chrono_tz::Asia::Shanghai;
    desk.zone = zone;
    let now = "2026-12-19T11:20:00+08:00".parse().unwrap();
    let slot = |start: &str, end: &str| {
        let span = parse_block(start, end, zone).unwrap();
        TimeBlock {
            start: span.start_utc(),
            end: span.end_utc(),
        }
    };
    let mut row = work_row(2, "不显示安排名称");
    row.item.block = Some(slot("2026-12-18T23:00", "2026-12-19T10:30"));
    row.item.extra_blocks = vec![
        slot("2026-12-19T14:00", "15:00"),
        slot("2026-12-19T19:00", "20:00"),
    ];
    let rows = &mut Arc::make_mut(&mut desk.view).rows;
    rows.push(row);
    let mut inbox = work_row(3, "收件");
    inbox.item.inbox = true;
    inbox.item.block = Some(slot("2026-12-19T07:00", "22:00"));
    rows.push(inbox);
    let (options, hint) = times::schedule(&desk, "", Hours::default(), now);
    assert!(hint.unwrap().contains("当前可见日程"));
    assert_eq!(
        options
            .iter()
            .map(|e| e.insert.as_str())
            .collect::<Vec<_>>(),
        ["11:30 12:30", "15:00 16:00", "20:00 21:00"]
    );
    let early = "2026-12-19T08:00:00+08:00".parse().unwrap();
    let hours = Hours {
        start: 8 * 60,
        end: 11 * 60 + 30,
    };
    let morning = times::schedule(&desk, "", hours, early).0;
    assert_eq!(morning.len(), 1);
    assert_eq!(morning[0].insert, "10:30 11:30");
    let (none, guide) = times::schedule(&desk, "", hours, now);
    assert!(none.is_empty() && guide.unwrap().contains("未找到"));
    let past = "2026-12-20T00:30:00+08:00".parse().unwrap();
    assert!(
        times::schedule(&desk, "", Hours::default(), past)
            .0
            .is_empty()
    );
    let note = schedule(&desk, "14:30 15:30").1.unwrap();
    assert!(note.contains("重叠") && !note.contains("不显示安排名称"));
    assert_eq!(schedule(&desk, "15:00 16:00"), Choices::default());
    desk.focus = Some(Id::from_u128(2));
    assert!(
        schedule(&desk, "14:30 15:30")
            .1
            .unwrap()
            .contains("另一时段")
    );
    assert_eq!(schedule(&desk, "09:30 10:00"), Choices::default());
}

#[test]
fn explicit_arguments_never_offer_an_enter_replacement() {
    let mut d = desk();
    Arc::make_mut(&mut d.view).rows = vec![
        work_row(1, "另一个"),
        work_row(2, "1"),
        work_row(3, "**策展**"),
    ];
    for q in ["1", "**策展**", &Id::from_u128(1).simple().to_string()] {
        assert_eq!(work(&d, q), Choices::default(), "{q}");
    }
    d.scopes = vec![Scope {
        id: Id::from_u128(2),
        home: None,
        name: "电影".into(),
        rev: 1,
        project: None,
    }];
    for q in ["01", "电影"] {
        assert_eq!(scopes(&d, q), Choices::default());
    }
    for q in ["1", "2"] {
        assert!(
            sessions(
                q,
                vec![Conversation {
                    id: Id::from_u128(2),
                    title: "第1期 第2期".into(),
                    count: 0,
                    updated: 0
                }],
                1,
                |_| false
            )
            .0
            .is_empty()
        );
    }
    for q in ["09:00 10:0", "9:0 10:0", "09:00 10:3"] {
        assert_eq!(schedule(&d, q), Choices::default(), "{q}");
    }
}

#[test]
fn mixed_terms_require_all_words_and_find_late_matches() {
    let mut d = desk();
    let rows = &mut Arc::make_mut(&mut d.view).rows;
    *rows = (1..=1214).map(|n| work_row(n, "发布")).collect();
    rows.push(work_row(1215, "发布Desktop版本"));
    assert!(work(&d, "发布 0").0.is_empty());
    for q in ["ＤＥＳＫ 发布", "发布 desk", "desk发"] {
        assert_eq!(work(&d, q).0.len(), 1, "{q}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn all_cached_profiles_are_discoverable_and_display_the_dispatch_name() {
    let mut kit = AgentKit::default();
    for name in (0..15)
        .map(|n| format!("profile-{n}"))
        .chain(["codex".into(), "Codex".into()])
    {
        kit.programs.push(mcbtodo_client::desk::AgentProgram {
            name,
            protocol: "acp".into(),
            program: "/private".into(),
        });
    }
    let rows = programs(&desk(), &kit, false, "").0;
    assert_eq!(rows.len(), 18);
    let matches = programs(&desk(), &kit, false, "code").0;
    assert_eq!(matches.len(), 2);
    assert_ne!(matches[0].detail, matches[1].detail);
    assert!(programs(&desk(), &kit, false, "codex").0.is_empty());
}

#[test]
fn relative_dates_follow_the_workspace_midnight_not_the_view() {
    let mut d = desk();
    d.zone = chrono_tz::Asia::Shanghai;
    let now = "2028-02-28T16:01:00Z".parse().unwrap();
    for (arg, expected) in [
        ("今天", "2028-02-29"),
        ("明天", "2028-03-01"),
        ("后天", "2028-03-02"),
    ] {
        let rows = times::date_at(&d, "/due", arg, now).0;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].insert, expected);
    }
    assert!(
        schedule(&d, "09:00 10:00 11:00")
            .1
            .unwrap()
            .contains("两个时刻")
    );
}

#[test]
fn mixed_search_in_visible_paths_and_numbered_sessions() {
    let mut d = desk();
    d.scopes = (1..=1215)
        .map(|n| Scope {
            id: Id::from_u128(n),
            home: (n > 1).then_some(Id::from_u128(1)),
            name: match n {
                1 => "发布",
                1215 => "Desktop",
                _ => "其他",
            }
            .into(),
            rev: 1,
            project: None,
        })
        .collect();
    let rows = scopes(&d, "desk 发布").0;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].insert, Id::from_u128(1215).to_string());
    let chats = (1..=1215)
        .map(|n| Conversation {
            id: Id::from_u128(n),
            title: if n > 1213 { "发布 Desktop" } else { "发布" }.into(),
            count: 1,
            updated: 0,
        })
        .collect();
    let rows = sessions("ＤＥＳＫ 发布", chats, 1215, |id| {
        id.as_u128() == 1214
    })
    .0;
    assert_eq!(rows.len(), 1);
    assert!(rows[0].detail.starts_with("#1215"));
}

#[test]
fn ambiguous_raw_titles_show_only_the_matching_destinations() {
    let mut d = desk();
    Arc::make_mut(&mut d.view).rows = vec![
        work_row(1, "策展"),
        work_row(2, "**策展**"),
        work_row(3, "**策展**"),
    ];
    let (rows, guide) = work(&d, "**策展**");
    assert_eq!(rows.len(), 2);
    assert_ne!(rows[0].detail, rows[1].detail);
    assert!(guide.unwrap().contains("同名"));
    assert_eq!(numbered("001", 1, "无效"), Some(Choices::default()));
    assert_eq!(numbered("2", 1, "无效"), Some(hint("无效")));
}
