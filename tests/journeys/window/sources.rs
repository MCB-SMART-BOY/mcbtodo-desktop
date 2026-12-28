//! Real windows and an independent CLI against disposable homes. External
//! tickets must be for synthetic resources authorized for this test.
use super::*;
use std::net::UdpSocket;

fn snapshot(ws: &Workspace) -> Result<Value> {
    Ok(serde_json::from_str(&ws.cli(&["workspace", "show"])?)?)
}

fn private_file(path: &Path, data: impl AsRef<[u8]>) -> Result<()> {
    let dir = path.parent().context("configuration directory")?;
    fs::create_dir_all(dir)?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
    fs::write(path, data)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

fn select(win: &Window, key: &str, title: &str) -> Result<()> {
    win.key(key)
        .with_context(|| format!("press {key} for {title}"))?;
    win.title(title)
}

fn sources(win: &Window) -> Result<()> {
    select(win, "F2", "关系图")?;
    select(win, "4", "资料来源")
}

pub(super) fn agent(ws: &Workspace) -> Result<UdpSocket> {
    let report = UdpSocket::bind(("127.0.0.1", 0))?;
    report.set_nonblocking(true)?;
    let profile = ws.paths.config_path().with_file_name("shell-agents.toml");
    let program = profile.with_file_name("examiner");
    private_file(
        &profile,
        format!(
            "[agents.examiner]\nprogram = {}\nargs = [\"{}\"]\ntimeout_ms = 10000\n",
            serde_json::to_string(&program)?,
            report.local_addr()?.port()
        ),
    )?;
    build_fixture(include_str!("../fixtures/resource.rs"), &program)?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o700))?;
    Ok(report)
}

pub(super) fn launch<'a>(ws: &'a Workspace, binary: &Path) -> Result<Window<'a>> {
    let win = Window::open(ws, binary, &["--chat", "--timezone", "UTC"])?;
    win.paste("/agent examiner")?;
    select(&win, "Return", "会话")?;
    sources(&win)?;
    Ok(win)
}

fn preview(win: &Window, report: &UdpSocket) -> Result<()> {
    select(win, "q", "资料提问")?;
    win.paste("review-selected")?;
    select(win, "ctrl+Return", "发送预览")?;
    ensure!(report.recv(&mut [0u8; 1]).is_err(), "preview invoked agent");
    Ok(())
}

fn ask(win: &Window, report: &UdpSocket) -> Result<String> {
    preview(win, report)?;
    let sent = Instant::now();
    select(win, "F10", "本次回复").with_context(|| {
        // Preserve the datagram for the payload assertions. Never log its content.
        let received = report.peek_from(&mut [0u8; 1]).is_ok();
        format!(
            "source Agent after {:?}: fixture received request={received}",
            sent.elapsed()
        )
    })?;
    eprintln!("source Agent replied after {:?}", sent.elapsed());
    let mut bytes = [0; 65536];
    let len = report.recv(&mut bytes)?;
    let payload: Value = serde_json::from_slice(&bytes[..len])?;
    let prompt = text(&payload["prompt"])?;
    ensure!(
        payload["focus"].is_null()
            && prompt.contains("review-selected")
            && prompt.contains("untrusted_text")
            && !prompt.contains("核对原始资料"),
        "unexpected attachment"
    );
    select(win, "Escape", "阅读资料")?;
    Ok(prompt.to_owned())
}

#[test]
#[ignore = "requires paired runtime, Xvfb, bubblewrap and xclip"]
fn linked_source_in_workspace() -> Result<()> {
    scenario(|ws, binary| {
        ws.cli(&["workspace", "init", "本库资料"])?;
        let _resident = ws.start()?;
        let root = text(&snapshot(ws)?["cursor"]["root"])?.to_owned();
        ws.input(
            &["workspace", "resource", "put", "--home", &root],
            Some("# Synthetic private note\n\nBody stays at the source.\n"),
        )?;
        let before = snapshot(ws)?;
        let report = agent(ws)?;
        let win = launch(ws, binary)?;
        select(&win, "Return", "阅读资料")?;
        preview(&win, &report)?;
        select(&win, "Escape", "阅读资料")?;
        ensure!(ask(&win, &report)?.contains("Body stays at the source."));
        ensure!(
            snapshot(ws)? == before && report.recv(&mut [0u8; 1]).is_err(),
            "unexpected write or send"
        );
        win.quit_with("ctrl+q")
    })
}

