//! A gesture replaces one observed appointment. Only the workspace owns the schedule.
use super::*;
use chrono::{DateTime, Utc};

pub(super) struct Edit {
    pub(super) context: Box<DraftContext>,
    pub(super) item: Id,
    pub(super) from: Option<TimeBlock>,
    pub(super) to: Option<TimeBlock>,
}

impl Edit {
    fn replacement(&self, desk: &Desk) -> anyhow::Result<Vec<TimeBlock>> {
        anyhow::ensure!(
            Some(self.item) == desk.focus && *self.context == DraftContext::new(desk),
            "工作或排期已变化，请刷新后重新选择。"
        );
        let row = desk
            .view
            .rows
            .iter()
            .find(|r| r.item.id == self.item)
            .ok_or_else(|| anyhow::anyhow!("工作不在当前范围。"))?;
        anyhow::ensure!(
            row.item.status.is_active() && !row.item.inbox,
            "仅能调整进行中或待办工作的时段。"
        );
        let mut blocks: Vec<_> = row.item.blocks().collect();
        let index = if let Some(from) = self.from {
            let i = blocks
                .iter()
                .position(|b| *b == from)
                .ok_or_else(|| anyhow::anyhow!("原时段已改变，请重新选择。"))?;
            blocks.remove(i);
            i
        } else {
            blocks.len()
        };
        if let Some(next) = self.to {
            anyhow::ensure!(blocks.len() < 32, "同一工作最多安排 32 段时间。");
            anyhow::ensure!(
                blocks
                    .iter()
                    .all(|b| next.end <= b.start || b.end <= next.start),
                "与本工作的另一时段重叠，请调整开始或结束时间。"
            );
            blocks.insert(index, next);
        }
        Ok(blocks)
    }

    pub(super) fn apply(&self, desk: &mut Desk) -> anyhow::Result<()> {
        let blocks = self.replacement(desk)?;
        let cursor = desk.view.cursor.clone();
        if self.context.drafting {
            desk.draft_segment(self.item, &cursor, self.from, self.to)
        } else {
            desk.set_segments(self.item, &cursor, blocks)
        }
    }
}

/// Keep only notification state in memory. On a fresh open, an active block
/// gets one catch-up reminder. Expired and invisible appointments are ignored.
#[derive(Default)]
pub(super) struct Reminders {
    starts: HashMap<(Id, Id, Id, DateTime<Utc>), DateTime<Utc>>,
}

// All windows of one process share notification delivery. A task collected
// in several visible scopes still has a single start time and user.
impl gpui_kit::Global for Reminders {}

pub(super) struct Alert {
    pub(super) local: bool,
    seen: Observation,
    pub(super) text: String,
    until: DateTime<Utc>,
}

impl Alert {
    pub(super) fn current(&self, desk: &Desk) -> bool {
        self.until > Utc::now() && self.seen == Observation::capture(desk)
    }
}

impl Reminders {
    fn due(&mut self, desk: &Desk, now: DateTime<Utc>) -> Vec<(Id, TimeBlock)> {
        self.starts.retain(|_, end| *end > now);
        let mut due = Vec::new();
        for row in &desk.view.rows {
            if row.item.inbox || !row.item.status.is_active() {
                continue;
            }
            for b in row.item.blocks().filter(|b| b.start <= now && now < b.end) {
                let key = (desk.view.cursor.epoch, desk.user_id(), row.item.id, b.start);
                if self.starts.insert(key, b.end).is_none() {
                    due.push((row.item.id, b));
                }
            }
        }
        due
    }
}

