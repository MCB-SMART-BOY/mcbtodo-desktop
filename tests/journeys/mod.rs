//! Black-box checks use only the explicitly selected binaries and disposable homes.
//! Output expectations are independent of the application and its serializers.
mod mcp;
mod native;
mod plan_recovery;
mod shell;
pub(super) mod window;

use std::{
    fs,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use mcbtodo_client::host::WorkspacePaths;
use serde_json::Value;

use super::{
    Process, desktop_binary, isolated, poll_for, private_dir, private_display, runtime_dir,
};

const DATE: &str = "2026-12-19";

#[derive(Clone)]
struct Workspace {
    bin: PathBuf,
    paths: WorkspacePaths,
    session: Option<PathBuf>,
}

impl Workspace {
    fn new(bin: &Path, home: &Path) -> Result<Self> {
        fs::create_dir_all(home)?;
        Ok(Self {
            bin: bin.canonicalize()?,
            paths: WorkspacePaths::from_home(home.canonicalize()?),
            session: None,
        })
    }

    fn authenticated(&self, path: PathBuf) -> Self {
        Self {
            session: Some(path),
            ..self.clone()
        }
    }

    fn command(&self, program: &str) -> Command {
        let mut command = isolated(self.paths.home_dir(), self.bin.join(program));
        if let Some(path) = &self.session {
            command.env("MCB_SESSION", path);
        }
        command
    }

    fn cli(&self, args: &[&str]) -> Result<String> {
        self.input(args, None)
    }

    fn input(&self, args: &[&str], data: Option<&str>) -> Result<String> {
        let mut cmd = self.command("mcbtodo");
        cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
        if data.is_some() {
            cmd.stdin(Stdio::piped());
        }
        let mut process = cmd
            .spawn()
            .with_context(|| format!("starting mcbtodo {args:?}"))?;
        // Only small, bounded fixture inputs are used here.
        let written = if let Some(data) = data {
            process
                .stdin
                .take()
                .context("mcbtodo stdin")?
                .write_all(data.as_bytes())
        } else {
            Ok(())
        };
        let result = process.wait_with_output()?;
        ensure!(
            result.status.success(),
            "mcbtodo {args:?} exited with {}: {}",
            result.status,
            String::from_utf8_lossy(&result.stderr)
        );
        written?;
        Ok(String::from_utf8(result.stdout)?)
    }

    fn json(&self, args: &[&str]) -> Result<Value> {
        let mut argv = args.to_vec();
        argv.push("--json");
        serde_json::from_str(&self.cli(&argv)?).with_context(|| format!("mcbtodo {argv:?} JSON"))
    }

    fn show(&self, id: &str) -> Result<Value> {
        let mut page = self.json(&["show", id])?;
        ensure!(
            page["schema"] == "mcb.daily/v1" && page["data"]["item"]["id"] == id,
            "wrong item for {id}"
        );
        text(&page["data"]["revision"])?;
        Ok(page["data"].take())
    }

    fn start(&self) -> Result<Process> {
        let mut command = self.command("mcbtodo");
        command.arg("serve");
        let mut service = Process(command.stdout(Stdio::null()).spawn()?);
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Some(status) = service.0.try_wait()? {
                bail!("{command:?} exited during startup ({status})");
            }
            // Wait for a real query to succeed, not just for a socket on disk.
            if self.paths.socket_path().exists() {
                match self.cli(&["next", "--ids"]) {
                    Ok(_) => return Ok(service),
                    Err(error) if Instant::now() >= deadline => return Err(error),
                    Err(_) => {}
                }
            }
            ensure!(
                Instant::now() < deadline,
                "timed out waiting for daily service"
            );
            thread::sleep(Duration::from_millis(15));
        }
    }

    fn unit(&self, id: &str) -> Result<PathBuf> {
        for entry in fs::read_dir(self.paths.vault_root().join("projects"))? {
            let file = entry?.path().join("units").join(format!("{id}.md"));
            if file.is_file() {
                return Ok(file);
            }
        }
        bail!("missing work unit {id}")
    }
}

fn text(value: &Value) -> Result<&str> {
    value
        .as_str()
        .filter(|s| !s.is_empty())
        .with_context(|| format!("expected non-empty string, got {value}"))
}

fn list(value: &Value) -> Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .with_context(|| format!("expected array, got {value}"))
}

fn ids(value: &Value) -> Result<Vec<&str>> {
    list(value)?.iter().map(|v| text(&v["id"])).collect()
}

impl Workspace {
    fn init_ui(&self) -> Result<Process> {
        self.cli(&["init"])?;
        let previous = self.paths.read_app_config_snapshot()?;
        let mut config = self.paths.load_config()?;
        config.timezone = "Asia/Shanghai".parse()?;
        self.paths.save_config(&previous, config)?;
        self.start()
    }
}

/// A draft with three MCP proposals and overlapping time blocks.
struct Board {
    report: String,
    check: String,
    send: String,
    plan: String,
}

impl Board {
    fn seed(ws: &Workspace) -> Result<Self> {
        let report = ws.cli(&["add", "整理报告", "--ids"])?.trim().to_owned();
        let check = ws.cli(&["add", "校对数据", "--ids"])?.trim().to_owned();
        let send = ws
            .cli(&["add", "发送报告", "--after", &report, "--ids"])?
            .trim()
            .to_owned();
        ws.cli(&["schedule", &report, "2026-12-18T13:00", "14:00"])?;
        ws.cli(&["due", &report, "2026-12-18"])?;
        let plan = mcp::draft(ws, [&report, &check, &send])?;
        Ok(Self {
            report,
            check,
            send,
            plan: text(&plan["id"])?.to_owned(),
        })
    }

    fn check(&self, ws: &Workspace, status: &str) -> Result<bool> {
        let plan = ws.json(&["plan", "show", &self.plan])?;
        if plan["status"] != status {
            return Ok(false);
        }
        let report = ws.show(&self.report)?;
        let check = ws.show(&self.check)?;
        let sent = ws.show(&self.send)?;
        let published = status == "applied";
        ensure!(
            list(&report["blocks"])?.len() == 1
                && report["item"]["deadline"]["value"] == "2026-12-18"
                && text(&report["blocks"][0]["when"]["start"])?.starts_with(if published {
                    "2026-12-19T10:30"
                } else {
                    "2026-12-18T13:00"
                })
                && list(&check["blocks"])?.len() == usize::from(published)
                && sent["item"].get("deadline") == Some(&Value::Null),
            "inconsistent {status} state"
        );
        Ok(true)
    }
}

fn poll(label: &str, predicate: impl FnMut() -> Result<bool>) -> Result<()> {
    poll_for(label, Duration::from_secs(5), predicate)
}

// A local SDK build can outlive its disposable source tree. Carry the exact
// fixture source in the test binary and compile it inside the private test home.
fn build_fixture(source: &str, destination: &Path) -> Result<()> {
    let home = private_dir()?;
    let input = home.path().join("fixture.rs");
    fs::write(&input, source)?;
    ensure!(
        Command::new(std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into()))
            .arg("--edition=2024")
            .arg(input)
            .arg("-o")
            .arg(destination)
            .status()?
            .success(),
        "building test fixture at {destination:?}"
    );
    Ok(())
}
