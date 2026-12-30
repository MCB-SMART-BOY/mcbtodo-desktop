//! An explicit, text-only exchange with a project bound by mcbharness.
//! The board remains authoritative. Never open a path named by a brief.
use super::*;
use anyhow::{Result, ensure};
use mcbtodo_client::{
    desk::{AgentDelivery, RunStatus},
    model::WorkItemStatus,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
mod impact;
mod intro;
mod panel;
mod reference;
mod role;
pub(super) use panel::Preview;
pub(super) use reference::{check_reference, excerpt_source, has_reference};

const VERSION: &str = "mcbtodo.handoff.v1";

// Work readiness says nothing about the state of an execution attempt.
pub(super) fn work_label(row: &Row) -> &'static str {
    if row.item.status == WorkItemStatus::Todo && !row.item.execution.runs.is_empty() {
        "工作待处理"
    } else {
        inspect::status(row).0
    }
}

fn receipt_only(row: &Row) -> bool {
    row.item
        .execution
        .runs
        .last()
        .is_some_and(|run| run.agent_delivery == Some(AgentDelivery::ReceiptOnly))
}

#[cfg(feature = "team")]
#[derive(PartialEq)]
struct RunLink {
    work: Id,
    rev: u64,
    run: Id,
    status: RunStatus,
    receipt_only: bool,
}

#[cfg(feature = "team")]
impl RunLink {
    fn from_row(row: &Row) -> Option<Self> {
        let run = row.item.execution.runs.last()?;
        (!row.item.inbox).then_some(Self {
            work: row.item.id,
            rev: row.item.rev,
            run: run.id,
            status: run.status,
            receipt_only: receipt_only(row),
        })
    }

    fn current(&self, desk: &Desk) -> Option<(Id, Id)> {
        let row = desk
            .view
            .rows
            .iter()
            .find(|r| Some(r.item.id) == desk.focus)?;
        (Self::from_row(row).as_ref() == Some(self)).then_some((self.work, self.run))
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Stage {
    Closed,
    Running,
    Review,
    AwaitCompletion,
    Blocked,
    Unassigned,
    Ready,
    Paused,
}

impl Stage {
    fn observe(row: &Row) -> Self {
        let ex = &row.item.execution;
        if matches!(
            row.item.status,
            WorkItemStatus::Completed | WorkItemStatus::Cancelled | WorkItemStatus::Archived
        ) {
            return Self::Closed;
        }
        match ex.runs.last().map(|run| run.status) {
            Some(RunStatus::Running) => Self::Running,
            Some(RunStatus::PendingReview) => Self::Review,
            Some(RunStatus::Approved) => Self::AwaitCompletion,
            _ if !row.blocked_by.is_empty() || row.outside_blockers.unwrap_or(0) > 0 => {
                Self::Blocked
            }
            _ if ex.assignment.executor.is_none() => Self::Unassigned,
            _ if row.ready => Self::Ready,
            _ => Self::Paused,
        }
    }

    fn label(&self, receipt_only: bool) -> &'static str {
        match self {
            Self::Closed => "已结束",
            Self::Running => "执行中，先核对在途工作",
            Self::Review if receipt_only => "仅收件，未共享成果，待复核",
            Self::Review => "已提交，待复核",
            Self::AwaitCompletion if receipt_only => "收件回执已复核，未共享成果，待确认完成",
            Self::AwaitCompletion => "复核通过，待负责人确认完成",
            Self::Blocked => "等待前置工作",
            Self::Unassigned => "待分配",
            Self::Ready => "已分配，可开始",
            Self::Paused => "暂不能开始",
        }
    }
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Brief {
    format: String,
    root: Id,
    epoch: Id,
    scope: Id,
    item: Id,
    rev: u64,
    title: String,
    run: Option<Id>,
    stage: Stage,
    // v1 does not distinguish receipt from delivery. Only the live row can.
    #[serde(skip)]
    receipt_only: bool,
    blocked_by: Vec<Id>,
    outside_blockers: Option<usize>,
    due: Option<chrono::NaiveDate>,
    fact_ids: Vec<Id>,
    facts: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<role::Hint>,
    evidence: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    result: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    feedback: Option<String>,
}

// Keep board metadata and role identity out of the Markdown parser. A note may
// contain any of these headings, fences or IDs as ordinary editable text.
struct Reading<'a> {
    title: String,
    details: Vec<String>,
    passages: Vec<(&'static str, &'a str)>,
}

impl Brief {
    fn new(desk: &Desk, row: &Row) -> Result<Self> {
        let work = &row.item;
        ensure!(!work.inbox, "请先把收件转为工作");
        ensure!(
            work.home == desk.scope && desk.focus == Some(work.id),
            "请在工作归属范围选择同一项工作"
        );
        Ok(Self {
            format: VERSION.into(),
            root: desk.view.cursor.root,
            epoch: desk.view.cursor.epoch,
            scope: desk.scope,
            item: work.id,
            rev: work.rev,
            title: work.title.clone(),
            run: work.execution.runs.last().map(|r| r.id),
            stage: Stage::observe(row),
            receipt_only: receipt_only(row),
            blocked_by: row.blocked_by.clone(),
            outside_blockers: row.outside_blockers,
            due: work.due,
            fact_ids: vec![],
            facts: vec![],
            role: None,
            evidence: false,
            result: None,
            feedback: None,
        })
    }

