use super::*;

#[test]
fn stale_source_results_do_not_cross_grants_scopes_or_requests() {
    let ticket = Id::new_v4();
    let access = Access {
        base: Cursor {
            root: Id::new_v4(),
            epoch: Id::new_v4(),
            seq: 1,
            digest: "one".into(),
        },
        scope: Id::new_v4(),
        user: Id::new_v4(),
        session: Some(Id::new_v4()),
        inventory: 5,
    };
    let state = Sources {
        access: Some(access.clone()),
        request: Some(ticket),
        ..Default::default()
    };
    assert!(state.accepts(Some(&access), ticket));
    assert!(!state.accepts(None, ticket));
    assert!(!state.accepts(Some(&access), Id::new_v4()));
    for changed in [
        Access {
            session: Some(Id::new_v4()),
            ..access.clone()
        },
        Access {
            user: Id::new_v4(),
            ..access.clone()
        },
        Access {
            scope: Id::new_v4(),
            ..access.clone()
        },
        Access {
            inventory: 6,
            ..access.clone()
        },
        Access {
            base: Cursor {
                seq: 2,
                ..access.base.clone()
            },
            ..access.clone()
        },
    ] {
        assert!(!state.accepts(Some(&changed), ticket));
    }
}

#[test]
fn sending_requires_the_exact_body_model_account_and_endpoint_reviewed() {
    let dest = Recipient {
        agent: "codex".into(),
        model: Some(("mini".into(), false)),
        endpoint: Some("http://127.0.0.1:3001".into()),
    };
    let preview = Review {
        recipient: dest.clone(),
        question: "question".into(),
        body: "selected\n".into(),
    };
    assert!(preview.matches(&dest, "selected\n"));
    assert!(!preview.matches(&dest, "selected"));
    for changed in [
        Recipient {
            agent: "other".into(),
            ..dest.clone()
        },
        Recipient {
            model: Some(("mini".into(), true)),
            ..dest.clone()
        },
        Recipient {
            model: Some(("large".into(), false)),
            ..dest.clone()
        },
        Recipient {
            endpoint: None,
            ..dest.clone()
        },
    ] {
        assert!(!preview.matches(&changed, "selected\n"))
    }
}

#[test]
fn navigating_away_drops_the_reader_and_the_transient_answer() {
    use mcbtodo_client::vault::Selection;
    use std::sync::Arc;
    let marker = Arc::new(());
    let held = marker.clone();
    let item = Resource::new(
        Selection::Live {
            mount: Id::new_v4(),
            key: "row".into(),
        },
        "private label".into(),
        "text/plain".into(),
        move || {
            let _ = &held;
            Ok("private".into())
        },
    );
    let mut room = Room {
        tab: Tab::Sources,
        sources: Sources {
            request: Some(Id::new_v4()),
            rows: vec![item.clone()],
            reading: Some(Reading {
                resource: item,
                text: "private".into(),
            }),
            screen: Screen::Answer("private reply".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let place = room.position();
    assert_eq!(Arc::strong_count(&marker), 2);
    room.select(Tab::Directory);
    assert_eq!(Arc::strong_count(&marker), 1);
    room.restore(place);
    assert!(room.sources.rows.is_empty() && room.sources.reading.is_none());
    assert!(room.sources.request.is_none() && matches!(room.sources.screen, Screen::List));
}

#[test]
fn route_by_identity_without_falling_back_to_a_different_account() {
    let a = Id::new_v4();
    let b = Id::new_v4();
    let resolve = |candidates: &[Option<Id>], active| route(candidates.iter().copied(), active, a);
    assert_eq!(resolve(&[None, Some(a), Some(b)], 0), Ok(1));
    assert_eq!(resolve(&[None, Some(b), Some(a)], 1), Ok(2));
    assert!(resolve(&[None, Some(b)], 1).is_err());
    let many = [None, Some(a), Some(b), Some(a)];
    assert!(resolve(&many, 0).is_err());
    assert_eq!(resolve(&many, 3), Ok(3));
}
