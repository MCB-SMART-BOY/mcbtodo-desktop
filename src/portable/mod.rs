//! The portable core runs Markdown operations in a foreground process. The
//! desktop passes an explicit directory and leaves all storage to that core.
pub mod ui;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Output},
};

use anyhow::{Context, Result, bail, ensure};
use chrono::{DateTime, FixedOffset, NaiveDate};
use chrono_tz::Tz;
use mcbtodo_client::CORE_VERSION;
use serde::Deserialize;

#[derive(Clone, Copy, Debug, Eq, PartialEq, clap::ValueEnum)]
pub enum View {
    Agenda,
    Outline,
    Doctor,
}

#[derive(Clone, Debug)]
pub struct Task {
    pub id: String,
    pub revision: String,
    pub title: String,
    pub completed: bool,
}

fn bundle_parent(bin: &Path) -> Option<&Path> {
    let contents = bin.parent()?;
    let app = contents.parent()?;
    if bin.ends_with("MacOS") && contents.ends_with("Contents") && app.extension()? == "app" {
        app.parent()
    } else {
        None
    }
}

fn core_path(root: &Path) -> Result<PathBuf> {
    let name = format!("mcbtodo{}", env::consts::EXE_SUFFIX);
    if let Some(dir) = env::var_os("MCB_RUNTIME_DIR") {
        let dir = PathBuf::from(dir);
        ensure!(
            dir.is_absolute(),
            "MCB_RUNTIME_DIR 必须是核心程序所在目录的绝对路径"
        );
        let core = dir.join(name);
        ensure!(core.is_file(), "未找到核心程序 {}", core.display());
        return Ok(core);
    }
    let exe = env::current_exe()?;
    let bin = exe.parent().context("无法确定桌面程序所在目录")?;
    for dir in [Some(bin), bundle_parent(bin)].into_iter().flatten() {
        let path = dir.join(&name);
        if path.is_file() {
            return Ok(path);
        }
    }
    // Don't let an empty or relative PATH component select a program in the
    // caller's working directory. Never search inside the selected Vault.
    let cwd = env::current_dir()?.canonicalize()?;
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path).filter(|dir| dir.is_absolute()) {
            let candidate = dir.join(&name);
            if candidate.is_file()
                && candidate
                    .canonicalize()
                    .is_ok_and(|p| p.parent() != Some(&cwd) && !p.starts_with(root))
            {
                return Ok(candidate);
            }
        }
    }
    bail!("请下载 mcbtodo {CORE_VERSION}，将 {name} 放在桌面程序旁，或设置 MCB_RUNTIME_DIR。")
}

fn markdown_root(vault: &Path) -> Result<PathBuf> {
    ensure!(vault.is_dir(), "请选择已有的 Markdown 工作区目录");
    let root = vault.canonicalize()?;
    ensure!(
        !root
            .ancestors()
            .any(|p| p.ends_with(".mcb") || p.ends_with(".mcb-init")),
        "请勿将 SQLite 工作区的内部目录作为 Markdown 工作区"
    );
    // Even a damaged marker or a dangling link reserves the directory for the
    // SQLite reader. Do not follow it or try to create a new workspace.
    for marker in [".mcb-init", ".mcb", "mcbtodo-workspace.json"] {
        match fs::symlink_metadata(root.join(marker)) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).context("无法检查工作区类型"),
            Ok(_) => {
                bail!("这是 SQLite 工作区、未完成的初始化目录或备份。请选择 Markdown 工作区。")
            }
        }
    }
    Ok(root)
}

fn command(core: &Path) -> Command {
    let mut cmd = Command::new(core);
    cmd.env_remove("MCB_SESSION").env_remove("MCB_VAULT");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn checked(output: Output) -> Result<String> {
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        bail!("mcbtodo ({}) {}", output.status, message.trim());
    }
    String::from_utf8(output.stdout).context("无法解码核心返回的 UTF-8 文本")
}

fn invoke(vault: &Path, timezone: &str, args: &[&str]) -> Result<Output> {
    let root = markdown_root(vault)?;
    let core = core_path(&root)?;
    let version = checked(
        command(&core)
            .arg("--version")
            .output()
            .with_context(|| format!("无法启动 {}", core.display()))?,
    )?;
    ensure!(
        version.trim() == format!("mcbtodo {CORE_VERSION}"),
        "桌面需要 mcbtodo {CORE_VERSION}，实际找到 {} ({})",
        version.trim(),
        core.display()
    );
    command(&core)
        .arg("--vault")
        .arg(root)
        .arg("--timezone")
        .arg(timezone)
        .args(args)
        .output()
        .context("无法运行 mcbtodo")
}

