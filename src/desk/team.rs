//! An assignment denotes a role, not permission to send a prompt or run a command.
//! The built-in analyses work on an immutable, Scope-filtered observation. Only
//! the window's serial Desk writer can publish starts, results and reviews.
use super::{Desk, Id, Row, WriteStatus};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, LocalResult, Offset, TimeZone, Utc};
use gpui_kit::AppContext as _;
use mcbtodo_client::desk::{Performer, RunStatus, RunUpdate, ScopeMember, environment::new_id};
use std::{
    collections::{HashMap, HashSet},
    thread,
    time::Instant,
};

/// Local clock labels alone can reverse a timeline at a daylight saving
/// boundary. Include offsets on both sides of a change or repeated hour.
pub(super) fn local_span(
    start: DateTime<Utc>,
    end: Option<DateTime<Utc>>,
    zone: chrono_tz::Tz,
    clock: &str,
) -> (String, Option<String>) {
    let start = start.with_timezone(&zone);
    let end = end.map(|t| t.with_timezone(&zone));
    let repeated = |time: &DateTime<chrono_tz::Tz>| {
        matches!(
            zone.from_local_datetime(&time.naive_local()),
            LocalResult::Ambiguous(..)
        )
    };
    let offsets = repeated(&start)
        || end
            .as_ref()
            .is_some_and(|t| repeated(t) || start.offset().fix() != t.offset().fix());
    let render = |t: DateTime<chrono_tz::Tz>, date| {
        let mut label = t.format(clock).to_string();
        if date {
            label = format!("{} {label}", t.format("%m/%d"));
        }
        if offsets {
            label.push_str(&t.format(" %:z").to_string());
        }
        label
    };
    (
        render(start, true),
        end.map(|t| render(t, t.date_naive() != start.date_naive())),
    )
}

#[test]
fn repeated_hours_show_their_distinct_offsets() {
    let zone = chrono_tz::America::New_York;
    let start = "2026-11-01T05:55:00Z".parse().unwrap();
    let end = "2026-11-01T06:05:00Z".parse().unwrap();
    assert_eq!(
        local_span(start, Some(end), zone, "%R"),
        ("11/01 01:55 -04:00".into(), Some("01:05 -05:00".into()))
    );
    assert_eq!(local_span(end, None, zone, "%T").0, "11/01 01:05:00 -05:00");
}

pub(super) const SCHEDULE: &str = "排期分析";
pub(super) const DEPENDENCIES: &str = "依赖分析";
pub(super) const LIMIT: usize = 24;

// "Me" is relative to the author of the assignment. Never identify a
// member by a text label, including labels formatted like old member IDs.
pub(super) fn actor(person: &Performer, by: Option<Id>, user: Id) -> Performer {
    match (person, by) {
        (Performer::Me, Some(id)) if id != user => Performer::Member(id),
        (Performer::Member(id), _) if *id == user => Performer::Me,
        _ => person.clone(),
    }
}

fn suffix(id: Id) -> String {
    let text = id.to_string();
    text[text.len() - 6..].to_owned()
}

pub(super) fn label(person: &Performer) -> String {
    match person {
        Performer::Me => "我".into(),
        Performer::Member(id) => format!("账号 · #{}", suffix(*id)),
        Performer::Person(name) => format!("标签 · {name}"),
        Performer::Agent(name) => {
            let program = match name.as_str() {
                "codex" => "Codex",
                "opencode" => "OpenCode",
                "pi" => "Pi",
                _ => name,
            };
            format!("Agent · {program}")
        }
    }
}

/// Names must never survive the read that authorized them. A day change
/// alone doesn't invalidate a directory at the same workspace revision.
#[derive(Default)]
pub(super) struct Members {
    request: Option<Id>,
    at: Option<(super::Observation, mcbtodo_client::model::workspace::Cursor)>,
    rows: Vec<ScopeMember>,
    names: HashMap<Id, String>,
}

impl Members {
    pub(super) fn replace(
        &mut self,
        desk: &Desk,
        mut rows: Vec<ScopeMember>,
        mut directory: HashMap<Id, String>,
    ) {
        // Only the owner may resolve a project member on a collected item.
        // Assignment and review pickers use effective members (rows) exclusively.
        rows.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        directory.extend(rows.iter().map(|m| (m.id, m.name.clone())));
        let mut entries: Vec<_> = directory.into_iter().collect();
        entries.sort_by(|a, b| a.1.cmp(&b.1));
        let mut names = HashMap::with_capacity(entries.len());
        for group in entries.chunk_by(|a, b| a.1 == b.1) {
            let mut seen = HashSet::new();
            let unique = group.iter().all(|(id, _)| seen.insert(suffix(*id)));
            for (id, name) in group {
                let display = if group.len() == 1 {
                    name.clone()
                } else if unique {
                    format!("#{} · {name}", suffix(*id))
                } else {
                    format!("{id} · {name}")
                };
                names.insert(*id, display);
            }
        }
        *self = Self {
            request: None,
            at: Some((super::Observation::capture(desk), desk.view.cursor.clone())),
            rows,
            names,
        };
    }

