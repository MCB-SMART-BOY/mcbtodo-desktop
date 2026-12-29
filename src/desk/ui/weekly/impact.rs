use super::*;
use mcbtodo_client::desk::{AgentDelivery, Performer, RunStatus};

fn responsible(row: &Row, review: bool) -> String {
    let e = &row.item.execution;
    let role = if review {
        &e.assignment.reviewer
    } else {
        &e.assignment.executor
    };
    let who = match role {
        Some(Performer::Member(id)) => Some(*id),
        _ => e.assigned_by,
    };
    who.map_or_else(
        || "尚未指派，请管理者分配".into(),
        |id| match role {
            Some(Performer::Person(name)) => format!("{name}（账号 {id} 代记）"),
            Some(Performer::Agent(name)) => format!("Agent {name}（账号 {id} 代记）"),
            _ => format!("账号 {id}"),
        },
    )
}

/// Only describe direct successors in this authorized board snapshot.
/// A historical return cannot establish when or why a successor became ready.
pub(in crate::desk) fn consequences(rows: &[Row], item: &Row, returning: bool) -> String {
    let mut lines = vec![];
    let active = item.item.status.is_active();
    if item
        .item
        .execution
        .runs
        .last()
        .is_some_and(|run| run.agent_delivery == Some(AgentDelivery::ReceiptOnly))
    {
        lines.push("仅有收件回执，尚未共享成果。请核对交付后再复核。".to_string());
    }
    if returning {
        lines.push(format!(
            "退回由{}跟进。{}",
            responsible(item, false),
            if active {
                "工作仍未完成。"
            } else {
                "工作仍已完成，后续不会重新锁定。"
            }
        ));
        if active {
            return lines.join("\n");
        }
    } else {
        lines.push(format!(
            "{} · 完成会解除依赖，复核仍由{}负责。",
            crate::reading::plain(&item.item.title),
            responsible(item, true)
        ));
    }
    lines.push("当前范围内的直接后续（其他范围请另行核对）".into());
    let mut count = 0;
    for r in rows.iter().filter(|r| item.dependents.contains(&r.item.id)) {
        let status = if r.item.inbox {
            "待整理收件"
        } else if !matches!(
            r.item.status,
            mcbtodo_client::model::WorkItemStatus::Todo
                | mcbtodo_client::model::WorkItemStatus::InProgress
        ) {
            inspect::work_status(r.item.status)
        } else if returning && r.ready {
            "当前可执行"
        } else if !returning
            && r.blocked_by == [item.item.id]
            && r.outside_blockers.unwrap_or(0) == 0
        {
            "将解锁"
        } else {
            "仍有阻塞"
        };
        lines.push(format!(
            "{} · {status} · {}",
            crate::reading::plain(&r.item.title),
            responsible(r, false)
        ));
        count += 1;
    }
    if count == 0 {
        lines.push("未发现可见后续。".into());
    }
    lines.join("\n")
}

impl Workbench {
    pub(in crate::desk) fn confirm_before_completion(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(r) = self.selected() else {
            return false;
        };
        let e = &r.item.execution;
        let status = e.runs.last().map(|run| run.status);
        if !r.item.status.is_active()
            || status == Some(RunStatus::Approved)
            || (e.assignment.reviewer.is_none()
                && !matches!(status, Some(RunStatus::PendingReview | RunStatus::Returned)))
        {
            return false;
        }
        let warning = consequences(&self.shown.view.rows, r, false);
        let id = r.item.id;
        if !self
            .weekly
            .seen
            .as_ref()
            .is_some_and(|o| o.same_identity(&self.shown))
        {
            self.weekly = Planner::default();
        }
        self.weekly.seen = Some(Observation::capture(&self.shown));
        self.weekly.display = Some(Display::Finish(id, warning));
        w.focus(&self.focus, cx);
        cx.notify();
        true
    }
}
