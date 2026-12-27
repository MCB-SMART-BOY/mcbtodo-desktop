//! The resident supplies one-based locations. Validate them against this
//! preview before either rendering a number or binding a click to a row.
use mcbtodo_client::{
    PlanConflict, PlanIssue, PlanIssueReason,
    model::{Edit, planning::DayPlan},
};

pub fn issue_index(issue: &PlanIssue, plan: &DayPlan, confirming: bool) -> Option<usize> {
    let i = issue.row?.checked_sub(1)?;
    let row = plan.rows.get(i)?;
    (!confirming || row.selected).then_some(i)
}

pub fn issue_label(issue: &PlanIssue, plan: &DayPlan, confirming: bool) -> String {
    use PlanIssueReason::*;
    let text = match issue.reason {
        NoChange => "与原值相同，请调整或跳过。",
        DuplicateField => "同一项工作有重复改动，请只选一种。",
        DuplicateInterval => "同一时段有多处改动，请只保留一处。",
        PartialIntervals => "同一工作的时段请一起勾选或跳过。",
        IntervalChanged => "原时段已发生变化。请跳过此行，按最新日程重新安排。",
        PrerequisiteUnselected => "请同时选中前置项或调整依赖。",
        OutsideScope => "工作或前置项已移出当前范围，请重新拟定计划。",
        EmptySelection => "请至少选一项改动。",
        NotesChanged => "范围资料已变化，请重读后再起草计划。",
        Cycle => "依赖形成环路，请检查前置项。",
        Invalid => "改动不符合当前工作约束，请重新核对。",
        Unavailable => "已保存，请重新打开计划核对。",
        TimezoneChanged => "时区已变化，请重新核对时段。",
        RevisionChanged => "工作已变化，请重新查看或跳过此项。",
        CreatedHistory => "新建工作已有后续事件。",
        CreatedChanged => "新建工作已被修改。",
        CreatedReferenced => "另一份已提交的计划引用了这批工作。",
        CreatedRelations => "新建工作还有本批次以外的关系。",
        CreatedCollected => "新建工作或依赖已经加入集合。",
        Unknown => "暂时无法识别此问题，请重新核对计划。",
    };
    match issue_index(issue, plan, confirming) {
        Some(i) => format!("第 {} 项 · {text}", i + 1),
        None => text.to_owned(),
    }
}

pub fn conflict_row(notice: &PlanConflict, plan: &DayPlan) -> Option<usize> {
    let id = notice.work?;
    let matches = |r: &mcbtodo_client::model::planning::PlanRow| {
        r.selected
            && r.id == id
            && matches!(r.edit, Edit::Schedule { .. } | Edit::Unschedule { .. })
    };
    if let Some(number) = notice.row {
        let i = number.checked_sub(1)?;
        return matches(plan.rows.get(i)?).then_some(i);
    }
    // An unnumbered notice cannot distinguish two appointments of the same work.
    let mut rows = plan.rows.iter().enumerate().filter(|(_, row)| matches(row));
    let (i, _) = rows.next()?;
    rows.next().is_none().then_some(i)
}

pub fn conflict_label(notice: &PlanConflict, plan: &DayPlan) -> String {
    let detail = if notice.hidden {
        "其他范围已占用"
    } else {
        &notice.detail
    };
    match conflict_row(notice, plan) {
        Some(i) => format!("第 {} 项 · 「{}」 · {detail}", i + 1, plan.rows[i].title),
        None => detail.to_owned(),
    }
}