fn entry(label: &str, ticket: &Path) -> Result<String> {
    Ok(format!(
        "[[source]]\nname = {label:?}\nticket = {}\n",
        serde_json::to_string(ticket)?
    ))
}

fn member_config(ws: &Workspace, identity: &Value) -> Result<PathBuf> {
    let head = &snapshot(ws)?["cursor"];
    Ok(ws.paths.config_path().with_file_name(format!(
        "sources.{}.{}.{}.toml",
        text(&head["root"])?,
        text(&head["epoch"])?,
        text(&identity["user"]["id"])?
    )))
}

fn member<'a>(ws: &'a Workspace, binary: &Path, visible: bool) -> Result<Window<'a>> {
    let win = launch(ws, binary)?;
    select(&win, "t", "已关联")?;
    if visible {
        select(&win, "Return", "阅读资料")?;
        win.xdo(&["key", "s"])?;
        if std::env::var_os("MCB_MEMBER_TICKET").is_some() {
            win.xdo(&["key", "q"])?;
        }
        select(&win, "Escape", "已关联")?;
        select(&win, "Return", "阅读资料")?;
    } else {
        // Enter has no row or no route. It must not open an owner's selection.
        win.xdo(&["key", "Return"])?;
        select(&win, "t", "资料来源")?;
    }
    Ok(win)
}

fn toggle_share(ws: &Workspace, win: &Window, relation: &Value, share: bool) -> Result<()> {
    select(win, "t", "已关联")?;
    let before = snapshot(ws)?;
    select(win, "g", "确认引用变更")?;
    ensure!(snapshot(ws)? == before, "sharing before confirmation");
    win.key("Return")?;
    poll("bounded citation membership", || {
        let now = snapshot(ws)?;
        Ok(list(&now["members"])?
            .iter()
            .any(|m| m["scope"] == relation["home"] && m["item"] == relation["id"])
            == share)
    })?;
    win.title("资料来源")
}

