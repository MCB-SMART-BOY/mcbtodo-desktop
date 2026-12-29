use super::*;
use mcbtodo_client::desk::{Quota, TokenUsage, TurnMetrics};

fn tokens() -> TokenUsage {
    TokenUsage {
        last_input: 317,
        last_cached: 101,
        last_output: 97,
        last_total: 414,
        total: 414,
        window: Some(16384),
    }
}

#[test]
fn recent_input_does_not_add_output_or_count_cached_input_twice() {
    let share = gauges::context(tokens());
    assert_eq!(share.label, "约 1.9%");
    assert_eq!(share.fraction, Some(317.0 / 16384.0));
    assert!(!share.excess);
}

#[test]
fn unavailable_zero_and_over_limit_windows_do_not_suggest_a_balance() {
    let mut t = tokens();
    t.window = None;
    assert_eq!(gauges::context(t).fraction, None);
    t.window = Some(0);
    assert_eq!(gauges::context(t).fraction, None);
    t.window = Some(316);
    let excess = gauges::context(t);
    assert_eq!((excess.excess, excess.fraction), (true, Some(1.0)));
    assert!(!excess.label.contains('%'));
    t.window = Some(u64::MAX);
    t.last_input = 0;
    assert_eq!(gauges::context(t).label, "0%");
    t.last_input = 1;
    assert_eq!(gauges::context(t).label, "< 0.1%");
    t.last_input = u64::MAX - 1;
    assert_eq!(gauges::context(t).label, "< 100%");
    t.last_input = u64::MAX;
    assert_eq!(gauges::context(t).label, "100%");
}

#[test]
fn reported_limits_are_neither_assumed_nor_relabelled_as_remaining() {
    let mut q = Quota {
        used_percent: 17,
        minutes: Some(300),
        resets_at: None,
    };
    assert_eq!(gauges::period(q), "5 小时");
    assert_eq!(gauges::reset(q, chrono_tz::UTC), None);
    q.minutes = Some(10080);
    assert_eq!(gauges::period(q), "7 天");
    q.minutes = None;
    assert_eq!(gauges::period(q), "周期未报告");
    q.minutes = Some(90);
    assert_eq!(gauges::period(q), "90 分钟");
    q.resets_at = Some(i64::MAX);
    assert_eq!(gauges::reset(q, chrono_tz::UTC), None);
    q.resets_at = Some(1_800_000_000);
    assert_ne!(
        gauges::reset(q, chrono_tz::UTC),
        gauges::reset(q, chrono_tz::Asia::Shanghai)
    );
}

#[test]
fn a_single_report_does_not_repeat_the_total_time_or_retries_in_details() {
    let mut info = AgentTurnInfo {
        tokens: Some(tokens()),
        metrics: TurnMetrics {
            retries: 2,
            duration_ms: Some(4900),
            tools: 3,
            timed_tools: 2,
            tool_ms: 170,
            ..Default::default()
        },
        ..Default::default()
    };
    let lines = breakdown(&info, true);
    let text = format!("{lines:?}");
    for term in ["414", "4.9", "重试", "317", "累计"] {
        assert!(!text.contains(term), "{text}");
    }
    for term in ["101", "97", "170 毫秒", "2/3"] {
        assert!(text.contains(term), "{text}");
    }
    info.tokens.as_mut().unwrap().total = 951;
    assert!(breakdown(&info, true).contains(&("模型会话累计", "951 tokens".into())));
    let many = format!("{:?}", breakdown(&info, false));
    for term in ["414", "4.9 秒", "重试", "951"] {
        assert!(many.contains(term), "{many}");
    }
}

#[test]
fn absent_measurements_do_not_turn_into_reported_zeroes() {
    assert_eq!(figure(0, "0 tokens".into()), "未报告");
    assert_eq!(figure(1, "0 tokens".into()), "0 tokens");
    assert_eq!(coverage("整轮耗时", 0, 3), "整轮耗时");
    assert_eq!(coverage("整轮耗时", 1, 3), "整轮耗时 · 1/3 轮");
    assert_eq!(coverage("整轮耗时", 3, 3), "整轮耗时");
}

#[test]
fn pending_statistics_clear_does_not_follow_another_chat_or_scope() {
    let mut desk = crate::desk::tests::desk();
    let mut sheet = Sheet::new(&desk);
    assert_eq!(sheet.inspect, None);
    sheet.clear = Some(clear::Pending::capture(std::iter::once(Id::new_v4())));
    assert!(sheet.matches(&desk));
    assert!(!sheet.matches(&desk.independent_view()));
    desk.scope = Id::new_v4();
    assert!(!sheet.matches(&desk));
}

#[test]
fn account_limits_require_both_the_current_turn_and_the_current_receipt() {
    let id = Id::new_v4();
    let info = AgentTurnInfo {
        id: 9,
        ..Default::default()
    };
    assert!(is_current_report(info, 9, id, Some(id)));
    assert!(!is_current_report(info, 8, id, Some(id)));
    assert!(!is_current_report(info, 9, id, None));
    assert!(!is_current_report(info, 9, id, Some(Id::new_v4())));
    assert!(!is_current_report(
        AgentTurnInfo::default(),
        0,
        id,
        Some(id)
    ));
}

#[test]
fn returning_to_page_one_resets_the_expansion_and_scroll_offset() {
    let desk = crate::desk::tests::desk();
    let mut sheet = Sheet::new(&desk);
    sheet.page = 3;
    sheet.inspect = Some(Id::new_v4());
    sheet.scroll.set_offset(gpui_kit::point(px(0.), px(-160.)));
    sheet.go_to(0);
    assert_eq!(sheet.page, 0);
    assert_eq!(sheet.inspect, None);
    assert_eq!(sheet.scroll.offset(), Default::default());
}