#[derive(Deserialize)]
struct Event {
    kind: String,
    busy: bool,
    title: String,
    occurrence: Occurrence,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Occurrence {
    DateSpan {
        start: NaiveDate,
        through: NaiveDate,
    },
    DateTimeSpan {
        start: DateTime<FixedOffset>,
        end: DateTime<FixedOffset>,
    },
    Date {
        value: NaiveDate,
    },
    DateTime {
        value: DateTime<FixedOffset>,
    },
}

fn agenda(json: &str, timezone: Tz) -> Result<Vec<String>> {
    let events: Vec<Event> = serde_json::from_str(json).context("无法读取日程")?;
    Ok(events
        .into_iter()
        .map(|event| {
            let when = match event.occurrence {
                Occurrence::DateSpan { start, through } if start != through => {
                    format!("{start} → {through}")
                }
                Occurrence::DateSpan { .. } => "全天".to_string(),
                Occurrence::DateTimeSpan { start, end } => {
                    let start = start.with_timezone(&timezone);
                    let end = end.with_timezone(&timezone);
                    let format = if start.date_naive() == end.date_naive() {
                        "%H:%M"
                    } else {
                        "%m-%d %H:%M"
                    };
                    format!("{} – {}", start.format(format), end.format(format))
                }
                Occurrence::Date { value } => value.to_string(),
                Occurrence::DateTime { value } => {
                    value.with_timezone(&timezone).format("%H:%M").to_string()
                }
            };
            let kind = match event.kind.as_str() {
                "active_period" => "活跃期",
                "event" => "事件",
                "task_occurrence" => "任务",
                "time_block" => "时间块",
                "deadline" => "截止",
                other => other,
            };
            let busy = if event.busy { " · 忙碌" } else { "" };
            format!("{when}  ·  {}  ·  {kind}{busy}", event.title)
        })
        .collect())
}

#[derive(Deserialize)]
struct Report {
    ok: bool,
    checks: Vec<Check>,
}

#[derive(Deserialize)]
struct Check {
    id: String,
    status: String,
    message: String,
}

fn doctor(output: Output) -> Result<Vec<String>> {
    // doctor still emits a structured report for an invalid workspace.
    if output.stdout.is_empty() {
        checked(output)?;
        bail!("核心没有返回检查报告");
    }
    let report: Report = serde_json::from_slice(&output.stdout).context("无法读取检查报告")?;
    let lines = report
        .checks
        .into_iter()
        .map(|c| {
            let status = match c.status.as_str() {
                "ok" => "正常",
                "warning" => "提示",
                "error" => "错误",
                "unsupported" => "不支持",
                "offline" => "离线",
                "skipped" => "已跳过",
                other => other,
            };
            format!("{status}  ·  {}  ·  {}", c.id, c.message)
        })
        .collect::<Vec<_>>();
    ensure!(
        report.ok && output.status.success(),
        "工作区检查失败\n{}",
        lines.join("\n")
    );
    Ok(lines)
}

pub fn query(vault: &Path, date: NaiveDate, timezone: &str, view: View) -> Result<Vec<String>> {
    match view {
        View::Agenda => {
            let zone = timezone.parse::<Tz>().context("无效时区")?;
            let result = invoke(
                vault,
                timezone,
                &["calendar", "--date", &date.to_string(), "--json"],
            )?;
            agenda(&checked(result)?, zone)
        }
        View::Outline => Ok(checked(invoke(vault, timezone, &["outline"])?)?
            .lines()
            .map(str::to_owned)
            .collect()),
        View::Doctor => doctor(invoke(vault, timezone, &["doctor", "--json"])?),
    }
}

#[derive(Deserialize)]
struct Row {
    id: String,
    revision: String,
    title: String,
    work_item: Item,
}

#[derive(Deserialize)]
struct Item {
    source: String,
    status: String,
}

fn task_rows(json_lines: &str) -> Result<Vec<Task>> {
    let mut tasks = Vec::new();
    for line in json_lines.lines().filter(|line| !line.trim().is_empty()) {
        let row: Row = serde_json::from_str(line).context("无法读取任务及其修订号")?;
        if row.work_item.source != "native"
            || matches!(row.work_item.status.as_str(), "cancelled" | "archived")
        {
            continue;
        }
        tasks.push(Task {
            id: row.id,
            revision: row.revision,
            title: row.title,
            completed: row.work_item.status == "completed",
        });
    }
    Ok(tasks)
}

pub fn tasks(vault: &Path, timezone: &str) -> Result<Vec<Task>> {
    let output = invoke(vault, timezone, &["vault", "list-work-items"])?;
    task_rows(&checked(output)?)
}

fn write(vault: &Path, timezone: &str, args: &[&str]) -> Result<()> {
    let output = invoke(vault, timezone, args)?;
    let warning = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    let receipt = checked(output)?;
    ensure!(
        warning.is_empty() && !receipt.trim().is_empty(),
        "请刷新核对写入结果，请勿重复提交。{warning}"
    );
    Ok(())
}

pub fn create(vault: &Path, timezone: &str, title: &str) -> Result<()> {
    let title = title.trim();
    ensure!(
        !title.is_empty() && !title.contains(['\n', '\r']),
        "请输入单行任务标题"
    );
    write(
        vault,
        timezone,
        &["vault", "create-work-item", &format!("--title={title}")],
    )
}

pub fn set_completed(vault: &Path, timezone: &str, task: &Task, completed: bool) -> Result<()> {
    let status = if completed { "completed" } else { "todo" };
    // Use the exact revision rendered by the window. Never retry against a new one.
    write(
        vault,
        timezone,
        &[
            "vault",
            "set-work-item-status",
            "--id",
            &task.id,
            "--revision",
            &task.revision,
            "--status",
            status,
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_directory_next_to_a_macos_app() {
        assert_eq!(
            bundle_parent(Path::new("应用 程序/mcbtodo.app/Contents/MacOS")),
            Some(Path::new("应用 程序"))
        );
        assert_eq!(bundle_parent(Path::new("foo/bar/Contents/MacOS")), None);
    }

    #[test]
    fn refuses_missing_directories_and_reserved_markers() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let missing = dir.path().join("missing");
        assert!(markdown_root(&missing).is_err());
        assert!(!missing.exists());
        for marker in [".mcb", ".mcb-init", "mcbtodo-workspace.json"] {
            let root = dir.path().join(format!("test-{marker}"));
            fs::create_dir(&root)?;
            fs::write(root.join(marker), "")?;
            assert!(markdown_root(&root).is_err());
            assert_eq!(fs::read_dir(root)?.count(), 1);
        }
        let internal = dir.path().join(".mcb/private");
        fs::create_dir_all(&internal)?;
        assert!(markdown_root(&internal).is_err());
        Ok(())
    }

    #[test]
    fn displays_calendar_in_requested_timezone() -> Result<()> {
        let events = r#"[
          {"title":"实现映射","kind":"time_block","busy":true,
           "occurrence":{"kind":"date_time_span","start":"2026-11-20T01:00:00Z","end":"2026-11-20T03:00:00Z"}},
          {"title":"Review","kind":"deadline","busy":false,
           "occurrence":{"kind":"date_time","value":"2026-11-20T07:30:00Z"}}
        ]"#;
        let rows = agenda(events, chrono_tz::Asia::Shanghai)?;
        assert!(rows[0].contains("09:00 – 11:00"));
        assert!(rows[0].contains("忙碌"));
        assert!(rows[1].contains("15:30"));
        assert!(agenda("[]", chrono_tz::UTC)?.is_empty());
        Ok(())
    }

    #[test]
    fn keeps_native_task_revisions_and_hides_archived_items() -> Result<()> {
        let rows = task_rows(
            r#"{"id":"a","revision":"r1","title":"一","work_item":{"source":"native","status":"completed"}}
{"id":"b","revision":"r2","title":"二","work_item":{"source":"native","status":"archived"}}"#,
        )?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].revision, "r1");
        assert!(rows[0].completed);
        assert!(task_rows(r#"{"id":"a"}"#).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires the matching published CLI in MCB_RUNTIME_DIR"]
    fn offline_task_round_trip() -> Result<()> {
        ensure!(
            env::var_os("MCB_RUNTIME_DIR").is_some(),
            "set MCB_RUNTIME_DIR"
        );
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("示例 Markdown");
        fs::create_dir(&root)?;
        let zone = "Asia/Shanghai";
        let title = "--标题 & 空格";
        create(&root, zone, title)?;
        let rows = tasks(&root, zone)?;
        assert_eq!(rows.len(), 1);
        let first = &rows[0];
        assert_eq!(first.title, title);
        assert!(!first.completed);
        set_completed(&root, zone, first, true)?;
        assert!(set_completed(&root, zone, first, false).is_err());
        let completed = tasks(&root, zone)?;
        assert!(completed[0].completed);
        assert_ne!(first.revision, completed[0].revision);
        set_completed(&root, zone, &completed[0], false)?;
        assert!(!tasks(&root, zone)?[0].completed);
        Ok(())
    }
}
