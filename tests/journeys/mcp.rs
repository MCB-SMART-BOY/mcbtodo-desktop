//! Create and inspect drafts through a real MCP stdio connection.
//! Do not import the server's parser.
use serde_json::json;
use std::{
    io::{BufRead, BufReader},
    sync::mpsc::{Receiver, sync_channel},
};

use super::*;

struct Lines {
    child: Process,
    replies: Receiver<std::io::Result<String>>,
}

impl Lines {
    fn spawn(mut command: Command) -> Result<Self> {
        let mut child = Process(
            command
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?,
        );
        let stream = child.0.stdout.take().context("missing session stdout")?;
        let (tx, replies) = sync_channel(8);
        thread::spawn(move || {
            for line in BufReader::new(stream).lines() {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Ok(Self { child, replies })
    }

    fn send(&mut self, message: impl std::fmt::Display) -> Result<()> {
        let input = self.child.0.stdin.as_mut().context("session closed")?;
        writeln!(input, "{message}")?;
        Ok(())
    }

    fn receive(&self, deadline: Instant) -> Result<Value> {
        let remaining = deadline
            .checked_duration_since(Instant::now())
            .context("session timed out")?;
        let line = self.replies.recv_timeout(remaining)??;
        Ok(serde_json::from_str(&line)?)
    }

    fn finish(mut self) -> Result<()> {
        drop(self.child.0.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            if let Some(status) = self.child.0.try_wait()? {
                ensure!(status.success(), "session exited with {status}");
                return Ok(());
            }
            ensure!(Instant::now() < deadline, "session did not close");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

pub(super) struct Session {
    io: Lines,
    id: u64,
}

impl Session {
    fn request(&mut self, method: &str, params: Value, denied: bool) -> Result<Value> {
        self.id += 1;
        self.io
            .send(json!({"jsonrpc":"2.0","id":self.id,"method":method,"params":params}))?;
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let mut msg = self
                .io
                .receive(deadline)
                .with_context(|| format!("waiting for {method}"))?;
            if msg.get("id").is_none() && msg["method"].is_string() {
                continue;
            }
            ensure!(msg["id"] == self.id, "mismatched {method} reply: {msg}");
            if denied {
                ensure!(
                    msg["error"]["code"] == -32602 && msg.get("result").is_none(),
                    "expected tool denial: {msg}"
                );
                return Ok(Value::Null);
            }
            ensure!(
                msg.get("error").is_none() && msg.get("result").is_some(),
                "{method} failed: {msg}"
            );
            return Ok(msg["result"].take());
        }
    }

    fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.request(method, params, false)
    }

    pub(super) fn handshake(ws: &Workspace) -> Result<Self> {
        let mut cmd = ws.command("mcbtodo");
        cmd.args(["mcp", "serve"]);
        let mut s = Self {
            io: Lines::spawn(cmd)?,
            id: 0,
        };
        let version = "2025-11-25";
        let hello = s.rpc(
            "initialize",
            json!({"protocolVersion":version,
            "capabilities":{},"clientInfo":{"name":"mcbtodo-smoke","version":"1"}}),
        )?;
        ensure!(
            hello["protocolVersion"] == version,
            "MCP initialization failed"
        );
        s.io.send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))?;
        Ok(s)
    }

    fn inventory(&mut self) -> Result<Value> {
        let result = self.rpc("tools/list", json!({}))?;
        let mut tools = json!({});
        for t in list(&result["tools"])? {
            let name = text(&t["name"])?;
            ensure!(tools.get(name).is_none(), "duplicate tool {name}");
            tools[name] = t.clone();
        }
        Ok(tools)
    }

    fn denied(&mut self, name: &str, args: Value) -> Result<()> {
        self.request("tools/call", json!({"name":name,"arguments":args}), true)
            .with_context(|| format!("denying {name}"))?;
        Ok(())
    }

    fn rejected(&mut self, name: &str, args: Value, expected: Value) -> Result<()> {
        let r = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        ensure!(
            r["isError"] == true && r["structuredContent"] == expected,
            "{name} did not report the expected rejection"
        );
        Ok(())
    }

    pub(super) fn call(&mut self, name: &str, args: Value) -> Result<Value> {
        let mut r = self.rpc("tools/call", json!({"name":name,"arguments":args}))?;
        ensure!(
            r["isError"] != true && r["structuredContent"].is_object(),
            "{name}: {r}"
        );
        let data = r["structuredContent"].take();
        ensure!(
            serde_json::from_str::<Value>(text(&r["content"][0]["text"])?)? == data,
            "inconsistent {name} reply"
        );
        Ok(data)
    }

    pub(super) fn finish(self) -> Result<()> {
        self.io.finish()
    }
}

pub(super) fn draft(ws: &Workspace, [a, b, c]: [&str; 3]) -> Result<Value> {
    let mut s = Session::handshake(ws)?;
    let tools = s.inventory()?;
    ensure!(
        tools["daily_plan_draft"].is_object() && tools.get("daily_edit").is_none(),
        "default permissions"
    );
    for name in ["daily_plan_apply", "daily_plan_undo", "daily_plan_revise"] {
        s.denied(name, json!({}))?;
    }
    s.rejected(
        "daily_plan_draft",
        json!({"edits":[{"action":"clear_due","id":a}]}),
        json!({"outcome":"not_sent", "code":"invalid_arguments", "field":"edits", "row":1, "action":"fix_arguments"}),
    )?;
    ensure!(
        ws.cli(&["plan", "list", "--ids"])?.is_empty(),
        "invalid draft persisted"
    );
    let board = s.call("daily_workbench", json!({"date":DATE}))?;
    let pending = list(&board["pending"])?
        .iter()
        .find(|r| r["item"]["id"] == a)
        .context("pending work")?;
    let ready = ids(&board["ready"])?;
    ensure!(
        pending["yesterday"] == true
            && pending["unscheduled"] == true
            && ready.contains(&b)
            && !ready.contains(&c),
        "pending or ready listing"
    );
    let revision = &board["revisions"];
    let plan=s.call("daily_plan_draft",json!({"edits":[
        {"action":"move","id":a,"expected_revision":revision[a],"original":pending["previous"],"start":"2026-12-19 09:00","end":"10:00"},
        {"action":"schedule","id":b,"expected_revision":revision[b],"start":"2026-12-19 09:30","end":"10:30"},
        {"action":"due","id":c,"expected_revision":revision[c],"date":"2026-12-21"}
    ]}))?;
    ensure!(
        plan["status"] == "draft"
            && plan["source"] == "MCP"
            && ids(&plan["rows"])? == [a, b, c]
            && !list(&plan["conflicts"])?.is_empty(),
        "missing overlap in MCP draft"
    );
    let id = text(&plan["id"])?;
    let shown = s.call("daily_plan_show", json!({"id":id}))?;
    ensure!(
        text(&shown["proof"])? == text(&plan["proof"])?
            && ids(&s.call("daily_plan_list", json!({}))?["plans"])?.contains(&id),
        "MCP plan readback"
    );
    s.finish()?;
    Ok(plan)
}