    pub(super) fn rows(&self, desk: &Desk) -> Option<&[ScopeMember]> {
        let (seen, cursor) = self.at.as_ref()?;
        (seen.same_scope(desk) && cursor == &desk.view.cursor).then_some(self.rows.as_slice())
    }

    pub(super) fn label(&self, desk: &Desk, p: &Performer) -> String {
        match p {
            Performer::Member(id) if *id == desk.user_id() => "我".into(),
            Performer::Member(id) if self.rows(desk).is_some() => self
                .names
                .get(id)
                .map(|name| format!("账号 · {name}"))
                .unwrap_or_else(|| format!("不可见 · #{}", suffix(*id))),
            _ => label(p),
        }
    }

    pub(super) fn full_label(&self, desk: &Desk, p: &Performer) -> String {
        match p {
            Performer::Me => format!("我 · {} · {}", desk.user_name(), desk.user_id()),
            Performer::Member(id) => match self.rows(desk) {
                None => format!("账号 · {id}"),
                Some(rows) => match rows.iter().find(|m| m.id == *id) {
                    Some(m) => format!(
                        "{} · {} · {id}",
                        if m.owner { "管理资格" } else { "账号" },
                        m.name
                    ),
                    None => self.names.get(id).map_or_else(
                        || format!("当前范围无可用账号 · {id}"),
                        |name| format!("其他范围 · {name} · {id}"),
                    ),
                },
            },
            _ => label(p),
        }
    }
}

pub(super) fn status(state: RunStatus) -> &'static str {
    match state {
        RunStatus::Running => "执行中",
        RunStatus::Stopped => "已停止",
        RunStatus::Failed => "执行失败",
        RunStatus::Returned => "已退回",
        RunStatus::PendingReview => "待复核",
        RunStatus::Approved => "已通过",
    }
}

pub(super) fn has_status(row: &Row, state: RunStatus) -> bool {
    row.item
        .execution
        .runs
        .last()
        .is_some_and(|r| r.status == state)
}

