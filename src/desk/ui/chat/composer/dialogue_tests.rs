use super::dialogue::*;
use mcbtodo_client::desk::{AgentQuestion, AgentTurnInfo, Quota, Supplement, TokenUsage};

#[test]
fn reported_durations_and_input_share_keep_missing_values_distinct_from_zero() {
    let mut info = AgentTurnInfo::default();
    info.metrics.retries = 2;
    info.metrics.retrying = true;
    info.metrics.compacted = true;
    info.metrics.tools = 3;
    info.metrics.timed_tools = 2;
    info.metrics.tool_ms = 1521;
    info.metrics.duration_ms = Some(59950);
    let summary = meter(&info).join(" ");
    for s in ["1 分 0 秒", "2/3", "1.5 秒", "重试", "已压缩"] {
        assert!(summary.contains(s), "{summary}");
    }
    info.tokens = Some(TokenUsage {
        last_input: 2048,
        last_cached: 1824,
        last_output: 512,
        last_total: 2560,
        total: 8000,
        window: Some(8192),
    });
    let line = meter(&info).join(" ");
    assert!(line.contains("25%") && !line.contains("剩余") && !line.contains("75%"));
    info.tokens.as_mut().unwrap().window = Some(1024);
    assert!(!meter(&info).join(" ").contains("200%"));
}

#[test]
fn no_default_or_silent_mismatch_on_a_question() {
    let choice:AgentQuestion=serde_json::from_str(r#"{"header":"字幕","question":"语言？","id":"q","options":[{"label":"简体","description":""}]}"#).unwrap();
    assert_eq!(literal(&choice, None, None), None);
    assert_eq!(literal(&choice, None, Some("任意")), None);
    assert_eq!(literal(&choice, Some(0), None), Some("简体".into()));
    assert_eq!(literal(&choice, Some(1), None), None);
    let other: AgentQuestion =
        serde_json::from_str(r#"{"header":"场地","question":"位置？","id":"q","options":null}"#)
            .unwrap();
    assert_eq!(literal(&other, None, Some("  ")), None);
    assert_eq!(literal(&other, None, Some("讲坛")), Some("讲坛".into()));
    assert_eq!(literal(&other, None, Some(&"a".repeat(4097))), None);
}

#[test]
fn limits_show_exact_last_and_total_with_no_guessed_balance() {
    let mut i = AgentTurnInfo::default();
    assert!(meter(&i).is_empty());
    i.tokens = Some(TokenUsage {
        last_input: 100,
        last_cached: 46,
        last_output: 17,
        last_total: 117,
        total: 960,
        window: None,
    });
    i.primary = Some(Quota {
        used_percent: 21,
        minutes: Some(300),
        resets_at: None,
    });
    let s = meter(&i).join("\n");
    for key in ["100", "46", "17", "117", "960", "5 小时", "21%"] {
        assert!(s.contains(key), "{s}");
    }
    assert!(!s.contains("窗口") && !s.contains("费用"));
}

#[test]
fn a_receipt_never_assumes_a_missing_supplement_was_delivered() {
    let mut i = AgentTurnInfo {
        id: 12,
        supplement: Some((6, Supplement::Accepted)),
        ..Default::default()
    };
    assert_eq!(receipt(Some(i), 12, 6), Supplement::Accepted);
    assert_eq!(receipt(Some(i), 11, 6), Supplement::Unconfirmed);
    i.supplement = Some((8, Supplement::Accepted));
    assert_eq!(receipt(Some(i), 12, 6), Supplement::Unconfirmed);
    assert_eq!(receipt(None, 12, 6), Supplement::Unconfirmed);
}

#[test]
fn live_reads_must_never_freeze_a_temporary_receipt() {
    assert_eq!(settled(Supplement::Queued), None);
    assert_eq!(settled(Supplement::Sending), None);
    assert_eq!(
        settled(Supplement::Unconfirmed),
        Some(Supplement::Unconfirmed)
    );
}

#[test]
fn starting_another_question_retires_success_but_keeps_unconfirmed_text() {
    assert!(retire_on_new_question(Some(Supplement::Accepted)));
    for unresolved in [
        None,
        Some(Supplement::Sending),
        Some(Supplement::Queued),
        Some(Supplement::Unconfirmed),
        Some(Supplement::Rejected),
        Some(Supplement::NotSent),
    ] {
        assert!(!retire_on_new_question(unresolved));
    }
}

#[test]
fn an_unconfirmed_steer_consumes_only_the_auto_send_arm() {
    use super::queue::Waiting;
    use Supplement::*;
    for status in [
        None,
        Some(Queued),
        Some(Sending),
        Some(NotSent),
        Some(Rejected),
        Some(Unconfirmed),
    ] {
        let mut waiting = Waiting::default();
        waiting.push("保持原文".to_owned(), ()).unwrap();
        assert!(waiting.arm(1, 42));
        let permitted = allow_after_steer(true, true, status);
        assert_eq!(waiting.continuation(42, permitted), None);
        assert_eq!(waiting.armed(), None);
        assert_eq!(waiting.find(1).unwrap().text, "保持原文");
        assert!(allow_after_steer(false, true, status));
    }
    assert!(allow_after_steer(true, true, Some(Accepted)));
    assert!(!allow_after_steer(true, false, Some(Accepted)));
}
