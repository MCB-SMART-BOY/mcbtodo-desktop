//! A one-shot local Shell adapter captures exactly what the GUI submitted.
use super::*;
use serde_json::json;

const ITEM: &str = "校对报告";
const REVISED: &str = "校对月报";

fn configure(ws: &Workspace) -> Result<()> {
    let path = ws.paths.config_path().with_file_name("shell-agents.toml");
    let dir = path.parent().context("missing config directory")?;
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;

    let program = dir.join("writer");
    build_fixture(include_str!("fixtures/writer.rs"), &program)?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;
    fs::write(
        path,
        format!(
            "[agents.writer]\nprogram = {}\ntimeout_ms = 10000\n",
            json!(program)
        ),
    )?;
    Ok(())
}

fn cli(ws: &Workspace, args: &[&str]) -> Result<Value> {
    serde_json::from_str(&ws.cli(args)?).with_context(|| format!("mcbtodo {args:?} JSON"))
}

pub(super) fn account(ws: &Workspace, scope: &str, name: &str) -> Result<(Workspace, Value)> {
    let user = cli(ws, &["user", "add", name])?;
    let path = ws.paths.home_dir().join(name);
    let opened = cli(
        ws,
        &[
            "--scope",
            scope,
            "session",
            "open",
            text(&user["id"])?,
            "--out",
            path.to_str().context("session path")?,
        ],
    )?;
    ensure!(
        fs::metadata(&path)?.permissions().mode() & 0o777 == 0o600
            && opened.get("secret").is_none()
            && opened.get("verifier").is_none(),
        "session disclosure"
    );
    let ws = ws.authenticated(path);
    let info = cli(&ws, &["whoami"])?;
    ensure!(
        info["user"] == user
            && user["owner"] == false
            && info["scope"] == scope
            && text(&info["session"])? == opened["id"]
            && list(&info["rights"])?.is_empty(),
        "opening a session must bind one user and scope without granting access"
    );
    Ok((ws, info))
}

// Open a restricted account in the desktop. Inspect the
// decision from the owner process so UI status alone cannot pass the test.
pub(super) fn interactive(
    ws: &Workspace,
    drive: impl FnOnce(&Workspace) -> Result<()>,
) -> Result<()> {
    ws.cli(&["workspace", "init", "Shell"])?;
    let _daemon = ws.start()?;
    let root = cli(ws, &["whoami"])?;
    let scope = text(&root["scope"])?;
    ws.cli(&["add", ITEM])?;
    configure(ws)?;
    let (peer, identity) = account(ws, scope, "peer")?;
    let uid = text(&identity["user"]["id"])?;
    let grant = cli(ws, &["grant", uid, "--rights", "read,draft"])?;
    drive(&peer)?;
    let input: Value = serde_json::from_slice(&fs::read(
        ws.paths.config_path().with_file_name("focus.json"),
    )?)?;
    ensure!(
        input
            == json!({"prompt":"rewrite","date":DATE,"timezone":"UTC",
                       "focus":{"title":ITEM,"due":null,"block":null,"ready":true}}),
        "unexpected focus: {input}"
    );
    let log = cli(ws, &["audit"])?;
    let last = list(&log)?.last().context("missing draft")?;
    ensure!(
        last["actor"]["user"] == uid
            && last["actor"]["session"] == identity["session"]
            && last["actor"]["grant"] == grant["id"]
            && last["actor"]["input"] == "agent:writer",
        "wrong User or input in UI draft"
    );
    let id = text(&last["effect"]["plan"]["id"])?;
    let p = ws.json(&["plan", "show", id])?;
    ensure!(
        p["status"] == "draft"
            && p["rows"][0]["after"] == REVISED
            && ws.json(&["show", ITEM])?["rows"][0]["item"]["title"] == ITEM
    );
    Ok(())
}
