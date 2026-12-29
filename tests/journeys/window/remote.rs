//! A remote window has no copy of its server's SQLite directory. Keep a real
//! local service alive throughout to detect any accidental fallback on retry.
use super::*;
use mcbtodo_client::desk::{Desk, RemoteLogin};
use std::net::{SocketAddr, TcpListener};

fn certificates(ws: &Workspace) -> Result<()> {
    for issuer in [true, false] {
        let mut req = ws.command("/usr/bin/openssl");
        req.args([
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-sha256",
            "-days",
            "1",
            "-subj",
        ]);
        if issuer {
            req.args([
                "/CN=Test issuer",
                "-addext",
                "basicConstraints=critical,CA:TRUE",
                "-addext",
                "keyUsage=critical,keyCertSign,cRLSign",
                "-keyout",
                "issuer.key",
                "-out",
                "issuer.pem",
            ]);
        } else {
            req.args([
                "/CN=Test service",
                "-addext",
                "basicConstraints=critical,CA:FALSE",
                "-addext",
                "keyUsage=critical,digitalSignature",
                "-addext",
                "extendedKeyUsage=serverAuth",
                "-addext",
                "subjectAltName=IP:127.0.0.1",
                "-CA",
                "issuer.pem",
                "-CAkey",
                "issuer.key",
                "-keyout",
                "tls.key",
                "-out",
                "tls.crt",
            ]);
        }
        ensure!(
            req.output()?.status.success(),
            "cannot issue isolated TLS fixtures"
        );
    }
    fs::set_permissions(
        ws.paths.home_dir().join("tls.key"),
        fs::Permissions::from_mode(0o600),
    )?;
    Ok(())
}

fn serve(ws: &Workspace, address: SocketAddr) -> Result<Process> {
    let mut service = Process(
        ws.command("mcbtodo")
            .args([
                "serve",
                "--listen",
                &address.to_string(),
                "--tls-cert",
                "tls.crt",
                "--tls-key",
                "tls.key",
            ])
            .stdout(Stdio::null())
            .spawn()?,
    );
    poll("TLS provider", || {
        ensure!(service.0.try_wait()?.is_none(), "TLS provider exited");
        // A hard outage leaves the old Unix socket on disk. Only invoke the
        // local owner CLI after the replacement listener is accepting clients.
        Ok(
            std::os::unix::net::UnixStream::connect(ws.paths.socket_path()).is_ok()
                && ws.cli(&["whoami"]).is_ok(),
        )
    })?;
    Ok(service)
}

