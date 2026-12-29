use super::dialogue::*;
use mcbtodo_client::desk::{AgentQuestion, AgentTurnInfo, Quota, Supplement, TokenUsage};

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