    fn include_result(&mut self, row: &Row) -> Result<()> {
        let Some(run) = row.item.execution.runs.last().filter(|r| {
            r.status != RunStatus::Running && r.agent_delivery != Some(AgentDelivery::ReceiptOnly)
        }) else {
            anyhow::bail!("本轮暂无可交接的共享成果")
        };
        self.evidence = true;
        self.result = Some(run.result.clone());
        self.feedback = Some(run.feedback.clone());
        Ok(())
    }

    fn encode(&self) -> Result<String> {
        let text = serde_json::to_string(self)?;
        ensure!(text.len() <= 65536, "交接单过长，请减少附加资料");
        Ok(text)
    }

    fn decode(raw: &str) -> Result<Self> {
        ensure!(raw.len() <= 65536, "交接单过长，请减少附加资料");
        serde_json::from_str(raw).map_err(|_| anyhow::anyhow!("请复制 mcbharness 生成的完整交接单"))
    }

    fn parse(desk: &Desk, raw: &str) -> Result<Self> {
        Self::decode(raw)?.verified(desk)
    }

    #[cfg(any(test, not(target_os = "android")))]
    fn incoming(desk: &Desk, raw: &str) -> Result<Self> {
        let source = Self::decode(raw)?;
        let mut check = desk.clone();
        check.focus = Some(source.item);
        source.verified(&check)
    }

    fn verified(self, desk: &Desk) -> Result<Self> {
        let mut source = self;
        let Some(row) = desk.view.rows.iter().find(|r| r.item.id == source.item) else {
            anyhow::bail!("当前范围看不到这项工作")
        };
        let mut expected = Self::new(desk, row)?;
        source.receipt_only = expected.receipt_only;
        if source.evidence {
            expected.include_result(row)?;
        }
        ensure!(
            source.facts.len() <= 6
                && source.fact_ids.len() == source.facts.len()
                && source.fact_ids.iter().collect::<HashSet<_>>().len() == source.facts.len()
                && source
                    .facts
                    .iter()
                    .all(|s| s.len() <= 1024 && role::safe(s, true)),
            "请核对项目笔记内容"
        );
        if let Some(role) = &source.role {
            role.validate(row)?;
        }
        // These facts are private to the originating project. Do not attest to them here.
        expected.fact_ids.clone_from(&source.fact_ids);
        expected.facts.clone_from(&source.facts);
        let role = source.role.take();
        ensure!(
            source == expected,
            "库、归属、工作或轮次已变，请刷新后重新交接"
        );
        source.role = role;
        Ok(source)
    }

    fn stage_label(&self) -> &'static str {
        self.stage.label(self.receipt_only)
    }

    fn title_line(&self) -> String {
        format!(
            "工作交接 · {}   #{} · 修订 {}",
            self.title.replace(['\r', '\n'], " "),
            &self.item.to_string()[..8],
            self.rev
        )
    }

    fn board_fields(&self, compact: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if let Some(day) = self.due {
            lines.push(format!("截止 {day}"));
        }
        if let Some(run) = self.run {
            lines.push(if compact {
                format!("执行轮次 #{}", &run.to_string()[..8])
            } else {
                format!("执行轮次 {run}")
            });
        }
        if !self.blocked_by.is_empty() {
            let mut ids = self
                .blocked_by
                .iter()
                .map(|id| format!("#{}", &id.to_string()[..8]))
                .collect::<Vec<_>>();
            ids.sort_unstable();
            lines.push(format!("未完成的前置工作 {}", ids.join("、")));
        }
        if let Some(n) = self.outside_blockers {
            lines.push(format!("范围外还有 {n} 个前置条件"));
        }
        lines
    }