fn capture(win: &Window<'_>, name: &str) -> Result<()> {
    if let Some(dir) = std::env::var_os("MCB_REMOTE_CAPTURE") {
        thread::sleep(Duration::from_millis(350));
        ensure!(
            win.tool("/usr/bin/import")
                .args(["-window", &win.window])
                .arg(Path::new(&dir).join(name))
                .status()?
                .success()
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires the paired core, OpenSSL, Xvfb and xdotool"]
fn remote_desktop_stays_on_the_reviewed_service_across_outages() -> Result<()> {
    let scratch = private_dir()?;
    let dir = runtime_dir()?;
    let gui = desktop_binary()?;
    let server = Workspace::new(&dir, &scratch.path().join("issuer"))?;
    let device = Workspace::new(&dir, &scratch.path().join("device"))?;
    let address = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    server.cli(&["workspace", "init", "服务器"])?;
    certificates(&server)?;
    let mut service = serve(&server, address)?;
    let query = |args: &[&str]| -> Result<Value> { Ok(serde_json::from_str(&server.cli(args)?)?) };
    let member = query(&["user", "add", "学生"])?;
    let user = text(&member["id"])?;
    let course = query(&["workspace", "scope", "课程"])?;
    let scope = text(&course["created"][0])?;
    let item = server.cli(&["--scope", scope, "add", "撰写报告", "--ids"])?;
    let item = item.trim();
    server.cli(&["add", "隐藏项目"])?;
    let grant = query(&["--scope", scope, "grant", user, "--rights", "read,write"])?;
    let ticket = device.paths.home_dir().join("access.session");
    let path = ticket.to_str().context("fixture path")?;
    let session = query(&[
        "--scope",
        scope,
        "session",
        "open",
        user,
        "--out",
        path,
        "--connect",
        &address.to_string(),
        "--ca",
        "issuer.pem",
    ])?;
    let login = RemoteLogin::from_file(&ticket)?;
    let open = |credential: &RemoteLogin, target| {
        Desk::calendar_remote(
            &device.paths,
            credential,
            chrono_tz::UTC,
            Some(DATE.parse()?),
            target,
        )
    };
    let mut desk = open(&login, None)?;
    let (addr, root, epoch, home) = login.destination();
    ensure!(
        addr == address
            && desk.remote_address() == Some(addr)
            && desk.view.cursor.root == root
            && desk.view.cursor.epoch == epoch
            && desk.scope == home
            && home.to_string() == scope
            && desk.session_id() == login.session_id()
            && desk.user_id().to_string() == user
            && desk.can_write_work()
            && !desk.is_owner(),
        "desktop identity does not match issued scope"
    );
    let week = desk.my_week(DATE.parse()?)?;
    ensure!(
        week.scope == Some(home)
            && week.rows.len() == 1
            && week.rows[0].id.to_string() == item
            && week.rows[0].title == "撰写报告",
        "unrelated work in remote projection"
    );
    ensure!(open(&login, Some(root)).is_err());
    let other = Workspace::new(&dir, &scratch.path().join("other"))?;
    certificates(&other)?;
    let untrusted = device.paths.home_dir().join("different-issuer.session");
    server.cli(&[
        "--scope",
        scope,
        "session",
        "open",
        user,
        "--out",
        untrusted.to_str().context("ticket")?,
        "--connect",
        &address.to_string(),
        "--ca",
        other
            .paths
            .home_dir()
            .join("issuer.pem")
            .to_str()
            .context("test CA")?,
    ])?;
    ensure!(open(&RemoteLogin::from_file(&untrusted)?, None).is_err());
    let local_ticket = device.paths.home_dir().join("ordinary.session");
    server.cli(&[
        "--scope",
        scope,
        "session",
        "open",
        user,
        "--out",
        local_ticket.to_str().context("local ticket")?,
    ])?;
    ensure!(RemoteLogin::from_file(&local_ticket).is_err());
    let peer = device.authenticated(ticket.clone());
    ensure!(peer.cli(&["next", "--ids"])?.trim() == item);
    let rejected = |ws: &Workspace, args: &[&str]| -> Result<()> {
        let mut process = Process(
            ws.command(gui.to_str().context("binary")?)
                .args(args)
                .stderr(Stdio::piped())
                .spawn()?,
        );
        poll("reject mixed credentials or local selection", || {
            Ok(process.0.try_wait()?.is_some())
        })?;
        let mut error = String::new();
        std::io::Read::read_to_string(&mut process.0.stderr.take().context("stderr")?, &mut error)?;
        ensure!(
            process.0.wait()?.code() == Some(1)
                && !error.contains("secret")
                && error.contains("远程"),
            "invalid startup accepted or unexpected diagnostic"
        );
        Ok(())
    };
    rejected(&peer, &["--vault", "unrelated"])?;
    rejected(&peer, &["--remote", path])?;
    let picker = Window::launch(&device, &gui, &["--remote"])?;
    picker.title("连接远程工作区")?;
    capture(&picker, "remote-choose.png")?;
    picker.quit_with("ctrl+q")?;
    let wrong = Window::open(
        &device,
        &gui,
        &["--remote", path, "--scope", &root.to_string()],
    )?;
    wrong.title("远程连接失败")?;
    capture(&wrong, "remote-scope.png")?;
    wrong.quit_with("ctrl+q")?;
    // No default database or local daemon exists on the recipient device.
    let first = Window::launch(&peer, &gui, &[])?;
    first.title("远程 · 工作台")?;
    capture(&first, "remote-first.png")?;
    first.quit_with("ctrl+q")?;
    ensure!(!device.paths.socket_path().exists() && !device.paths.vault_root().exists());
    device.cli(&["workspace", "init", "无关本机库"])?;
    let _local = device.start()?;
    device.cli(&["add", "本机工作"])?;
    let local = device.cli(&["workspace", "head"])?;
    let win = Window::open(&device, &gui, &["--remote", path])?;
    win.title("远程 · 工作台")?;
    win.key("F8")?;
    capture(&win, "remote-items.png")?;
    // A second window must retain the exact route. Moving the original
    // credential cannot cause either window to read the new file in its place.
    win.xdo(&["key", "ctrl+shift+n"])?;
    let mut second = String::new();
    poll("second remote window", || {
        let ids = visible_windows(&win.display, win.client.0.id())?;
        if let Some(id) = ids.into_iter().find(|id| *id != win.window) {
            second = id;
            return Ok(true);
        }
        Ok(false)
    })?;
    win.window_title(&second, "远程 · 工作台", None)?;
    let press = |key: &str| win.xdo(&["windowfocus", &second, "key", "--delay", "30", key]);
    press("ctrl+l")?;
    win.window_title(&second, "远程 · 会话", None)?;
    win.xdo(&["type", "--delay", "25", "offline-draft"])?;
    press("ctrl+w")?;
    win.window_title(&second, "远程 · 会话 · 未保存输入", None)?;
    press("Escape")?;
    win.window_title(&second, "远程 · 会话", None)?;
    fs::rename(&ticket, ticket.with_extension("moved"))?;
    fs::rename(&local_ticket, &ticket)?;
    service.stop()?;
    ensure!(desk.reconnect().is_err());
    win.title("远程 · 工作台 · 连接中断")?;
    win.window_title(&second, "远程 · 会话 · 连接中断", None)?;
    ensure!(win.window_name(&win.window)?.trim() == "mcbtodo · 远程 · 工作台 · 连接中断");
    press("ctrl+w")?;
    win.window_title(&second, "远程 · 会话 · 未保存输入", None)?;
    ensure!(win.window_name(&second)?.trim() == "mcbtodo · 远程 · 会话 · 未保存输入");
    press("Escape")?;
    win.window_title(&second, "远程 · 会话 · 连接中断", None)?;
    capture(&win, "remote-offline.png")?;
    win.xdo(&["windowfocus", &win.window, "key", "F5"])?;
    ensure!(device.cli(&["workspace", "head"])? == local);
    let _restarted = serve(&server, address)?;
    poll("SDK reconnect to original service", || {
        Ok(desk.reconnect().is_ok())
    })?;
    ensure!(desk.remote_address() == Some(address) && desk.session_id() == login.session_id());
    win.xdo(&["key", "F5"])?;
    win.title("远程 · 工作台")?;
    win.window_title(&second, "远程 · 会话", None)?;
    press("ctrl+w")?;
    win.window_title(&second, "远程 · 会话 · 未保存输入", None)?;
    press("ctrl+d")?;
    poll("only original remote remains", || {
        Ok(visible_windows(&win.display, win.client.0.id())?.len() == 1)
    })?;
    win.xdo(&["windowfocus", &win.window])?;
    win.key("x")?;
    win.key("Return")?;
    poll("only the server received a completion", || {
        Ok(query(&["show", item, "--json"])?["rows"][0]["item"]["status"] == "completed")
    })?;
    let audit = query(&["audit"])?;
    let receipt = list(&audit)?.last().context("missing remote receipt")?;
    ensure!(
        receipt["actor"]["user"] == user
            && receipt["actor"]["session"] == session["id"]
            && receipt["actor"]["scope"] == scope
            && receipt["actor"]["grant"] == grant["id"]
            && receipt["actor"]["input"] == "sdk"
            && receipt["completed"] == serde_json::json!([item]),
        "wrong attribution"
    );
    server.cli(&["revoke", text(&grant["id"])?])?;
    ensure!(desk.reconnect().is_err() && open(&login, None).is_err());
    win.title("远程 · 工作台 · 无访问权限")?;
    ensure!(win.window_name(&win.window)?.trim() == "mcbtodo · 远程 · 工作台 · 无访问权限");
    capture(&win, "remote-revoked.png")?;
    win.quit_with("ctrl+q")?;
    ensure!(device.cli(&["workspace", "head"])? == local);
    println!(
        "PASS remote chooser, wrong CA and scope, TLS-only launch, no local root, two remote windows, outage, masked unsent draft, replaced credential, reconnect, scoped completion, revocation and unchanged local head"
    );
    Ok(())
}

#[cfg(feature = "team")]
#[test]
#[ignore = "requires OpenSSL, mcbtodo, Xvfb and bubblewrap; local echo only"]
fn remote_desktop_hands_only_its_reviewed_workspace_to_the_worker() -> Result<()> {
    use mcbtodo_client::desk::{Assignment, Performer};
    let scratch = private_dir()?;
    let dir = runtime_dir()?;
    let server = Workspace::new(&dir, &scratch.path().join("provider"))?;
    let device = Workspace::new(&dir, &scratch.path().join("recipient"))?;
    let address = TcpListener::bind("127.0.0.1:0")?.local_addr()?;
    server.cli(&["workspace", "init", "远程派发"])?;
    certificates(&server)?;
    let _service = serve(&server, address)?;
    let query = |args: &[&str]| -> Result<Value> { Ok(serde_json::from_str(&server.cli(args)?)?) };
    let member = query(&["user", "add", "操作员"])?;
    let user = text(&member["id"])?;
    let course = query(&["workspace", "scope", "演练"])?;
    let scope = text(&course["created"][0])?;
    let item = server.cli(&["--scope", scope, "add", "远程执行", "--ids"])?;
    let item = item.trim();
    server.cli(&["--scope", scope, "grant", user, "--rights", "read,write"])?;
    let ticket = device.paths.home_dir().join("assignment.session");
    let path = ticket.to_str().context("fixture path")?;
    let session = query(&[
        "--scope",
        scope,
        "session",
        "open",
        user,
        "--out",
        path,
        "--connect",
        &address.to_string(),
        "--ca",
        "issuer.pem",
    ])?;
    let config = device
        .paths
        .config_path()
        .with_file_name("shell-agents.toml");
    let directory = config.parent().context("config directory")?;
    fs::create_dir_all(directory)?;
    fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
    // The worker's isolated adapter can return only its own input. It has
    // no access to the service login or this device's private state.
    let fixture = directory.join("echo");
    fs::write(
        &fixture,
        r#"#!/usr/bin/sh
set -eu
[ -z "${MCB_SESSION-}" ]
exec /usr/bin/cat
"#,
    )?;
    fs::set_permissions(&fixture, fs::Permissions::from_mode(0o700))?;
    fs::write(
        config,
        format!(
            "[agents.fixture]\nprogram={}\nprotocol='text'\n",
            serde_json::json!(fixture)
        ),
    )?;

    // A management ticket may edit the assignment but cannot be delegated
    // to a member worker. Exercise the actual button at the root scope.
    let owner = query(&["whoami"])?;
    let admin = device.paths.home_dir().join("supervision.session");
    let admin_path = admin.to_str().context("management fixture")?;
    server.cli(&[
        "session",
        "open",
        text(&owner["user"]["id"])?,
        "--management",
        "--out",
        admin_path,
        "--connect",
        &address.to_string(),
        "--ca",
        "issuer.pem",
    ])?;
    let root_item = server.cli(&["add", "根范围工作", "--ids"])?;
    let mut management = Desk::calendar_remote(
        &device.paths,
        &RemoteLogin::from_file(&admin)?,
        chrono_tz::UTC,
        Some(DATE.parse()?),
        None,
    )?;
    ensure!(management.is_owner() && management.session_id().is_some());
    management.assign_work(
        root_item.trim().parse()?,
        Assignment {
            executor: Some(Performer::Agent("fixture".into())),
            ..Default::default()
        },
    )?;
    let unchanged = server.cli(&["workspace", "head"])?;
    let reviewed = management.prepare_background(root_item.trim().parse()?)?;
    let refusal = management
        .verify_background_login()
        .expect_err("management ticket");
    let direct = management
        .start_background(&[reviewed])
        .expect_err("direct SDK dispatch");
    ensure!(
        refusal.to_string() == direct.to_string()
            && direct.to_string().contains("管理会话")
            && server.cli(&["workspace", "head"])? == unchanged,
        "SDK recorded a start before checking worker eligibility"
    );
    let supervisor = Window::open(
        &device,
        &desktop_binary()?,
        &["--remote", admin_path, "--timezone", "UTC"],
    )?;
    supervisor.title("远程 · 工作台")?;
    supervisor.viewport("1360", "860")?;
    supervisor.key("F8")?;
    supervisor.click("600", "110")?;
    supervisor.key("F4")?;
    supervisor.click("1176", "285")?;
    capture(&supervisor, "remote-management.png")?;
    supervisor.click("1125", "416")?;
    capture(&supervisor, "remote-blocked.png")?;
    supervisor.title("远程 · 工作台 · 需处理")?;
    supervisor.quit_with("ctrl+q")?;
    ensure!(server.cli(&["workspace", "head"])? == unchanged);

    let login = RemoteLogin::from_file(&ticket)?;
    let mut desk = Desk::calendar_remote(
        &device.paths,
        &login,
        chrono_tz::UTC,
        Some(DATE.parse()?),
        None,
    )?;
    desk.assign_work(
        item.parse()?,
        Assignment {
            executor: Some(Performer::Agent("fixture".into())),
            ..Default::default()
        },
    )?;
    desk.verify_background_login()?;
    let job = desk.prepare_background(item.parse()?)?;
    let before = server.cli(&["workspace", "head"])?;
    let moved = ticket.with_extension("moved");
    fs::rename(&ticket, &moved)?;
    ensure!(desk.start_background(&[job]).is_err());
    ensure!(server.cli(&["workspace", "head"])? == before);
    fs::rename(&moved, &ticket)?;
    let win = Window::open(
        &device,
        &desktop_binary()?,
        &["--remote", path, "--timezone", "UTC"],
    )?;
    win.title("远程 · 工作台")?;
    win.viewport("1360", "860")?;
    win.key("F8")?;
    win.click("600", "110")?;
    win.key("F4")?;
    win.click("1176", "285")?;
    capture(&win, "remote-assigned.png")?;
    win.click("1125", "416")?;
    capture(&win, "remote-worker.png")?;
    let dispatch = Instant::now();
    win.click("912", "646")?;
    let result = || -> Result<Value> {
        Ok(query(&["show", item, "--json"])?["rows"][0]["item"]["execution"]["runs"].take())
    };
    let mut phase = "not started";
    poll("remote worker publishes its own result", || {
        let runs = result()?;
        let count = list(&runs)?.len();
        ensure!(count <= 1, "unexpected remote run count: {count}");
        if count == 0 {
            return Ok(false);
        }
        phase = match runs[0]["status"].as_str() {
            Some("pending_review") => "pending_review",
            Some("running") => "running",
            Some("failed") => "failed",
            Some("stopped") => "stopped",
            _ => anyhow::bail!("unexpected remote run status"),
        };
        ensure!(
            matches!(phase, "running" | "pending_review"),
            "remote run terminated before review"
        );
        Ok(phase == "pending_review")
    })
    .with_context(|| {
        format!(
            "remote worker after {:?}, last observation: {phase}",
            dispatch.elapsed()
        )
    })?;
    eprintln!("remote worker published after {:?}", dispatch.elapsed());
    let audit = query(&["audit"])?;
    let actor = &list(&audit)?.last().context("publication receipt")?["actor"];
    ensure!(actor["session"] == session["id"] && actor["scope"] == scope && actor["user"] == user);
    ensure!(result()?[0]["started_by"] == user);
    ensure!(text(&result()?[0]["result"])?.contains("远程执行"));
    ensure!(!device.paths.socket_path().exists() && !device.paths.vault_root().exists());
    win.quit_with("ctrl+q")?;
    println!(
        "PASS SDK and GUI refuse management ticket, stale credential blocks dispatch, GUI review, independent worker, one published result and remote session attribution"
    );
    Ok(())
}
