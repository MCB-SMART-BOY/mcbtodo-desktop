//! Simulate the same repeated Save action as the plan date editor. A direct
//! client on the service socket independently checks what actually persisted.
use super::*;
use mcbtodo_client::{
    desk::{Desk, DeskAction, UnconfirmedPlan},
    model::Id,
};
use std::{
    io::{self, Read},
    net::Shutdown,
    os::unix::net::{UnixListener, UnixStream},
};

#[test]
#[ignore = "requires the matching synthetic core"]
fn losing_a_revision_reply_requires_reopening_that_plan() -> Result<()> {
    let home = private_dir()?;
    let ws = Workspace::new(&runtime_dir()?, home.path())?;
    ws.cli(&["workspace", "init", "Revision"])?;
    let _service = ws.start()?;
    let draft = |name: &str| -> Result<Id> {
        let work = ws.cli(&["add", name, "--ids"])?;
        Ok(ws
            .cli(&["plan", "draft", "--due", work.trim(), DATE, "--ids"])?
            .trim()
            .parse()?)
    };
    let first = draft("one")?;
    let other = draft("two")?;
    let service = ws.paths.socket_path();
    let client = private_dir()?;
    let relay = WorkspacePaths::from_home(client.path().into());
    relay.prepare_state()?;
    let endpoint = relay.socket_path();
    fs::copy(
        service.with_extension("owner"),
        endpoint.with_extension("owner"),
    )?;
    let listener = UnixListener::bind(endpoint)?;
    listener.set_nonblocking(true)?;

    thread::scope(|scope| -> Result<()> {
        let ui = scope.spawn(|| -> Result<()> {
            let mut desk =
                Desk::calendar(&relay, ws.paths.vault_root(), chrono_tz::UTC, None, None)?;
            desk.select_plan(first)?;
            let save = DeskAction::SetDue {
                row: 0,
                date: Some("2026-12-20".parse()?),
            };
            let loss = desk.execute(save.clone()).unwrap_err();
            assert_eq!(
                loss.downcast_ref::<UnconfirmedPlan>()
                    .context("missing unknown outcome")?
                    .id,
                Some(first)
            );
            assert!(desk.plan_needs_recheck(first));
            assert!(!desk.plan_needs_recheck(other));
            let repeated = desk.execute(save.clone());
            desk.refresh()?;
            let after_poll = desk.execute(save.clone());
            assert!(desk.plan_needs_recheck(first));
            desk.select_plan(other)?;
            desk.execute(save)?;
            desk.select_plan(first)?;
            assert!(!desk.plan_needs_recheck(first));
            let plan = desk.plan.as_ref().context("missing rechecked plan")?;
            assert_eq!(plan.id, first);
            assert_eq!(
                ws.json(&["plan", "show", &first.to_string()])?["rows"][0]["edit"]["date"],
                "2026-12-20"
            );
            desk.execute(DeskAction::SetDue {
                row: 0,
                date: Some("2026-12-21".parse()?),
            })?;
            ensure!(repeated.is_err() && after_poll.is_err());
            for introduced_blocker in [false, true] {
                desk.select_plan(first)?;
                desk.execute(DeskAction::Review)?;
                assert!(desk.can_confirm());
                let preview = desk.plan.as_mut().context("missing reviewed plan")?;
                preview.rows[0].after = "translated".into();
                preview.conflicts.push(mcbtodo_client::PlanConflict {
                    row: None,
                    work: None,
                    hidden: true,
                    detail: String::new(),
                });
                assert!(desk.can_confirm(), "presentation and overlap are advisory");
                let preview = desk.plan.as_mut().unwrap();
                if introduced_blocker {
                    preview
                        .issues
                        .push(mcbtodo_client::PlanIssueReason::NoChange.at(1));
                } else {
                    preview.rows[0].selected = false;
                }
                assert!(!desk.can_confirm());
                if introduced_blocker {
                    assert!(desk.send("/confirm").is_err());
                } else {
                    assert!(desk.execute(DeskAction::Confirm).is_err());
                }
            }
            Ok(())
        });
        let mut revisions = Vec::new();
        let mut decisions = 0;
        while !ui.is_finished() {
            let (mut caller, _) = match listener.accept() {
                Ok(pair) => pair,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(3));
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            let mut server = UnixStream::connect(&service)?;
            for stream in [&caller, &server] {
                stream.set_read_timeout(Some(Duration::from_secs(15)))?;
            }
            let mut size = [0; 4];
            caller.read_exact(&mut size)?;
            let len = u32::from_be_bytes(size);
            ensure!((1..=65536).contains(&len));
            let mut body = vec![0; len as usize];
            caller.read_exact(&mut body)?;
            let frame: Value = serde_json::from_slice(&body)?;
            let op = &frame["body"]["operation"];
            let plan = &op.pointer("/scoped/operation").unwrap_or(op)["plan"]["request"];
            let revise = plan["action"] == "revise";
            if plan["action"] == "apply" || plan["action"] == "undo" {
                decisions += 1;
            }
            if revise {
                revisions.push(plan["id"].as_str().context("missing id")?.parse::<Id>()?);
            }
            server.write_all(&size)?;
            server.write_all(&body)?;
            let mut reply = vec![];
            server.read_to_end(&mut reply)?;
            if !revise || revisions.len() != 1 {
                caller.write_all(&reply)?;
            }
            caller.shutdown(Shutdown::Both)?;
        }
        let result = ui.join().unwrap();
        assert_eq!(decisions, 0, "a stale confirmation must not be dispatched");
        assert_eq!(
            revisions,
            [first, other, first],
            "only explicit edits after rechecking"
        );
        result
    })
}