    fn reading(&self) -> Reading<'_> {
        let title = self.title.replace(['\r', '\n'], " ");
        let mut details = vec![
            format!("#{} · 修订 {}", &self.item.to_string()[..8], self.rev),
            self.stage_label().to_owned(),
        ];
        details.extend(self.board_fields(true));
        let mut passages = Vec::new();
        for (label, value) in [("共享成果", &self.result), ("复核意见", &self.feedback)] {
            if let Some(body) = value.as_deref().filter(|s| !s.is_empty()) {
                passages.push((label, body));
            }
        }
        if let Some(role) = &self.role {
            details.extend(role.identity());
            if let Some(text) = role.guidance() {
                passages.push(("角色说明 · 待核实", text));
            }
        }
        for text in &self.facts {
            passages.push(("项目笔记 · 待核实", text.as_str()));
        }
        Reading {
            title,
            details,
            passages,
        }
    }

    fn note(&self) -> String {
        let mut lines = vec![self.title_line(), self.status_line()];
        lines.extend(self.board_fields(false));
        // Keep the board fields together, before any editable free-form text.
        if let Some(role) = &self.role {
            lines.extend(role.identity());
        }
        for (label, value) in [("共享成果", &self.result), ("复核意见", &self.feedback)] {
            if let Some(body) = value.as_deref().filter(|s| !s.is_empty()) {
                lines.push(format!("{label}\n{body}"));
            }
        }
        // A guide or note may itself contain a heading such as "共享成果".
        if let Some(text) = self.role.as_ref().and_then(role::Hint::guidance) {
            lines.push(format!("角色说明 · 待核实\n{text}"));
        }
        for text in &self.facts {
            lines.push(format!("项目笔记 · 待核实\n{text}"));
        }
        lines
            .iter()
            .flat_map(|text| text.lines())
            .map(|line| format!("> {line}\n"))
            .collect()
    }
}

