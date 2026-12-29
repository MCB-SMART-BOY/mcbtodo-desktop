use super::*;
use std::sync::atomic::AtomicBool;

fn lane(desk: Desk) -> Channel {
    Channel {
        desk: Arc::new(desk),
        live: Some(LiveReply {
            #[cfg(mcb_chat_history)]
            dialogue: Default::default(),
            id: Id::new_v4(),
            cancel: Arc::new(AtomicBool::new(false)),
            attached: false,
            #[cfg(all(feature = "team", target_os = "linux"))]
            skills: vec![],
            prompt: "question".into(),
            message: None,
            approval: Some(7),
            stopping: false,
            quit_when_done: false,
            _poll: gpui_kit::Task::ready(()),
        }),
        session: WindowSession::default(),
        receipt: None,
        error: None,
        status: None,
    }
}

#[test]
fn conversation_is_not_a_turn_token_and_cancel_cannot_reach_a_sibling() {
    let a = test_desk();
    let b = a.independent_view();
    let (alpha, beta) = (a.conversation_id(), b.conversation_id());
    let mut turns = Turns::default();
    let (mut left, right) = (lane(a), lane(b));
    let old = left.live.as_ref().unwrap().id;
    let other = right.live.as_ref().unwrap().id;
    let unrelated = Arc::clone(&right.live.as_ref().unwrap().cancel);
    left.live.as_mut().unwrap().stop(&left.desk);
    assert!(left.live.as_ref().unwrap().stopping);
    assert!(left.live.as_ref().unwrap().approval.is_none());
    assert!(!unrelated.load(Ordering::Acquire));
    turns.parked.insert(alpha, left);
    turns.parked.insert(beta, right);
    assert!(turns.accepts(alpha, old));
    assert!(!turns.accepts(alpha, other));
    assert!(!turns.accepts(beta, old));
    let replacement = lane((*turns.parked[&alpha].desk).clone());
    turns.parked.insert(alpha, replacement);
    assert!(!turns.accepts(alpha, old));
    assert_eq!(turns.active_count(), 2);
    drop(turns);
    assert!(unrelated.load(Ordering::Acquire));
}

#[test]
fn a_foreground_probe_must_never_adopt_a_different_stream_or_a_new_epoch() {
    let a = test_desk();
    let b = a.independent_view();
    let mut session = WindowSession::default();
    let ticket = session.begin(&a).unwrap();
    let mut reply = a.clone();
    assert!(!ticket.join_question(&b, &mut reply));
    assert!(ticket.join_question(&a, &mut reply));
    Arc::make_mut(&mut reply.view).cursor.epoch = Id::new_v4();
    assert!(!ticket.join_question(&a, &mut reply));
    assert!(session.finish(&ticket));
    assert!(!session.finish(&ticket));
}

#[test]
fn unknown_results_stay_bound_to_user_text_and_must_not_restart() {
    let mut parked = lane(test_desk());
    let sent = Submission {
        source: Source::Chat(ComposerInput::Text("/ask private expansion".into())),
        original: Some("typed".to_owned()),
        transcript: true,
    };
    let live = parked.live.take().unwrap();
    let turn = TurnState {
        progress: QuestionProgress::Unknown,
        ..Default::default()
    };
    let receipt = TurnReceipt::complete(&sent, &live, &parked.desk, turn, true, false);
    assert_eq!(receipt.prompt.as_deref(), Some("typed"));
    assert!(receipt.copy_text.is_none());
    assert_eq!(receipt.settled(&parked.desk, false), (live.id, false));
    assert!(receipt.needs_check());
    parked.receipt = Some(receipt);
    let mut turns = Turns::default();
    turns.parked.insert(parked.desk.conversation_id(), parked);
    assert_eq!(turns.unresolved(), 1);
    assert!(!turns.busy());
}

#[test]
fn switching_by_number_uses_the_sdk_catalogue_and_never_parses_message_text() {
    let mut desk = test_desk();
    let prior = desk.conversation_id();
    desk.execute(DeskAction::NewChat("second".into())).unwrap();
    assert_eq!(switch_target(&desk, " /switch  2 "), Some(prior));
    assert_eq!(
        switch_target(&desk, &format!("/switch {prior}")),
        Some(prior)
    );
    for invalid in [
        "/switch",
        "/switch 0",
        "/switch 1 a",
        "/switch 3",
        " /ask /switch 1",
    ] {
        assert_eq!(switch_target(&desk, invalid), None);
    }
}