impl Workbench {
    pub(super) fn notify_segments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.read_denied {
            self.panels.reminders = Default::default();
            self.segment_alert = None;
            return;
        }
        if self.offline.is_some() || self.shown.write_status() != WriteStatus::Ready {
            return;
        }
        let now = Utc::now();
        if self.panels.reminders.advance(&self.shown, now) {
            self.segment_alert = Some(Alert {
                local: true,
                seen: Observation::capture(&self.shown),
                text: "本窗口的日程提醒已到，点铃铛查看。".into(),
                until: now + chrono::Duration::seconds(15),
            });
            cx.notify();
        }
        let alerts = cx.default_global::<Reminders>().due(&self.shown, now);
        let Some((id, block)) = alerts.first() else {
            return;
        };
        let when = block.start.with_timezone(&self.shown.zone).format("%H:%M");
        let reminder = if alerts.len() == 1 {
            format!("{when} 的工作时段已开始，请查看日程。")
        } else {
            format!("有 {} 个工作时段正在进行，请查看日程。", alerts.len())
        };
        // Lock screens are outside the workspace. Keep titles and IDs private.
        cx.show_system_notification(gpui_kit::SystemNotification {
            tag: format!("mcbtodo-{}", Id::new_v4()).into(),
            title: "mcbtodo · 时段提醒".into(),
            body: reminder.clone().into(),
            actions: vec![],
        });
        window.request_attention();
        if let Some(row) = self.shown.view.rows.iter().find(|r| r.item.id == *id) {
            self.segment_alert = Some(Alert {
                local: false,
                seen: Observation::capture(&self.shown),
                text: if alerts.len() == 1 {
                    format!("时段开始 · {when} · {}", row.item.title)
                } else {
                    reminder
                },
                until: block.end.min(now + chrono::Duration::seconds(15)),
            });
        }
        cx.notify();
    }
}

#[cfg(test)]
pub(super) mod test {
    use super::*;
    use mcbtodo_client::model::{WorkItemStatus, workspace::WorkItem};

    pub(in crate::desk) fn fixture() -> (Desk, TimeBlock, TimeBlock) {
        let mut desk = crate::desk::tests::desk();
        let first = TimeBlock {
            start: "2026-11-01T01:00:00-04:00".parse().unwrap(),
            end: "2026-11-01T01:30:00-04:00".parse().unwrap(),
        };
        let second = TimeBlock {
            start: "2026-11-01T01:00:00-05:00".parse().unwrap(),
            end: "2026-11-01T01:30:00-05:00".parse().unwrap(),
        };
        let id = Id::from_u128(10);
        desk.focus = Some(id);
        let home = desk.scope;
        Arc::make_mut(&mut desk.view).rows.push(Row {
            item: WorkItem {
                id,
                home,
                title: "同一工作".into(),
                rev: 1,
                status: WorkItemStatus::Todo,
                inbox: false,
                due: None,
                block: Some(first),
                extra_blocks: vec![second],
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
        });
        (desk, first, second)
    }

    #[test]
    fn segments_fall_back_clocks_remind_once_each_including_restart_during_a_slot() {
        let (mut desk, a, b) = fixture();
        let mut notices = Reminders::default();
        assert!(
            notices
                .due(&desk, a.start - chrono::Duration::seconds(1))
                .is_empty()
        );
        assert_eq!(notices.due(&desk, a.start).len(), 1);
        assert!(notices.due(&desk, a.start).is_empty());
        assert!(notices.due(&desk, a.end).is_empty());
        assert_eq!(notices.due(&desk, b.start)[0].1, b);
        assert_eq!(
            Reminders::default().due(&desk, b.start + chrono::Duration::seconds(30))[0].1,
            b
        );
        assert!(Reminders::default().due(&desk, b.end).is_empty());
        Arc::make_mut(&mut desk.view).rows[0].item.status = WorkItemStatus::Completed;
        assert!(Reminders::default().due(&desk, b.start).is_empty());
    }

    #[test]
    fn segments_changes_keep_other_slots_and_refuse_stale_or_overlapping_edits() {
        let (mut desk, a, b) = fixture();
        let c = TimeBlock {
            start: b.end,
            end: b.end + chrono::Duration::minutes(17),
        };
        let edit = |from, to| Edit {
            context: Box::new(DraftContext::new(&desk)),
            item: desk.focus.unwrap(),
            from,
            to,
        };
        assert_eq!(edit(Some(b), Some(c)).replacement(&desk).unwrap(), [a, c]);
        assert_eq!(edit(None, Some(c)).replacement(&desk).unwrap(), [a, b, c]);
        assert_eq!(edit(Some(a), None).replacement(&desk).unwrap(), [b]);
        assert!(edit(Some(b), Some(a)).replacement(&desk).is_err());
        assert!(edit(Some(c), Some(a)).replacement(&desk).is_err());
        // A queued draft gesture cannot turn into a direct edit if the
        // mode changes without a workspace revision.
        let mut pending = edit(Some(b), Some(c));
        pending.context.drafting = !desk.drafting();
        assert!(pending.replacement(&desk).is_err());
        let stale = edit(Some(b), None);
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert!(stale.replacement(&desk).is_err());
    }
}