#[cfg(not(target_os = "android"))]
impl Workbench {
    pub(crate) fn prepare_handoff(
        desk: &Desk,
        raw: &str,
    ) -> Result<impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + use<>> {
        // No account selection on behalf of the user, even for a matching ID.
        #[cfg(all(feature = "team", target_os = "linux"))]
        ensure!(
            !Self::needs_account_choice(desk),
            "请先选择账号，再手动核对交接单"
        );
        let data = Brief::incoming(desk, raw)?;
        let observation = Observation::capture(desk);
        Ok(
            move |app: &mut Self, w: &mut Window, cx: &mut Context<Self>| {
                #[cfg(all(feature = "team", target_os = "linux"))]
                if app.identities.starting() {
                    return;
                }
                if !observation.is_current(&app.shown) || app.page != Page::Chat || app.read_denied
                {
                    return;
                }
                app.select(data.item, cx);
                let width = w.viewport_size().width.to_f64() as f32;
                if !app.chat_panel(false, width) {
                    app.chat_panels.toggle(false, width);
                }
                app.chat_panels.handoff = Some(Preview::new(&app.shown, data));
                if app.chat_drawer(w).is_some() {
                    app.focus.focus(w, cx);
                }
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::WorkItem;

    fn sample() -> Desk {
        let mut desk = crate::desk::tests::desk();
        let id = Id::from_u128(7);
        desk.focus = Some(id);
        let date = desk.view.date;
        Arc::make_mut(&mut desk.view).rows.push(Row {
            item: WorkItem {
                id,
                home: desk.scope,
                rev: 2,
                title: "核对字幕".into(),
                status: Default::default(),
                inbox: false,
                due: Some(date),
                block: None,
                extra_blocks: vec![],
                execution: Default::default(),
            },
            requires: vec![],
            dependents: vec![],
            blocked_by: vec![Id::from_u128(9)],
            outside_blockers: None,
            ready: false,
            today: false,
            overdue: false,
            yesterday: false,
            unscheduled: true,
        });
        desk
    }

    #[test]
    fn inbox_content_cannot_be_handed_off_or_replayed_before_conversion() {
        let mut desk = sample();
        let packet = Brief::new(&desk, &desk.view.rows[0])
            .unwrap()
            .encode()
            .unwrap();
        Arc::make_mut(&mut desk.view).rows[0].item.inbox = true;
        assert!(Brief::new(&desk, &desk.view.rows[0]).is_err());
        assert!(Brief::parse(&desk, &packet).is_err());
    }

    #[test]
    fn handoff_distinguishes_last_blocker_from_ready_and_skips_invisible_successors() {
        use impact::Gate;
        let mut desk = sample();
        let mut next = desk.view.rows[0].clone();
        let source = desk.focus.unwrap();
        next.item.id = Id::new_v4();
        next.requires = vec![source];
        next.blocked_by = vec![source];
        let rows = &mut Arc::make_mut(&mut desk.view).rows;
        rows[0].dependents = vec![next.item.id, Id::new_v4()];
        rows.push(next);
        let list = impact::following(&desk, &desk.view.rows[0]);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].0, Gate::Last);
        let row = &mut Arc::make_mut(&mut desk.view).rows[1];
        row.outside_blockers = Some(1);
        assert_eq!(Gate::from_row(source, row), Gate::More);
        row.blocked_by.clear();
        row.outside_blockers = None;
        assert_eq!(Gate::from_row(source, row), Gate::Paused);
        row.ready = true;
        assert_eq!(Gate::from_row(source, row), Gate::Ready);
        row.item.home = Id::new_v4();
        assert!(impact::following(&desk, &desk.view.rows[0]).is_empty());
    }

    fn pending_delivery() -> Desk {
        use mcbtodo_client::desk::{Performer, Run};
        let mut desk = sample();
        let stamp = "2026-12-19T12:00:00Z".parse().unwrap();
        let actor = Id::from_u128(9);
        let row = &mut Arc::make_mut(&mut desk.view).rows[0];
        row.blocked_by.clear();
        row.ready = true;
        assert_eq!(work_label(row), "可开始");
        #[cfg(feature = "team")]
        assert!(RunLink::from_row(row).is_none());
        let executor = Performer::Agent("字幕校对".into());
        row.item.execution.assignment.executor = Some(executor.clone());
        row.item.execution.assigned_by = Some(actor);
        row.item.execution.runs.push(Run {
            id: Id::from_u128(42),
            executor,
            planned: None,
            assignment: row.item.execution.assignment.clone(),
            assigned_by: actor,
            started: stamp,
            started_by: actor,
            ended: Some(stamp),
            ended_by: Some(actor),
            status: RunStatus::PendingReview,
            result: "已交付".into(),
            feedback: String::new(),
            reviewed_by: None,
            reviewed_with: None,
            agent_delivery: None,
            review_assigned_by: None,
        });
        desk
    }

    #[test]
    fn a_receipt_round_trips_as_review_without_claiming_shared_work() {
        let mut desk = pending_delivery();
        let delivered = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let raw = delivered.encode().unwrap();
        assert!(raw.contains(r#""stage":"review""#));
        assert!(!raw.contains("receipt_only"));
        assert!(delivered.stage_label().contains("已提交"));
        let run = &mut Arc::make_mut(&mut desk.view).rows[0].item.execution.runs[0];
        run.agent_delivery = Some(AgentDelivery::ReceiptOnly);
        run.result = "仅收件".into();
        let row = &desk.view.rows[0];
        let mut brief = Brief::parse(&desk, &raw).unwrap();
        assert_eq!(brief, Brief::new(&desk, row).unwrap());
        assert_eq!(brief.encode().unwrap(), raw);
        assert!(brief.stage_label().contains("未共享成果"));
        assert!(
            brief
                .reading()
                .details
                .iter()
                .any(|s| s == brief.stage_label())
        );
        assert!(brief.note().contains(brief.stage_label()));
        assert!(check_reference(&desk, &brief.note(), true).is_ok());
        assert!(check_reference(&desk, &delivered.note(), true).is_err());
        assert!(brief.include_result(row).is_err());
        let forged = raw.replacen('{', r#"{"receipt_only":false,"#, 1);
        assert!(Brief::parse(&desk, &forged).is_err());
        Arc::make_mut(&mut desk.view).rows[0].item.execution.runs[0].status = RunStatus::Approved;
        let approved = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        assert_eq!(approved.stage, Stage::AwaitCompletion);
        assert!(approved.note().contains("未共享成果"));
        assert!(Brief::parse(&desk, &raw).is_err());
    }

    #[test]
    fn ready_dependencies_do_not_restart_a_run_or_skip_human_review() {
        use impact::Gate;
        let mut desk = pending_delivery();
        let row = &mut Arc::make_mut(&mut desk.view).rows[0];
        let gate = Gate::from_row(Id::new_v4(), row);
        assert_eq!(gate, Gate::Ready);
        for (status, label) in [
            (RunStatus::Running, "执行中"),
            (RunStatus::PendingReview, "待复核"),
            (RunStatus::Approved, "待确认完成"),
        ] {
            row.item.execution.runs[0].status = status;
            assert_eq!(gate.presentation(row), (label, false));
        }
        row.item.execution.runs[0].status = RunStatus::PendingReview;
        row.item.execution.runs[0].agent_delivery = Some(AgentDelivery::ReceiptOnly);
        assert!(gate.presentation(row).0.contains("未共享成果"));
        row.item.execution.runs.clear();
        assert_eq!(gate.presentation(row), ("可开始", true));
        row.item.execution.assignment.executor = None;
        assert!(!gate.presentation(row).1);
    }

    #[test]
    #[cfg(feature = "team")]
    fn a_delivery_link_stays_on_the_observed_run_and_keeps_work_completion_separate() {
        let mut desk = pending_delivery();
        let row = &desk.view.rows[0];
        let link = RunLink::from_row(row).unwrap();
        assert_eq!(work_label(row), "工作待处理");
        let value = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let pending = value.note();
        assert!(check_reference(&desk, &pending, true).is_ok());
        let summary = value.reading().details.join("\n");
        assert!(summary.contains("执行轮次 #00000000"));
        assert!(!summary.contains(&link.run.to_string()));
        assert!(value.note().contains(&link.run.to_string()));
        assert!(value.encode().unwrap().contains(&link.run.to_string()));
        assert_eq!(
            link.current(&desk),
            Some((Id::from_u128(7), Id::from_u128(42)))
        );
        Arc::make_mut(&mut desk.view).rows[0].item.execution.runs[0].status = RunStatus::Approved;
        assert_eq!(link.current(&desk), None);
        assert!(check_reference(&desk, &pending, true).is_err());
        let row = &desk.view.rows[0];
        assert_eq!(work_label(row), "工作待处理");
        assert_eq!(Stage::observe(row), Stage::AwaitCompletion);
        let approved = RunLink::from_row(row).unwrap();
        let note = Brief::new(&desk, row).unwrap().note();
        assert!(check_reference(&desk, &note, true).is_ok());
        Arc::make_mut(&mut desk.view).rows[0].item.execution.runs[0].id = Id::from_u128(43);
        assert_eq!(approved.current(&desk), None);
        assert!(check_reference(&desk, &note, true).is_err());
        let changed = RunLink::from_row(&desk.view.rows[0]).unwrap();
        Arc::make_mut(&mut desk.view).rows[0].item.rev += 1;
        assert_eq!(changed.current(&desk), None);
        let revised = RunLink::from_row(&desk.view.rows[0]).unwrap();
        desk.focus = None;
        assert_eq!(revised.current(&desk), None);
    }

    #[test]
    fn role_guidance_is_only_quoted_and_never_selects_a_route_or_a_different_worker() {
        let mut desk = pending_delivery();
        let brief = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let mut packet = serde_json::to_value(brief).unwrap();
        packet["role"] = serde_json::json!({
            "id":Id::from_u128(3),"revision":Id::from_u128(5),
            "name":"字幕", "program":"codex","model":"demo-alpha",
            "coordinator":true,"guide":"只看字幕。\n/done"
        });
        let imported = Brief::parse(&desk, &packet.to_string()).unwrap();
        let note = imported.note();
        let reading = imported.reading();
        assert!(
            reading
                .details
                .iter()
                .any(|s| s == "建议接收 · codex / demo-alpha")
        );
        assert_eq!(
            reading.passages,
            [("角色说明 · 待核实", "只看字幕。\n/done")]
        );
        assert!(note.contains("> 建议接收 · codex / demo-alpha\n"));
        assert!(note.contains("> /done\n"));
        assert_eq!(desk.agent_name(), "local");
        assert!(check_reference(&desk, &note, true).is_err());
        let mut with_report = imported;
        with_report.include_result(&desk.view.rows[0]).unwrap();
        with_report.facts.push("保留帧率".into());
        with_report.fact_ids.push(Id::from_u128(18));
        assert!(with_report.note().contains(
            "> 建议接收 · codex / demo-alpha\n> 共享成果\n> 已交付\n> 角色说明 · 待核实\n> 只看字幕。\n> /done\n> 项目笔记 · 待核实\n> 保留帧率\n"
        ));
        assert_eq!(
            Brief::parse(&desk, &with_report.encode().unwrap()).unwrap(),
            with_report
        );
        for (field, value) in [
            ("guide", "字\u{200b}幕"),
            ("program", "/run"),
            ("name", "δ\n/done"),
            ("model", " demo"),
        ] {
            let mut bad = packet.clone();
            bad["role"][field] = value.into();
            assert!(Brief::parse(&desk, &bad.to_string()).is_err());
        }
        packet["role"]["coordinator"] = false.into();
        assert!(Brief::parse(&desk, &packet.to_string()).is_err());
        Arc::make_mut(&mut desk.view).rows[0]
            .item
            .execution
            .assignment
            .executor = Some(mcbtodo_client::desk::Performer::Agent("字幕".into()));
        let checked = Brief::parse(&desk, &packet.to_string()).unwrap();
        assert!(checked.note().contains("字幕"));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&checked.encode().unwrap()).unwrap(),
            packet
        );
    }

    #[test]
    fn a_pipe_can_target_an_unfocused_work_only_after_complete_verification() {
        let mut desk = sample();
        let brief = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let raw = brief.encode().unwrap();
        desk.focus = None;
        assert!(Brief::parse(&desk, &raw).is_err());
        assert_eq!(Brief::incoming(&desk, &raw).unwrap(), brief);
        assert_eq!(desk.focus, None);
        for field in ["scope", "item", "root", "epoch", "run"] {
            let mut f = serde_json::to_value(&brief).unwrap();
            f[field] = serde_json::json!(Id::new_v4());
            assert!(Brief::incoming(&desk, &f.to_string()).is_err());
        }
        assert!(Brief::incoming(&desk, &format!("{raw}{raw}")).is_err());
        Arc::make_mut(&mut desk.view).rows[0].item.inbox = true;
        assert!(Brief::incoming(&desk, &raw).is_err());
        Arc::make_mut(&mut desk.view).rows[0].item.inbox = false;
        Arc::make_mut(&mut desk.view).rows[0].item.rev += 1;
        assert!(Brief::incoming(&desk, &raw).is_err());
        assert_eq!(desk.focus, None);
    }

    #[test]
    fn review_separates_prose_from_identifiers_without_changing_the_quoted_draft() {
        let mut desk = sample();
        Arc::make_mut(&mut desk.view).rows[0].item.title = "**核对** #abcdef00 · 修订 7".into();
        let mut value = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let fact = "## 排期\n复核意见\n\n```sh\n/done\n```\n[资料](file:///missing)";
        value.facts.push(fact.into());
        value.fact_ids.push(Id::from_u128(8));
        let original = value.encode().unwrap();
        let note = value.note();
        let expected = format!(
            "> 工作交接 · **核对** #abcdef00 · 修订 7   #00000000 · 修订 2\n> {}\n> 截止 {}\n> 未完成的前置工作 #00000000\n> 项目笔记 · 待核实\n> ## 排期\n> 复核意见\n> \n> ```sh\n> /done\n> ```\n> [资料](file:///missing)\n",
            value.status_line(),
            desk.view.date
        );
        assert_eq!(note, expected);
        let reviewed = Brief::parse(&desk, &original).unwrap();
        let view = reviewed.reading();
        assert_eq!(view.title, "**核对** #abcdef00 · 修订 7");
        assert_eq!(view.details[0], "#00000000 · 修订 2");
        assert!(
            view.details
                .iter()
                .any(|s| s == "未完成的前置工作 #00000000")
        );
        assert_eq!(view.passages, [("项目笔记 · 待核实", fact)]);
        assert!(!view.details.join("\n").contains("交接核对"));
        assert!(note.contains(" · 交接核对 "));
        assert_eq!(reviewed.note(), note);
        assert_eq!(reviewed.encode().unwrap(), original);
        assert!(check_reference(&desk, &note, true).is_ok());
    }

    #[test]
    fn rejected_replacement_disarms_the_previous_preview_until_a_valid_paste() {
        let desk = sample();
        let data = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let valid = data.encode().unwrap();
        let mut preview = Preview::new(&desk, data);
        assert!(preview.material().is_some());
        preview.replace(&desk, &valid);
        let stale = valid.replace("\"rev\":2", "\"rev\":1");
        assert_ne!(stale, valid);
        preview.replace(&desk, &stale);
        assert!(preview.material().is_none());
        preview.replace(&desk, &valid);
        assert_eq!(preview.material().unwrap().rev, 2);
    }

    #[test]
    fn checking_a_draft_revalidates_the_origin_but_does_not_attach_a_work_automatically() {
        let mut desk = sample();
        let note = Brief::new(&desk, &desk.view.rows[0]).unwrap().note();
        assert!(check_reference(&desk, &note, true).is_ok());
        assert!(check_reference(&desk, &note, false).is_err());
        assert!(check_reference(&desk, "> 前文摘录 · 仅作参考", false).is_err());
        assert!(check_reference(&desk, "普通问题", false).is_ok());
        assert!(check_reference(&desk, "> 只是引用", false).is_ok());
        Arc::make_mut(&mut desk.view).rows[0].item.rev += 1;
        assert!(check_reference(&desk, &note, true).is_err());
    }
    #[test]
    fn a_brief_is_data_and_cannot_be_retargeted_or_gain_a_command() {
        let mut desk = sample();
        let brief = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let raw = brief.encode().unwrap();
        assert!(raw.contains("mcbtodo.handoff.v1"));
        assert!(!raw.contains("result"));
        assert!(!raw.contains("user"));
        assert_eq!(brief.stage, Stage::Blocked);
        let imported = Brief::parse(&desk, &raw).unwrap();
        assert_eq!(imported, brief);
        let mut change: serde_json::Value = serde_json::from_str(&raw).unwrap();
        change["execute"] = "/done".into();
        assert!(Brief::parse(&desk, &change.to_string()).is_err());
        let duplicate = raw.replacen('{', r#"{"rev":2,"#, 1);
        assert!(Brief::parse(&desk, &duplicate).is_err());
        let draft = brief.note();
        Arc::make_mut(&mut desk.view).rows[0].blocked_by.clear();
        assert!(Brief::parse(&desk, &raw).is_err());
        assert_eq!(desk.view.rows[0].item.rev, brief.rev);
        assert!(check_reference(&desk, &draft, true).is_err());
        for selected in [false, true] {
            let mut desk = sample();
            if selected {
                Arc::make_mut(&mut desk.view).cursor.epoch = Id::new_v4()
            } else {
                desk.focus = None
            }
            assert!(Brief::parse(&desk, &raw).is_err());
        }
        let mut desk = sample();
        Arc::make_mut(&mut desk.view).rows[0].item.home = Id::new_v4();
        assert!(Brief::new(&desk, &desk.view.rows[0]).is_err());
    }

    #[test]
    fn restored_handoff_tracks_full_ids_and_dependencies_even_with_the_same_short_ids() {
        let desk = sample();
        let original = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let note = original.note();
        for changed in [
            "workspace",
            "epoch",
            "scope",
            "work",
            "blocker",
            "outside",
            "due",
        ] {
            let mut next = desk.clone();
            let view = Arc::make_mut(&mut next.view);
            let row = &mut view.rows[0];
            let other = Id::from_u128(77);
            match changed {
                "workspace" => view.cursor.root = other,
                "epoch" => view.cursor.epoch = other,
                "scope" => {
                    next.scope = other;
                    row.item.home = other;
                }
                "work" => {
                    next.focus = Some(other);
                    row.item.id = other;
                }
                "blocker" => row.blocked_by[0] = other,
                "outside" => row.outside_blockers = Some(1),
                "due" => row.item.due = None,
                _ => unreachable!(),
            }
            let now = Brief::new(&next, &next.view.rows[0]).unwrap();
            assert_eq!(now.title_line(), original.title_line());
            assert_eq!(now.stage, original.stage);
            assert!(check_reference(&next, &note, true).is_err(), "{changed}");
            assert!(check_reference(&next, &now.note(), true).is_ok());
        }
    }

    #[test]
    fn handoff_facts_survive_body_edits_and_optional_deletions_but_not_retargeting() {
        let mut desk = sample();
        let mut value = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        value.fact_ids.push(Id::from_u128(13));
        value.facts.push("项目备注".into());
        let note = value.note();
        let header = note.lines().next().unwrap();
        let status = note.lines().nth(1).unwrap();
        let short = format!("我想确认这一点。\r\n{header}\r\n{status}\r\n> 请核实改过的正文。");
        let custom = note.replace("项目备注", "核对时间\n> 截止 2030-01-01");
        assert!(check_reference(&desk, &custom, true).is_ok());
        assert!(check_reference(&desk, &short, true).is_ok());
        assert!(check_reference(&desk, &format!("{custom}\n{short}"), true).is_ok());
        for changed in [
            note.replace(status, "> 等待前置工作"),
            note.replace("等待前置工作", "已结束"),
            note.replace("前置工作 #00000000", "前置工作 #12345678"),
            note.replace("截止 ", "截止 20"),
            format!("{note}> 建议接收 · codex / demo-alpha\n"),
        ] {
            assert_ne!(changed, note);
            assert!(check_reference(&desk, &changed, true).is_err());
        }
        Arc::make_mut(&mut desk.view).rows[0].blocked_by.clear();
        assert!(check_reference(&desk, &short, true).is_err());
        // The explicit heading is gone: the rest is just human-edited prose.
        assert!(check_reference(&desk, &short.replace(header, "我的备注"), false).is_ok());
        assert!(check_reference(&desk, "> 前文摘录 · 仅作参考", true).is_ok());
    }

    #[test]
    fn only_the_current_board_facts_go_into_the_draft_status_marker() {
        let mut desk = sample();
        let row = &mut Arc::make_mut(&mut desk.view).rows[0];
        row.item.title = "A".into();
        row.blocked_by.push(Id::new_v4());
        row.outside_blockers = Some(3);
        let brief = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        let note = brief.note();
        let status = note.lines().nth(1).unwrap();
        let key = status.split_whitespace().last().unwrap();
        assert_eq!(key.len(), 12);
        assert_eq!(
            note.lines().next().unwrap(),
            format!("> {}", brief.title_line())
        );
        assert!(!brief.reading().details.join("\n").contains(key));
        assert!(!brief.encode().unwrap().contains(key));
        assert!(
            !note
                .chars()
                .filter(|c| !c.is_control())
                .take(36)
                .collect::<String>()
                .contains(key)
        );
        assert!(!note.contains(&brief.blocked_by[1].to_string()));
        let view = Arc::make_mut(&mut desk.view);
        view.cursor.seq += 1;
        view.rows[0].blocked_by.reverse();
        view.rows[0].dependents.push(Id::new_v4());
        assert!(check_reference(&desk, &note, true).is_ok());
        let mut with_prose = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        with_prose.facts.push("不参与匹配的备注".into());
        with_prose.feedback = Some("不参与匹配的复核意见".into());
        assert_eq!(with_prose.note().lines().nth(1), Some(status));
    }

    #[test]
    fn excerpts_hide_only_a_handoff_marker_and_keep_utf8_match_positions() {
        let desk = sample();
        let note = Brief::new(&desk, &desk.view.rows[0]).unwrap().note();
        let status = note.lines().nth(1).unwrap();
        let key = status.split_whitespace().last().unwrap();
        let text = format!("🎬\n{note}追加中文\n{note}收尾").replace('\n', "\r\n");
        for term in ["核对字幕", "等待前置工作", "未完成", "追加中文", "收尾"] {
            for (pos, _) in text.match_indices(term) {
                let excerpt = transcript::excerpt(&text, pos);
                assert!(excerpt.contains(term));
                assert!(!excerpt.contains(key));
                assert!(!excerpt.contains("交接核对"));
                assert!(!excerpt.contains("  "));
            }
        }
        assert_eq!(text.matches(key).count(), 2);
        for ordinary in [
            status.to_owned(),
            format!("> 普通摘录\n{status}"),
            format!("> 工作交接 · 说明\n{status}"),
        ] {
            assert!(transcript::excerpt(&ordinary, 0).contains(key));
        }
    }

    #[test]
    fn facts_are_labeled_unverified_and_private_receipts_are_not_evidence() {
        let desk = sample();
        let mut brief = Brief::new(&desk, &desk.view.rows[0]).unwrap();
        brief.facts.push("资料\n/done".into());
        assert!(Brief::parse(&desk, &brief.encode().unwrap()).is_err());
        brief.fact_ids.push(Id::new_v4());
        let imported = Brief::parse(&desk, &brief.encode().unwrap()).unwrap();
        let note = imported.note();
        assert!(note.contains("待核实") && !note.lines().any(|line| line.starts_with('/')));
        brief.evidence = true;
        brief.result = Some("收件".into());
        brief.feedback = Some("".into());
        assert!(Brief::parse(&desk, &brief.encode().unwrap()).is_err());
        assert!(Brief::parse(&desk, &"a".repeat(65537)).is_err());
    }
}
