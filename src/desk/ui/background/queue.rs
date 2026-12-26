//! A work contributes at most one current attempt. A separate projection keeps
//! the last Agent attempt, even after reassignment to a person.
use super::*;
use crate::desk::ui::inspect::TeamPanel;
use std::collections::HashSet;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum SourceView {
    #[default]
    Scope,
    Agents,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Segment {
    #[default]
    All,
    Mine,
    Live,
    Review,
    Attention,
    #[cfg(target_os = "linux")]
    Device,
    Done,
}

#[derive(Clone, Copy)]
pub(super) struct Entry<'a> {
    pub row: &'a Row,
    pub run: &'a Run,
    pub number: usize,
    pub mine: bool,
    #[cfg(target_os = "linux")]
    pub device: Option<Evidence>,
}

impl Entry<'_> {
    pub fn key(&self) -> RunKey {
        (self.row.item.id, self.run.id)
    }

    pub fn accepts(&self, segment: Segment) -> bool {
        match segment {
            Segment::All => true,
            Segment::Mine => self.mine,
            Segment::Live => self.run.status == RunStatus::Running,
            Segment::Review => self.run.status == RunStatus::PendingReview,
            Segment::Attention => matches!(
                self.run.status,
                RunStatus::Failed | RunStatus::Stopped | RunStatus::Returned
            ),
            #[cfg(target_os = "linux")]
            Segment::Device => matches!(
                self.device,
                Some(
                    Evidence::Known(BackgroundState::ResultSaved | BackgroundState::Interrupted)
                        | Evidence::Unavailable
                )
            ),
            Segment::Done => self.run.status == RunStatus::Approved,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Viewer {
    user: Id,
    scope: Id,
    write: bool,
}

impl Viewer {
    pub fn at(desk: &Desk) -> Self {
        Self {
            user: desk.user_id(),
            scope: desk.scope,
            write: desk.can_write_work(),
        }
    }

    fn assigned(&self, r: &Row) -> bool {
        TeamPanel::my_review(r, self.user, self.scope, self.write)
    }

    pub fn count(self, rows: &[Row]) -> usize {
        rows.iter()
            .filter(|r| self.assigned(r))
            .map(|r| r.item.id)
            .collect::<HashSet<_>>()
            .len()
    }

    pub fn entries(self, rows: &[Row], source: SourceView) -> Vec<Entry<'_>> {
        let mut seen = HashSet::new();
        let mut entries: Vec<_> = rows
            .iter()
            .filter_map(|row| {
                if row.item.inbox || !seen.insert(row.item.id) {
                    return None;
                }
                let (index, run) =
                    row.item
                        .execution
                        .runs
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, run)| {
                            source == SourceView::Scope
                                || matches!(run.executor, Performer::Agent(_))
                        })?;
                Some(Entry {
                    row,
                    run,
                    number: index + 1,
                    mine: source == SourceView::Scope && self.assigned(row),
                    #[cfg(target_os = "linux")]
                    device: None,
                })
            })
            .collect();
        if source == SourceView::Scope {
            entries.sort_by_key(|entry| {
                let work = &entry.row.item;
                let run = entry.run;
                let rank = match run.status {
                    _ if entry.mine => 0,
                    RunStatus::Running => 1,
                    RunStatus::PendingReview => 2,
                    RunStatus::Returned | RunStatus::Failed | RunStatus::Stopped => 3,
                    RunStatus::Approved => 4,
                };
                (
                    rank,
                    work.due.is_none(),
                    work.due,
                    run.ended.unwrap_or(run.started),
                    entry.key(),
                )
            });
        } else {
            entries.sort_by_key(|e| {
                (
                    e.run.status != RunStatus::Running,
                    std::cmp::Reverse(e.run.started),
                    e.key(),
                )
            });
        }
        entries
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::{
        desk::{Assignment, Execution},
        model::{WorkItemStatus, workspace::WorkItem},
    };

    fn viewer() -> Viewer {
        Viewer {
            user: Id::from_u128(7),
            scope: Id::from_u128(15),
            write: true,
        }
    }

    fn example(id: u128, reviewer: Option<Performer>) -> Row {
        let actor = viewer().user;
        let assignment = Assignment {
            executor: Some(Performer::Me),
            reviewer,
            observers: Vec::new(),
        };
        let stamp = "2026-12-24T12:00:00Z".parse().unwrap();
        let run = Run {
            id: Id::from_u128(27),
            executor: Performer::Me,
            planned: None,
            assignment: assignment.clone(),
            assigned_by: actor,
            started: stamp,
            started_by: actor,
            ended: Some(stamp),
            ended_by: Some(actor),
            status: RunStatus::PendingReview,
            result: "共享材料".into(),
            feedback: String::new(),
            reviewed_by: None,
            reviewed_with: None,
            agent_delivery: None,
            review_assigned_by: None,
        };
        Row {
            item: WorkItem {
                id: Id::from_u128(id),
                home: viewer().scope,
                rev: 1,
                title: "同名工作".into(),
                status: WorkItemStatus::Completed,
                inbox: false,
                block: None,
                due: None,
                extra_blocks: vec![],
                execution: Execution {
                    assignment,
                    assigned_by: Some(actor),
                    runs: vec![run],
                },
            },
            requires: vec![],
            dependents: vec![],
            blocked_by: vec![],
            outside_blockers: None,
            ready: false,
            today: false,
            overdue: false,
            yesterday: false,
            unscheduled: false,
        }
    }

    #[test]
    fn completion_and_return_only_describe_visible_direct_successors() {
        use crate::desk::ui::weekly::consequences;
        let mut parent = example(1, Some(Performer::Me));
        let mut child = example(2, None);
        let mut other = example(3, None);
        child.item.title = "发出通知".into();
        child.item.execution.assignment.executor = Some(Performer::Member(Id::from_u128(42)));
        other.item.title = "不相关".into();
        child.item.status = WorkItemStatus::Todo;
        child.blocked_by.push(parent.item.id);
        parent.dependents.push(child.item.id);
        let preview = consequences(&[child.clone(), other], &parent, false);
        assert!(
            preview.contains("发出通知 · 将解锁")
                && preview.contains(&Id::from_u128(42).to_string())
                && !preview.contains("不相关")
        );
        child.outside_blockers = Some(1);
        assert!(consequences(&[child.clone()], &parent, false).contains("仍有阻塞"));
        child.outside_blockers = None;
        child.blocked_by.clear();
        child.ready = true;
        let returned = consequences(&[child], &parent, true);
        assert!(returned.contains("当前可执行") && returned.contains("后续不会重新锁定"));
    }

    #[test]
    fn completed_work_can_need_my_review_even_with_duplicate_collects_and_colliding_run_ids() {
        let a = example(1, None);
        let b = example(2, Some(Performer::Member(Id::from_u128(99))));
        let rows = [b, a.clone(), a];
        let view = viewer();
        let entries = view.entries(&rows, SourceView::Scope);
        assert_eq!(entries.len(), 2);
        assert_eq!(view.count(&rows), 1);
        assert_eq!(
            entries.iter().filter(|e| e.accepts(Segment::Mine)).count(),
            1
        );
        assert_eq!(entries[0].key().1, entries[1].key().1);
        assert_ne!(entries[0].key(), entries[1].key());
        assert!(entries[0].mine);
        assert!(!entries[1].mine);
        assert_eq!(
            Viewer {
                write: false,
                ..view
            }
            .count(&rows),
            0
        );
        assert_eq!(
            Viewer {
                scope: Id::from_u128(83),
                ..view
            }
            .count(&rows),
            0
        );
    }

    #[test]
    fn reassignment_uses_the_current_account_without_rewriting_the_historical_actor() {
        let mut row = example(1, Some(Performer::Me));
        let view = viewer();
        row.item.execution.assigned_by = Some(Id::from_u128(93));
        assert_eq!(view.count(std::slice::from_ref(&row)), 0);
        row.item.execution.assignment.reviewer = Some(Performer::Member(view.user));
        assert_eq!(view.count(std::slice::from_ref(&row)), 1);
        row.item.execution.runs[0].status = RunStatus::Approved;
        assert_eq!(view.count(std::slice::from_ref(&row)), 0);
        assert_eq!(row.item.status, WorkItemStatus::Completed);
    }

    #[test]
    fn previous_agent_attempt_never_replaces_a_later_manual_run() {
        let mut row = example(1, None);
        let mut previous = row.item.execution.runs[0].clone();
        previous.id = Id::from_u128(65);
        previous.executor = Performer::Agent("assistant".into());
        previous.status = RunStatus::Returned;
        row.item.execution.runs.insert(0, previous);
        let rows = [row];
        let view = viewer();
        let current = view.entries(&rows, SourceView::Scope)[0];
        let history = view.entries(&rows, SourceView::Agents)[0];
        assert_eq!(current.number, 2);
        assert!(current.mine && current.accepts(Segment::Review));
        assert_eq!(history.number, 1);
        assert!(history.accepts(Segment::Attention));
        assert!(!history.mine && !history.accepts(Segment::Review));
        assert_ne!(current.key(), history.key());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn device_attention_keeps_unreadable_records_separate_from_review_and_shared_failure() {
        let mut active = example(1, None);
        active.item.execution.runs[0].status = RunStatus::Running;
        let rows = [active];
        let mut entry = viewer().entries(&rows, SourceView::Scope)[0];
        for device in [
            Evidence::Unavailable,
            Evidence::Known(BackgroundState::ResultSaved),
            Evidence::Known(BackgroundState::Interrupted),
        ] {
            entry.device = Some(device);
            assert!(entry.accepts(Segment::Device));
            assert!(!entry.accepts(Segment::Attention) && !entry.accepts(Segment::Mine));
        }
        entry.device = Some(Evidence::Untracked);
        assert!(!entry.accepts(Segment::Device));
    }

    #[test]
    fn due_dates_then_waiting_time_then_identity_order_the_queue() {
        let mut rows = [
            example(3, None),
            example(7, None),
            example(2, None),
            example(1, None),
        ];
        for row in &mut rows[1..] {
            row.item.due = Some("2026-12-27".parse().unwrap());
        }
        rows[1].item.execution.runs[0].started = "2026-12-24T10:00:00Z".parse().unwrap();
        rows[1].item.execution.runs[0].ended = Some("2026-12-24T11:00:00Z".parse().unwrap());
        let items: Vec<_> = viewer()
            .entries(&rows, SourceView::Scope)
            .iter()
            .map(|e| e.row.item.id.as_u128())
            .collect();
        assert_eq!(items, [7, 1, 2, 3]);
    }
}