impl super::Workbench {
    pub(super) fn sync_members(&mut self, cx: &mut super::Context<Self>) {
        if self.read_denied || self.offline.is_some() {
            return;
        }
        // A second login can see the same cursor. Do not accept a late
        // directory read from before the old grant was withdrawn.
        let request = Id::new_v4();
        self.members = Members {
            request: Some(request),
            ..Default::default()
        };
        let desk = self.shown.clone();
        let seen = super::Observation::capture(&desk);
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    let directory = if desk.is_owner() {
                        desk.scope_access()
                            .ok()
                            .filter(|s| s.scope == desk.scope && s.cursor == desk.view.cursor)
                            .map(|s| s.users.into_iter().map(|u| (u.id, u.name)).collect())
                            .unwrap_or_default()
                    } else {
                        HashMap::new()
                    };
                    desk.scope_members().map(|rows| (rows, directory))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.members.request == Some(request)
                    && !app.read_denied
                    && app.offline.is_none()
                    && seen == super::Observation::capture(&app.shown)
                {
                    if let Ok((rows, directory)) = result {
                        app.members.replace(&app.shown, rows, directory);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

fn available(row: &Row) -> bool {
    row.ready && !has_status(row, RunStatus::Running) && !has_status(row, RunStatus::PendingReview)
}

pub(super) fn can_run(row: &Row) -> bool {
    available(row)
        && matches!(&row.item.execution.assignment.executor,
        Some(Performer::Agent(name)) if matches!(name.as_str(), SCHEDULE | DEPENDENCIES))
}

#[cfg(all(feature = "team", target_os = "linux"))]
pub(super) fn can_background(row: &Row, app: &super::Workbench) -> bool {
    let desk = &app.shown;
    app.can_write()
        && desk.can_write_work()
        && !desk.confirm
        && !app.read_denied
        && app.offline.is_none()
        && available(row)
        && row.item.home == desk.scope
        && row.item.execution.assigned_by == Some(desk.user_id())
        && matches!(&row.item.execution.assignment.executor,
            Some(Performer::Agent(name)) if !matches!(name.as_str(), "local" | SCHEDULE | DEPENDENCIES)
                && app.known_program(name))
}

pub(super) fn can_time(row: &Row, agent: &str) -> bool {
    available(row)
        && !matches!(agent, "local" | SCHEDULE | DEPENDENCIES)
        && matches!(&row.item.execution.assignment.executor, Some(Performer::Agent(name)) if name == agent)
}

struct Job {
    item: Id,
    run: Id,
    name: String,
}

impl Job {
    fn new(row: &Row) -> Result<Self> {
        let Some(Performer::Agent(name)) = &row.item.execution.assignment.executor else {
            anyhow::bail!("请先指定 Agent");
        };
        Ok(Self {
            item: row.item.id,
            run: new_id(),
            name: name.clone(),
        })
    }

    fn start(&self) -> RunUpdate {
        RunUpdate::Start {
            item: self.item,
            run: self.run,
            executor: Performer::Agent(self.name.clone()),
            at: Utc::now(),
        }
    }

    fn finish(&self, result: Result<String>) -> RunUpdate {
        RunUpdate::Finish {
            item: self.item,
            run: self.run,
            at: Utc::now(),
            success: result.is_ok(),
            result: result.unwrap_or_else(|e| e.to_string()),
        }
    }

    fn confirmed(&self, desk: &Desk) -> bool {
        desk.view
            .rows
            .iter()
            .find(|r| r.item.id == self.item)
            .and_then(|r| r.item.execution.runs.last())
            .is_some_and(|r| {
                r.id == self.run && r.status == RunStatus::Running && r.started_by == desk.user_id()
            })
    }
}

fn begin(desk: &mut Desk, jobs: &[Job]) -> Result<()> {
    ensure!(
        desk.write_status() == WriteStatus::Ready && desk.can_write_work(),
        "当前无法记录执行"
    );
    desk.update_runs(jobs.iter().map(Job::start).collect())?;
    ensure!(
        desk.write_status() == WriteStatus::Ready && jobs.iter().all(|j| j.confirmed(desk)),
        "没有确认全部开始记录，尚未调用 Agent。请先核对回执和执行中的工作。"
    );
    Ok(())
}

fn finish(desk: &mut Desk, changes: Vec<RunUpdate>) -> Result<()> {
    ensure!(
        desk.write_status() == WriteStatus::Ready,
        "请先核对写入回执，再核对执行中的工作，切勿重复运行。"
    );
    // A different window can commit while a worker is busy. Only rebase a
    // definitely rejected finish, never a start or an ambiguous receipt.
    // Retain the original end timestamps and restrict it to the same runs.
    let identity = |d: &Desk| {
        (
            d.view.cursor.root,
            d.view.cursor.epoch,
            d.scope,
            d.user_id(),
            d.session_id(),
        )
    };
    let before = identity(desk);
    let write = desk.update_runs(changes.clone());
    if matches!(
        write
            .as_ref()
            .err()
            .and_then(|e| e.downcast_ref::<mcbtodo_client::ClientError>()),
        Some(mcbtodo_client::ClientError::Conflict)
    ) && desk.write_status() == WriteStatus::Ready
    {
        desk.refresh()?;
        ensure!(
            before == identity(desk)
                && desk.can_write_work()
                && desk.write_status() == WriteStatus::Ready
                && changes.iter().all(|update| {
                    let (RunUpdate::Finish { item, run, .. }
                    | RunUpdate::Receive { item, run, .. }
                    | RunUpdate::Stop { item, run, .. }) = update
                    else {
                        return false;
                    };
                    desk.view
                        .rows
                        .iter()
                        .find(|r| r.item.id == *item)
                        .and_then(|r| r.item.execution.runs.last())
                        .is_some_and(|r| {
                            r.started_by == desk.user_id()
                                && r.id == *run
                                && r.status == RunStatus::Running
                        })
                }),
            "其他窗口已更改这次执行，请先核对记录。"
        );
        desk.update_runs(changes)
            .context("结果未写入，请刷新核对执行中的工作")?;
    } else {
        write.context("结束记录写入未确认。请刷新核对执行中的工作，切勿重复运行")?;
    }
    ensure!(
        desk.write_status() == WriteStatus::Ready,
        "请先核对执行结束回执。"
    );
    Ok(())
}

/// Evidence from one window only. Pending receipts are intentionally not
/// associated with a work or run unless we observe the exact execution.
pub(super) struct Timing {
    pub scope: Id,
    pub item: Id,
    pub run: Id,
    pub stage: Stage,
    received_at: Option<DateTime<Utc>>,
}

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(super) enum Stage {
    CheckingStart,
    StartSaved,
    Started,
    CheckingFinish,
    FinishSaved,
    NotSent,
    Review,
}

impl Timing {
    /// Only a verified reply whose end write failed can use this path.
    /// Keep the original end time; this action never calls the program.
    pub fn repair_receipt(&self, run: &mcbtodo_client::desk::Run, user: Id) -> Option<RunUpdate> {
        if self.stage != Stage::CheckingFinish
            || run.id != self.run
            || run.started_by != user
            || run.status != RunStatus::Running
            || !matches!(run.executor, Performer::Agent(_))
        {
            return None;
        }
        Some(RunUpdate::Receive {
            item: self.item,
            run: self.run,
            at: self.received_at?,
        })
    }

    pub fn observe(&mut self, desk: &Desk) {
        if self.scope != desk.scope {
            return;
        }
        let run = desk
            .view
            .rows
            .iter()
            .find(|row| row.item.id == self.item && row.item.home == self.scope)
            .and_then(|row| {
                row.item
                    .execution
                    .runs
                    .iter()
                    .find(|r| r.id == self.run && r.started_by == desk.user_id())
            });
        if let Some(run) = run
            && run.agent_delivery.is_some()
            && run.ended == self.received_at
        {
            self.stage = Stage::Review;
        }
    }

    pub fn label(&self) -> &'static str {
        match self.stage {
            Stage::CheckingStart => "共享开始未确认 · 请查回执和工作",
            Stage::StartSaved => "共享开始已保存 · 刷新后核对执行",
            Stage::FinishSaved => "共享结束已保存 · 刷新后核对执行",
            Stage::Started => "共享开始已确认 · 待人工核对结束",
            Stage::CheckingFinish => "共享开始已确认 · 结束待核对",
            Stage::NotSent => "未派发 · 已结束计时并登记中止",
            Stage::Review => "已共享收件与起止时间 · 原回复留在本机",
        }
    }
}

fn expected_start(before: &Row, after: &Row, run: Id, user: Id) -> bool {
    let mut current = after.clone();
    let Some(started) = current.item.execution.runs.pop() else {
        return false;
    };
    if started.id != run
        || started.started_by != user
        || started.status != RunStatus::Running
        || started.assigned_by != user
        || started.planned != before.item.planned_at(started.started)
        || started.assignment != before.item.execution.assignment
        || Some(&started.executor) != before.item.execution.assignment.executor.as_ref()
        || before.item.rev.checked_add(1) != Some(current.item.rev)
    {
        return false;
    }
    current.item.rev = before.item.rev;
    current == *before
}

// The SDK runs the timing callback only after locking the chat and checking
// the recipient, payload and permissions. Only the worker may end this run.
pub(super) fn timed_turn(
    desk: &mut Desk,
    item: Id,
    agent: &str,
    turn: &mut super::TurnState,
    input: &super::ComposerInput,
) -> Result<()> {
    let row = desk
        .view
        .rows
        .iter()
        .find(|r| r.item.id == item)
        .context("找不到所附工作")?;
    ensure!(
        desk.focus == Some(item)
            && desk.agent_name() == agent
            && row.item.home == desk.scope
            && row.item.execution.assigned_by == Some(desk.user_id())
            && can_time(row, agent),
        "请重新核对工作、执行者和就绪状态。"
    );
    let row = row.clone();
    let job = Job::new(&row)?;
    let chat = desk.conversation_id();
    let prior = super::DraftContext::new(desk);
    let date = desk.view.date;
    let zone = desk.zone;
    let seq = desk.view.cursor.seq;
    let reply = input.send_checked(desk, |desk| {
        turn.check_cancel()?;
        turn.timing = Some(Timing {
            scope: desk.scope,
            item,
            run: job.run,
            stage: Stage::CheckingStart,
            received_at: None,
        });
        ensure!(
            desk.write_status() == WriteStatus::Ready && desk.can_write_work(),
            "当前无法记录执行，本窗口未发起提问。"
        );
        if let Err(error) = begin(desk, std::slice::from_ref(&job)) {
            if desk.write_status() == WriteStatus::SavedAwaitingRefresh {
                turn.timing.as_mut().expect("start attempted").stage = Stage::StartSaved;
                anyhow::bail!("共享开始已保存，尚未读回执行。请刷新核对，本窗口未发起提问。")
            }
            return Err(error).context("没有确认共享开始，本窗口未调用提问。请先核对工作和回执");
        }
        turn.timing.as_mut().expect("started").stage = Stage::Started;
        // Start advances the target revision once. Rebuild the normal input
        // from the new observation only when every other material fact matches.
        let mut current = super::DraftContext::new(desk);
        current.seen = prior.seen.clone();
        ensure!(
            prior.seen.same_scope(desk)
                && current == prior
                && desk.view.date == date
                && desk.zone == zone
                && seq.checked_add(1) == Some(desk.view.cursor.seq)
                && desk.conversation_id() == chat
                && desk
                    .view
                    .rows
                    .iter()
                    .find(|r| r.item.id == item)
                    .is_some_and(|now| expected_start(&row, now, job.run, desk.user_id()))
                && !desk.refresh_agent_access()
                && desk.agent_access().blocked(true).is_none(),
            "工作、排期、对话或权限已变化，未发送。"
        );
        desk.validate_active_service()?;
        turn.check_cancel()
    });
    turn.observe_question(desk.question_progress());
    let Some(timing) = turn.timing.as_mut().filter(|t| t.stage == Stage::Started) else {
        return reply;
    };
    // A partial write or an unverified return is never retried. Do not claim
    // either a failure or a receipt while the provider's outcome is unknown.
    if (turn.invoked && !turn.received) || !prior.seen.same_scope(desk) || !job.confirmed(desk) {
        return reply;
    }
    let finished = finish_timed(desk, &job, timing, turn.received);
    combine_turn(reply, finished)
}

fn finish_timed(desk: &mut Desk, job: &Job, timing: &mut Timing, received: bool) -> Result<()> {
    timing.stage = Stage::CheckingFinish;
    let item = job.item;
    let run = job.run;
    let at = Utc::now();
    timing.received_at = received.then_some(at);
    let (update, status, stage) = if received {
        (
            RunUpdate::Receive { item, run, at },
            RunStatus::PendingReview,
            Stage::Review,
        )
    } else {
        (
            RunUpdate::Stop {
                item,
                run,
                at,
                reason: "提问未派发，计时已中止。".into(),
            },
            RunStatus::Stopped,
            Stage::NotSent,
        )
    };
    let ready = desk.write_status() == WriteStatus::Ready;
    if let Err(error) = finish(desk, vec![update]) {
        if ready && desk.write_status() == WriteStatus::SavedAwaitingRefresh {
            timing.stage = Stage::FinishSaved;
            anyhow::bail!("共享结束已保存。请刷新核对，不要重复发送。")
        }
        return Err(error).context("结束记录未确认。请核对执行与共享计划，不要重复发送");
    }
    ensure!(
        desk.view
            .rows
            .iter()
            .find(|r| r.item.id == item && r.item.home == desk.scope)
            .and_then(|r| r.item.execution.runs.iter().find(|r| r.id == run))
            .is_some_and(|r| r.started_by == desk.user_id()
                && r.status == status
                && (!received
                    || r.agent_delivery == Some(mcbtodo_client::desk::AgentDelivery::ReceiptOnly))),
        "请核对原执行的最新复核状态。"
    );
    timing.stage = stage;
    Ok(())
}

fn combine_turn(reply: Result<()>, finished: Result<()>) -> Result<()> {
    match (reply, finished) {
        (Ok(()), result) | (result, Ok(())) => result,
        (Err(error), Err(end)) => {
            let details = format!("{error:#}　{end:#}");
            Err(error.context(details))
        }
    }
}

pub(super) fn execute(desk: &mut Desk, ids: &[Id]) -> Result<()> {
    ensure!(
        (1..=LIMIT).contains(&ids.len()) && ids.iter().collect::<HashSet<_>>().len() == ids.len(),
        "请选择 1 至 24 项不同的工作"
    );
    let jobs = ids
        .iter()
        .map(|id| {
            let row = desk
                .view
                .rows
                .iter()
                .find(|r| r.item.id == *id)
                .context("所选工作已变化")?;
            ensure!(
                row.item.home == desk.scope
                    && row.item.execution.assigned_by == Some(desk.user_id())
                    && can_run(row),
                "请只选择已就绪且无需复核的本地分析任务"
            );
            Job::new(row)
        })
        .collect::<Result<Vec<_>>>()?;
    begin(desk, &jobs)?;
    let changes = parallel(&jobs, &desk.view.rows);
    finish(desk, changes)
}

fn parallel(jobs: &[Job], rows: &[Row]) -> Vec<RunUpdate> {
    thread::scope(|scope| {
        // Start each worker before releasing the cohort. A failed spawn is
        // itself a recorded failure and cannot strand a peer on a barrier.
        let gate = std::sync::RwLock::new(());
        // A scoped thread must not borrow a lock destroyed before scope exit.
        let gate = std::sync::Arc::new(gate);
        let launch = gate.write().expect("new lock");
        let threads = jobs
            .iter()
            .map(|job| {
                let gate = gate.clone();
                thread::Builder::new()
                    .name(format!("mcbtodo-{}", job.name))
                    .spawn_scoped(scope, move || {
                        let _start = gate.read().expect("worker launch");
                        let now = Instant::now();
                        let result = analyze(rows, job.item, &job.name)
                            .map(|out| format!("{out} · 计算 {} μs", now.elapsed().as_micros()));
                        job.finish(result)
                    })
            })
            .collect::<Vec<_>>();
        drop(launch);
        threads
            .into_iter()
            .zip(jobs)
            .map(|(task, job)| match task {
                Ok(t) => t
                    .join()
                    .unwrap_or_else(|_| job.finish(Err(anyhow::anyhow!("本地分析中断")))),
                Err(_) => job.finish(Err(anyhow::anyhow!("未能启动本地分析线程"))),
            })
            .collect()
    })
}

fn analyze(rows: &[Row], item: Id, name: &str) -> Result<String> {
    let target = rows
        .iter()
        .find(|r| r.item.id == item)
        .context("工作已移出当前范围")?;
    // A collected item may also be readable in a much smaller project.
    // Never publish titles or aggregate other projects into its history.
    let peers = rows
        .iter()
        .filter(|r| r.item.home == target.item.home && !r.item.inbox);
    match name {
        DEPENDENCIES => {
            let index: HashMap<_, _> = peers.map(|r| (r.item.id, r)).collect();
            let mut seen = HashSet::from([item]);
            let mut stack = vec![target];
            let mut waiting = 0;
            let mut immediate = 0;
            let mut early = 0;
            let finish = target.item.blocks().map(|b| b.end).max();
            while let Some(r) = stack.pop() {
                for next in r.dependents.iter().filter_map(|key| index.get(key)) {
                    if !seen.insert(next.item.id) {
                        continue;
                    }
                    if next.item.status.is_active() {
                        waiting += 1;
                        // A populated blocked_by comes from the detailed view.
                        // The service omits outside_blockers when none are hidden.
                        if r.item.id == item
                            && next.blocked_by.as_slice() == [item]
                            && next.outside_blockers.unwrap_or_default() == 0
                        {
                            immediate += 1;
                        }
                        if finish.is_some_and(|end| next.item.blocks().any(|b| b.start < end)) {
                            early += 1;
                        }
                    }
                    stack.push(next);
                }
            }
            Ok(format!(
                "同归属可见工作中，下游未完成 {waiting} 项，确认仅等本项 {immediate} 项，早于本项计划结束就开始 {early} 项"
            ))
        }
        SCHEDULE => {
            // A work's disjoint segments are stored in edit order. Clip each
            // peer interval to the target before unioning, so gaps stay free.
            let mut spans = target.item.blocks().collect::<Vec<_>>();
            spans.sort_unstable_by_key(|b| b.start);
            let mut edge = spans
                .first()
                .context("还没有计划时段。请排期后重新运行。")?
                .start;
            let planned: chrono::Duration = spans.iter().map(|b| b.end - b.start).sum();
            let mut parallel = HashSet::new();
            let mut overlaps = Vec::new();
            for peer in peers.filter(|r| r.item.id != item && r.item.status.is_active()) {
                for b in peer.item.blocks() {
                    let first = spans.partition_point(|a| a.end <= b.start);
                    for span in spans[first..].iter().take_while(|a| a.start < b.end) {
                        parallel.insert(peer.item.id);
                        overlaps.push((b.start.max(span.start), b.end.min(span.end)));
                    }
                }
            }
            overlaps.sort_unstable();
            let mut duration = chrono::Duration::zero();
            for &(from, to) in &overlaps {
                if to > edge {
                    duration += to - edge.max(from);
                    edge = to;
                }
            }
            Ok(format!(
                "计划 {} 分钟，同归属可见的未完成工作中有 {} 项并行，重叠覆盖 {} 分钟。保留原排期",
                planned.num_minutes(),
                parallel.len(),
                duration.num_minutes()
            ))
        }
        _ => anyhow::bail!("未知的本地分析类型"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{Source, TimeBlock};
    use mcbtodo_client::model::workspace::WorkItem;

    fn task(id: u128, home: u128, name: &str, start: i64, end: i64) -> Row {
        let mut row = Row {
            item: WorkItem {
                id: Id::from_u128(id),
                home: Id::from_u128(home),
                rev: 1,
                title: format!("private title {id}"),
                status: Default::default(),
                inbox: false,
                block: Some(TimeBlock {
                    start: chrono::DateTime::from_timestamp(start * 60, 0).unwrap(),
                    end: chrono::DateTime::from_timestamp(end * 60, 0).unwrap(),
                }),
                due: None,
                extra_blocks: vec![],
                execution: Default::default(),
            },
            requires: vec![],
            dependents: vec![],
            blocked_by: vec![],
            outside_blockers: None,
            ready: true,
            today: false,
            overdue: false,
            yesterday: false,
            unscheduled: false,
        };
        row.item.execution.assignment.executor = Some(Performer::Agent(name.to_string()));
        row
    }

    #[test]
    fn the_timed_start_accepts_only_the_expected_change_to_the_same_work() {
        let user = Id::new_v4();
        let run = Id::new_v4();
        let mut old = task(1, 10, "writer", 60, 120);
        old.item.execution.assigned_by = Some(user);
        let mut new = old.clone();
        new.item.rev += 1;
        new.item.execution.runs.push(mcbtodo_client::desk::Run {
            id: run,
            executor: Performer::Agent("writer".into()),
            planned: old.item.block,
            assignment: old.item.execution.assignment.clone(),
            assigned_by: user,
            started: Utc::now(),
            started_by: user,
            ended: None,
            ended_by: None,
            status: RunStatus::Running,
            result: String::new(),
            feedback: String::new(),
            reviewed_by: None,
            reviewed_with: None,
            agent_delivery: None,
            review_assigned_by: None,
        });
        assert!(expected_start(&old, &new, run, user));
        let record = &new.item.execution.runs[0];
        let at = Utc::now();
        let mut timing = Timing {
            scope: old.item.home,
            item: old.item.id,
            run,
            stage: Stage::CheckingFinish,
            received_at: None,
        };
        assert!(timing.repair_receipt(record, user).is_none());
        timing.received_at = Some(at);
        assert!(timing.repair_receipt(record, Id::new_v4()).is_none());
        assert!(matches!(timing.repair_receipt(record,user),
            Some(RunUpdate::Receive {item, run: id, at: end}) if (item,id,end)==(old.item.id,run,at)));
        timing.stage = Stage::FinishSaved;
        assert!(timing.repair_receipt(record, user).is_none());
        timing.stage = Stage::CheckingFinish;
        let mut closed = record.clone();
        closed.status = RunStatus::PendingReview;
        assert!(timing.repair_receipt(&closed, user).is_none());
        assert!(!expected_start(&old, &new, Id::new_v4(), user));
        assert!(!expected_start(&old, &new, run, Id::new_v4()));
        for edit in 0..6 {
            let mut changed = new.clone();
            match edit {
                0 => changed.item.rev += 1,
                1 => changed.item.title = "对方刚修改的标题".into(),
                2 => changed.item.block = None,
                3 => changed.item.execution.assignment.reviewer = Some(Performer::Me),
                4 => changed.ready = false,
                _ => changed.item.execution.runs[0].status = RunStatus::Stopped,
            }
            assert!(!expected_start(&old, &changed, run, user));
        }
    }

    #[test]
    fn a_finish_error_never_hides_an_uncertain_plan_receipt() {
        let plan = mcbtodo_client::desk::UnconfirmedPlan { id: None };
        let error =
            combine_turn(Err(plan.into()), Err(anyhow::anyhow!("结束回执未确认"))).unwrap_err();
        assert!(error.is::<mcbtodo_client::desk::UnconfirmedPlan>());
        assert!(
            error.to_string().contains("计划变更结果") && error.to_string().contains("结束回执")
        );
        assert!(combine_turn(Ok(()), Ok(())).is_ok());
        assert!(combine_turn(Err(plan.into()), Ok(())).is_err());
        assert!(combine_turn(Ok(()), Err(anyhow::anyhow!("结束回执未确认"))).is_err());
    }

    #[test]
    fn analysis_counts_every_segment_and_only_distinct_visible_peers() {
        let slot = |start, end| task(99, 10, SCHEDULE, start, end).item.block.unwrap();
        let mut target = task(1, 10, SCHEDULE, 540, 600);
        // Stable edit order need not be chronological.
        target.item.extra_blocks = vec![slot(900, 960), slot(840, 900)];
        let mut next = task(2, 10, SCHEDULE, 1000, 1060);
        next.item.extra_blocks = vec![slot(870, 930)];
        let mut rows = vec![target, next];
        let id = rows[0].item.id;
        let summary = analyze(&rows, id, SCHEDULE).unwrap();
        assert!(summary.contains("计划 180 分钟"), "{summary}");
        assert!(summary.contains("1 项并行，重叠覆盖 60 分钟"), "{summary}");

        // Cover the same minutes twice, plus a gap between target segments.
        rows[1].item.extra_blocks.push(slot(580, 610));
        rows.push(task(3, 10, SCHEDULE, 590, 890));
        rows.push(task(4, 10, SCHEDULE, 600, 840)); // touching endpoints
        rows.push(task(5, 11, SCHEDULE, 540, 960)); // collected elsewhere
        let mut done = task(6, 10, SCHEDULE, 540, 960);
        done.item.status = mcbtodo_client::model::WorkItemStatus::Completed;
        rows.push(done);
        let summary = analyze(&rows, id, SCHEDULE).unwrap();
        // 09:40–10:00 and 14:00–15:30.
        assert!(summary.contains("2 项并行，重叠覆盖 110 分钟"), "{summary}");
        assert!(!summary.contains("private title"));
    }

    #[test]
    fn dependencies_use_last_finish_first_start_and_all_blockers() {
        let mut target = task(1, 10, DEPENDENCIES, 540, 600);
        target
            .item
            .extra_blocks
            .push(task(1, 10, SCHEDULE, 840, 960).item.block.unwrap());
        let id = target.item.id;
        let child = |n| {
            let mut row = task(n, 10, SCHEDULE, 960, 990);
            row.requires.push(id);
            row.blocked_by.push(id);
            row.ready = false;
            row
        };
        let mut alone = child(2);
        alone
            .item
            .extra_blocks
            .push(task(2, 10, SCHEDULE, 870, 930).item.block.unwrap());
        let mut hidden = child(3);
        hidden.outside_blockers = Some(1);
        let mut busy = child(4);
        busy.blocked_by.push(hidden.item.id);
        hidden.dependents.push(busy.item.id);
        let mut explicit = child(5);
        explicit.outside_blockers = Some(0);
        let mut other = child(6);
        other.item.home = Id::from_u128(11);
        let children = [alone, hidden, busy, explicit, other];
        target.dependents.extend(children.iter().map(|r| r.item.id));
        let mut rows = vec![target];
        rows.extend(children);
        let summary = analyze(&rows, id, DEPENDENCIES).unwrap();
        assert!(summary.contains("下游未完成 4 项"), "{summary}");
        assert!(summary.contains("确认仅等本项 2 项"), "{summary}");
        assert!(summary.contains("早于本项计划结束就开始 1 项"), "{summary}");
        assert!(!summary.contains("private title"));
    }

    #[test]
    fn parallel_analysis_keeps_distinct_run_ids_and_unions_overlaps_within_home() {
        let mut rows = vec![
            task(1, 10, SCHEDULE, 60, 180),
            task(2, 10, DEPENDENCIES, 30, 90),
            task(3, 10, SCHEDULE, 70, 120),
            task(4, 10, SCHEDULE, 180, 240),
            task(5, 11, SCHEDULE, 60, 180),
        ];
        rows[1].dependents = vec![rows[2].item.id, rows[4].item.id];
        let jobs = rows[..2]
            .iter()
            .map(|r| Job::new(r).unwrap())
            .collect::<Vec<_>>();
        let results = parallel(&jobs, &rows);
        assert_ne!(jobs[0].run, jobs[1].run);
        for (n, result) in results.iter().enumerate() {
            let RunUpdate::Finish {
                item,
                run,
                success: true,
                result,
                ..
            } = result
            else {
                panic!()
            };
            assert_eq!((*item, *run), (jobs[n].item, jobs[n].run));
            assert!(!result.contains("private title"));
            assert!(result.contains(["2 项并行，重叠覆盖 60 分钟", "下游未完成 1 项"][n]));
        }
        assert!(!Source::Agents(vec![rows[0].item.id]).offers_undo());
    }

    #[test]
    fn one_missing_schedule_fails_without_losing_a_peers_result_or_running_a_profile() {
        let mut rows = [task(1, 10, SCHEDULE, 0, 3), task(2, 10, DEPENDENCIES, 3, 7)];
        rows[0].item.block = None;
        let jobs = rows
            .iter()
            .map(|r| Job::new(r).unwrap())
            .collect::<Vec<_>>();
        let results = parallel(&jobs, &rows);
        assert!(matches!(
            results[0],
            RunUpdate::Finish { success: false, .. }
        ));
        assert!(matches!(
            results[1],
            RunUpdate::Finish { success: true, .. }
        ));
        let mut profile = task(3, 10, "writer", 1, 2);
        assert!(!can_run(&profile));
        assert!(!can_time(&profile, "codex"));
        assert!(can_time(&profile, "writer"));
        profile.ready = false;
        assert!(!can_time(&profile, "writer"));
        assert!(analyze(&[profile], Id::from_u128(3), "writer").is_err());
    }

    #[test]
    fn me_is_bound_to_the_assigning_user_even_in_another_scope() {
        let owner = Id::new_v4();
        let peer = Id::new_v4();
        assert_eq!(actor(&Performer::Me, Some(owner), owner), Performer::Me);
        assert_ne!(actor(&Performer::Me, Some(owner), peer), Performer::Me);
        assert_ne!(
            actor(&Performer::Me, Some(owner), peer),
            actor(&Performer::Me, Some(Id::new_v4()), peer)
        );
    }
}
