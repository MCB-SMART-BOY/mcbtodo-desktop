//! An assignment denotes a role, not permission to send a prompt or run a command.
//! The built-in analyses work on an immutable, Scope-filtered observation. Only
//! the window's serial Desk writer can publish starts, results and reviews.
use super::{Desk, Id, Row, WriteStatus};
use anyhow::{Context, Result, ensure};
use chrono::Utc;
use gpui_kit::AppContext as _;
use mcbtodo_client::desk::{Performer, RunStatus, RunUpdate, ScopeMember, environment::new_id};
use std::{
    collections::{HashMap, HashSet},
    thread,
    time::Instant,
};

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
                        if m.owner { "所有者" } else { "账号" },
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
        self.members = Members::default();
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
                if !app.read_denied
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
                    let RunUpdate::Finish { item, run, .. } = update else {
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
        write.context("Agent 已结束，结果写入未确认。请刷新核对执行中的工作，切勿重复运行")?;
    }
    ensure!(
        desk.write_status() == WriteStatus::Ready,
        "Agent 已结束，请先核对结果回执。"
    );
    Ok(())
}

// An explicit, separate send gesture. No prompt, tool parameters or private
// reply are copied from the conversation to the shared work item.
pub(super) fn timed_turn(
    desk: &mut Desk,
    item: Id,
    agent: &str,
    send: impl FnOnce(&mut Desk) -> Result<()>,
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
    let job = Job::new(row)?;
    let chat = desk.conversation_id();
    begin(desk, std::slice::from_ref(&job))?;
    let reply =
        if desk.focus == Some(item) && desk.conversation_id() == chat && desk.agent_name() == agent
        {
            send(desk)
        } else {
            Err(anyhow::anyhow!("对话或工作已变化，本轮未发送"))
        };
    let summary = if reply.is_ok() {
        Ok("已收到 Agent 回复。请在原会话核对产出。".to_owned())
    } else {
        Err(anyhow::anyhow!("本轮未确认完成，请在原会话核对。"))
    };
    finish(desk, vec![job.finish(summary)])?;
    reply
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
    let peers = rows.iter().filter(|r| r.item.home == target.item.home);
    match name {
        DEPENDENCIES => {
            let index: HashMap<_, _> = peers.map(|r| (r.item.id, r)).collect();
            let mut seen = HashSet::from([item]);
            let mut stack = vec![target];
            let mut waiting = 0;
            let mut immediate = 0;
            let mut early = 0;
            while let Some(r) = stack.pop() {
                for next in r.dependents.iter().filter_map(|key| index.get(key)) {
                    if !seen.insert(next.item.id) {
                        continue;
                    }
                    if next.item.status.is_active() {
                        waiting += 1;
                        if r.item.id == item
                            && next.blocked_by.as_slice() == [item]
                            && next.outside_blockers == Some(0)
                        {
                            immediate += 1;
                        }
                        if let (Some(a), Some(b)) = (target.item.block, next.item.block)
                            && b.start < a.end
                        {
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
            let span = target
                .item
                .block
                .context("还没有计划时段。请排期后重新运行。")?;
            let mut overlaps = peers
                .filter(|r| r.item.id != item && r.item.status.is_active())
                .filter_map(|r| r.item.block)
                .filter_map(|b| {
                    let (start, end) = (b.start.max(span.start), b.end.min(span.end));
                    (start < end).then_some((start, end))
                })
                .collect::<Vec<_>>();
            overlaps.sort_unstable();
            let mut edge = span.start;
            let mut duration = chrono::Duration::zero();
            for &(from, to) in &overlaps {
                if to > edge {
                    duration += to - edge.max(from);
                    edge = to;
                }
            }
            Ok(format!(
                "计划 {} 分钟，同归属可见的未完成工作中有 {} 项并行，重叠覆盖 {} 分钟。保留原排期",
                (span.end - span.start).num_minutes(),
                overlaps.len(),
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