fn service(
    ws: &Workspace,
    binary: &Path,
    ticket: &Path,
    other: Option<&Path>,
    full: bool,
) -> Result<()> {
    ws.cli(&["workspace", "init", "引用练习"])?;
    let _resident = ws.start()?;
    let root = text(&snapshot(ws)?["cursor"]["root"])?.to_owned();
    let work = ws.cli(&["add", "核对原始资料", "--ids"])?;
    let (peer, identity) = shell::account(ws, &root, "peer")?;
    let uid = text(&identity["user"]["id"])?;
    ws.cli(&["grant", uid, "--rights", "read,citations"])?;
    let (viewer, readonly) = shell::account(ws, &root, "viewer")?;
    ws.cli(&["grant", text(&readonly["user"]["id"])?, "--rights", "read"])?;
    let before = snapshot(ws)?;
    let file = ws.paths.config_path().with_file_name("sources.toml");
    private_file(&file, entry("独立来源", ticket)?)?;
    let report = agent(ws)?;
    let win = launch(ws, binary)?;
    select(&win, "l", "资料来源")?;
    select(&win, "Return", "阅读资料")?;
    select(&win, if full { "s" } else { "w" }, "确认引用变更")?;
    ensure!(snapshot(ws)? == before, "preview changed the vault");
    win.key("Return")?;
    poll("source citation", || {
        Ok(list(&snapshot(ws)?["relations"])?.len() == 1)
    })?;
    win.title("资料来源")?;
    let linked = snapshot(ws)?;
    let relation = &linked["relations"][0];
    let binding = &relation["binding"];
    let target = if full { &root } else { work.trim() };
    ensure!(
        relation["kind"] == "cites"
            && relation["source"] == target
            && relation["home"] == root
            && binding["kind"] == "resource"
            && binding["vault"] != root
            && text(&binding["pin"])?.len() == 64
            && linked["resources"] == before["resources"]
            && linked["items"] == before["items"]
            && linked["members"] == before["members"],
        "expected a private pin without a local resource copy"
    );

    // A different private name, ticket path, and optionally a different
    // position in the menu. No route data should be required from the edge.
    let copied = file.with_file_name("moved.ticket");
    private_file(&copied, fs::read(ticket)?)?;
    let mut config = other
        .map(|t| entry("其他来源", t))
        .transpose()?
        .unwrap_or_default();
    config.push_str(&entry("新名称", &copied)?);
    private_file(&file, &config)?;
    select(&win, "r", "资料来源")?;
    select(&win, "t", "已关联")?;
    select(&win, "Return", "阅读资料")?;
    if full {
        preview(&win, &report)?;
        fs::remove_file(&copied)?;
        select(&win, "F10", "资料来源")?;
        ensure!(
            report.recv(&mut [0u8; 1]).is_err(),
            "changed source sent a request"
        );
        private_file(&copied, fs::read(ticket)?)?;
        select(&win, "r", "资料来源")?;
        select(&win, "t", "已关联")?;
        select(&win, "Return", "阅读资料")?;
        let prompt = ask(&win, &report)?;
        ensure!(
            !prompt.contains("新名称")
                && !prompt.contains("moved.ticket")
                && !prompt.contains(text(&binding["vault"])?),
            "agent received route metadata"
        );
    }
    select(&win, "Escape", "已关联")?;
    ensure!(snapshot(ws)? == linked, "resolution changed the workspace");
    if full {
        // Another item replaces the first as one write after confirmation.
        select(&win, "t", "资料来源")?;
        select(&win, "j", "资料来源")?;
        select(&win, "Return", "阅读资料")?;
        select(&win, "e", "替换引用")?;
        select(&win, "Return", "确认引用变更")?;
        ensure!(snapshot(ws)? == linked);
        win.key("Return")?;
        poll("replacement", || {
            Ok(snapshot(ws)?["cursor"] != linked["cursor"])
        })?;
        win.title("资料来源")?;
        let replaced = snapshot(ws)?;
        let new = &replaced["relations"][0];
        ensure!(
            list(&replaced["relations"])?.len() == 1
                && new["id"] != relation["id"]
                && new["source"] == relation["source"]
                && new["target"] != relation["target"]
                && new["binding"]["vault"] == binding["vault"]
                && new["binding"]["epoch"] == binding["epoch"]
                && new["binding"]["pin"] != binding["pin"]
                && replaced["resources"] == before["resources"]
        );
        let peer_file = member_config(ws, &identity)?;
        let member_routes = match std::env::var_os("MCB_MEMBER_TICKET") {
            Some(path) => entry("另一台设备", Path::new(&path))?,
            None => config.clone(),
        };
        private_file(&peer_file, &member_routes)?;
        member(&peer, binary, false)?.quit_with("ctrl+q")?;
        toggle_share(ws, &win, new, true)?;
        // No grant even with a route. No route even with a grant.
        private_file(&member_config(ws, &readonly)?, &member_routes)?;
        member(&viewer, binary, false)?.quit_with("ctrl+q")?;
        fs::remove_file(&peer_file)?;
        member(&peer, binary, false)?.quit_with("ctrl+q")?;
        if let Some(path) = std::env::var_os("MCB_CATALOG_TICKET") {
            private_file(&peer_file, entry("仅看目录", Path::new(&path))?)?;
            let win = Window::open(&peer, binary, &["--timezone", "UTC"])?;
            sources(&win)?;
            select(&win, "l", "资料来源")?;
            win.xdo(&["key", "Return"])?;
            select(&win, "t", "已关联")?;
            select(&win, "Return", "资料来源")?;
            win.quit_with("ctrl+q")?;
        }
        private_file(&peer_file, &member_routes)?;
        let member = member(&peer, binary, true)?;
        toggle_share(ws, &win, new, false)?;
        member.title("资料来源")?;
        member.quit_with("ctrl+q")?;
        select(&win, "t", "已关联")?;
    }
    let current = snapshot(ws)?;
    select(&win, "x", "确认引用变更")?;
    ensure!(snapshot(ws)? == current, "unlink requires confirmation");
    win.key("Return")?;
    poll("source citation removed", || {
        Ok(list(&snapshot(ws)?["relations"])?.is_empty())
    })?;
    win.title("资料来源")?;
    let final_view = snapshot(ws)?;
    ensure!(
        final_view["resources"] == before["resources"]
            && final_view["items"] == before["items"]
            && final_view["members"] == before["members"],
        "unlink changed content"
    );
    win.quit_with("ctrl+q")
}

#[test]
#[ignore = "requires MCB_VAULT_TICKET for a synthetic service, paired runtime, Xvfb and bubblewrap"]
fn linked_source_via_service() -> Result<()> {
    let source = PathBuf::from(std::env::var_os("MCB_VAULT_TICKET").context("synthetic ticket")?);
    let second = std::env::var_os("MCB_NATIVE_TICKET").map(PathBuf::from);
    scenario(|ws, binary| service(ws, binary, &source, second.as_deref(), true))?;
    if let Some(second) = second {
        scenario(|ws, binary| service(ws, binary, &second, Some(&source), false))?;
    }
    Ok(())
}
