//! A window owns its unsent text. A turn owns a dispatched message. No implicit retry.
use std::collections::VecDeque;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stage<I> {
    Waiting,
    Accepted(Option<I>),
    Check(Option<I>),
}

pub(super) struct Entry<S, I> {
    pub id: u64,
    pub text: String,
    pub route: S,
    pub stage: Stage<I>,
}

pub(super) struct Waiting<S, I> {
    pub rows: VecDeque<Entry<S, I>>,
    next: u64,
    after: Option<(I, u64)>,
}

impl<S, I> Default for Waiting<S, I> {
    fn default() -> Self {
        Self {
            rows: VecDeque::new(),
            next: 0,
            after: None,
        }
    }
}

pub(super) fn ordinary(text: &str) -> Result<(), &'static str> {
    if text.trim().is_empty() {
        return Err("请填写消息，或撤回这条待发消息。");
    }
    if text.len() > 4096 || text.contains('\0') {
        return Err("待发消息限 4096 个 UTF-8 字节。请分段，原文已保留。");
    }
    if text.trim_start().starts_with('/')
        || text.split_whitespace().next() == Some("--focus")
        || text.lines().any(|s| s.trim_start().starts_with('>'))
    {
        return Err("只可暂存普通问题。请单独核对命令、工作和引用。");
    }
    Ok(())
}

impl<S, I: Copy + Eq> Waiting<S, I> {
    pub fn armed(&self) -> Option<(I, u64)> {
        self.after
    }

    /// Only the first item following this *specific* turn may be armed.
    /// A successful continuation never arms its own successor.
    pub fn arm(&mut self, id: u64, turn: I) -> bool {
        let first = self
            .rows
            .iter()
            .find(|r| r.stage != Stage::Accepted(Some(turn)));
        if self.after.is_some() || first.is_none_or(|r| r.id != id || r.stage != Stage::Waiting) {
            return false;
        }
        self.after = Some((turn, id));
        true
    }

    pub fn disarm(&mut self) {
        self.after = None;
    }

    pub fn continuation(&mut self, turn: I, normal: bool) -> Option<u64> {
        let (expected, id) = self.after.take()?;
        (normal
            && turn == expected
            && self
                .rows
                .front()
                .is_some_and(|r| r.stage == Stage::Waiting && r.id == id))
        .then_some(id)
    }

    pub fn push(&mut self, text: String, route: S) -> Result<(), &'static str> {
        ordinary(&text)?;
        if self.rows.len() >= 20 {
            return Err("已有 20 条待发消息，请先整理。");
        }
        self.next = self.next.checked_add(1).ok_or("本窗口编号已用尽。")?;
        self.rows.push_back(Entry {
            id: self.next,
            text,
            route,
            stage: Stage::Waiting,
        });
        Ok(())
    }

    pub fn find(&self, id: u64) -> Option<&Entry<S, I>> {
        self.rows.iter().find(|r| r.id == id)
    }

    pub fn recovering(&self, turn: I) -> bool {
        self.rows
            .iter()
            .any(|r| r.stage == Stage::Check(Some(turn)))
    }

    pub fn save(&mut self, id: u64, text: String) -> Result<(), &'static str> {
        ordinary(&text)?;
        let row = self
            .rows
            .iter_mut()
            .find(|r| r.id == id && r.stage == Stage::Waiting)
            .ok_or("该条已送交处理，不能覆盖。")?;
        row.text = text;
        self.disarm();
        Ok(())
    }

    pub fn take(&mut self, id: u64, checked: bool) -> Option<Entry<S, I>> {
        let i = self.rows.iter().position(|r| {
            r.id == id
                && matches!(
                    (checked, r.stage),
                    (false, Stage::Waiting) | (true, Stage::Check(_))
                )
        })?;
        self.disarm();
        self.rows.remove(i)
    }

    pub fn first(&mut self, id: u64) {
        if let Some(entry) = self.take(id, false) {
            self.rows.push_front(entry);
        }
    }

    // Only after normal submission has passed its synchronous guards.
    pub fn admit(&mut self, id: u64) -> bool {
        if self
            .rows
            .iter()
            .any(|r| matches!(r.stage, Stage::Accepted(_)))
        {
            return false;
        }
        let Some(entry) = self
            .rows
            .iter_mut()
            .find(|r| r.id == id && r.stage == Stage::Waiting)
        else {
            return false;
        };
        entry.stage = Stage::Accepted(None);
        self.disarm();
        true
    }

    // The window was already polling and the submission hasn't reached the
    // SDK. It must stay editable here, never enter the poll's deferred slot.
    pub fn defer_to_user(&mut self, id: u64) {
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|row| row.id == id && row.stage == Stage::Accepted(None))
        {
            row.stage = Stage::Waiting;
        }
    }

    pub fn started(&mut self, id: u64, turn: Option<I>) {
        if let Some(row) = self
            .rows
            .iter_mut()
            .find(|r| r.id == id && r.stage == Stage::Accepted(None))
        {
            row.stage = turn.map_or(Stage::Check(None), |token| Stage::Accepted(Some(token)));
        }
    }

    pub fn settle(&mut self, turn: I, normal: bool) {
        if let Some(i) = self
            .rows
            .iter()
            .position(|row| row.stage == Stage::Accepted(Some(turn)))
        {
            if normal {
                self.rows.remove(i);
            } else {
                self.rows[i].stage = Stage::Check(Some(turn));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn after_reply_consent_is_single_use_and_bound_to_message_turn_and_order() {
        let mut q = Waiting::<(), u8>::default();
        q.push("first".into(), ()).unwrap();
        q.push("second".into(), ()).unwrap();
        assert!(!q.arm(2, 10));
        assert!(q.arm(1, 10));
        assert_eq!(q.armed(), Some((10, 1)));
        assert_eq!(q.continuation(10, true), Some(1));
        assert_eq!(q.continuation(10, true), None);
        assert_eq!(q.find(1).unwrap().stage, Stage::Waiting);
        assert!(q.arm(1, 11));
        assert_eq!(q.continuation(10, true), None);
        assert_eq!(q.continuation(11, true), None);
        assert!(q.arm(1, 12));
        assert_eq!(q.continuation(12, false), None);
        assert_eq!(q.armed(), None);
        assert!(q.arm(1, 13));
        q.save(1, "changed".into()).unwrap();
        assert_eq!(q.continuation(13, true), None);
        assert!(q.arm(1, 14));
        q.first(2);
        assert_eq!(q.continuation(14, true), None);
        assert!(q.arm(2, 15));
        q.take(2, false);
        assert_eq!(q.continuation(15, true), None);
    }

    #[test]
    fn unknown_prior_attempt_cancels_any_intent_and_keeps_the_outbox() {
        let mut q = Waiting::<(), u8>::default();
        q.push("sent".into(), ()).unwrap();
        q.push("wait".into(), ()).unwrap();
        assert!(q.admit(1));
        q.started(1, Some(9));
        assert!(q.arm(2, 9));
        q.settle(9, false);
        assert_eq!(q.continuation(9, true), None);
        assert_eq!(q.find(2).unwrap().text, "wait");
        assert!(!q.arm(2, 10));
    }

    #[test]
    fn same_text_has_distinct_owners_and_only_one_submission() {
        let mut q = Waiting::default();
        q.push("same".into(), "one").unwrap();
        q.push("same".into(), "two").unwrap();
        q.first(2);
        assert_eq!(q.rows[0].route, "two");
        assert!(q.admit(2));
        assert!(!q.admit(2));
        assert!(!q.admit(1));
        q.started(2, Some(17));
        assert!(q.take(2, true).is_none());
        assert!(q.save(2, "overwrite".into()).is_err());
        q.settle(16, true);
        assert_eq!(q.rows.len(), 2);
        q.settle(17, true);
        q.settle(17, true);
        assert_eq!(q.rows.len(), 1);
        assert_eq!(q.rows[0].route, "one");
        assert_eq!(q.rows[0].stage, Stage::Waiting);
    }

    #[test]
    fn denial_stop_and_unknown_admission_hold_text_without_retry() {
        for token in [None, Some(8)] {
            let mut q = Waiting::default();
            q.push("第一条".into(), ()).unwrap();
            q.push("后续".into(), ()).unwrap();
            q.save(1, "修改内容".into()).unwrap();
            assert!(q.admit(1));
            q.started(1, token);
            q.settle(8, false);
            q.settle(8, true);
            assert_eq!(q.find(1).unwrap().stage, Stage::Check(token));
            assert_eq!(q.recovering(8), token.is_some());
            assert!(!q.recovering(9));
            assert!(q.take(2, true).is_none());
            assert!(!q.admit(1));
            assert!(q.take(1, false).is_none());
            assert_eq!(q.take(1, true).unwrap().text, "修改内容");
            assert!(q.take(1, true).is_none());
            assert_eq!(q.find(2).unwrap().stage, Stage::Waiting);
        }
    }

    #[test]
    fn poll_collision_only_returns_unsent_intents_to_the_editor() {
        let mut q = Waiting::default();
        q.push("原文".into(), 7).unwrap();
        assert!(q.admit(1));
        q.defer_to_user(1);
        assert_eq!(q.find(1).unwrap().stage, Stage::Waiting);
        assert!(q.admit(1));
        q.started(1, Some(8));
        q.defer_to_user(1);
        assert!(!q.admit(1));
        q.settle(8, false);
        q.defer_to_user(1);
        assert!(!q.admit(1));
        assert_eq!(q.find(1).unwrap().text, "原文");
    }

    #[test]
    fn edits_cannot_turn_into_commands_or_disclosures() {
        let mut q: Waiting<(), u8> = Waiting::default();
        let original = "a".repeat(4096);
        q.push(original.clone(), ()).unwrap();
        for bad in [
            " /done",
            "\n/ask --focus",
            "--focus a",
            "x\n> y",
            "\0",
            " ",
            &"字".repeat(1366),
        ] {
            assert!(q.save(1, bad.into()).is_err());
            assert_eq!(q.find(1).unwrap().text, original);
        }
        for _ in 1..20 {
            q.push("ok".into(), ()).unwrap();
        }
        assert!(q.push("full".into(), ()).is_err());
        assert_eq!(q.take(1, false).unwrap().text, original);
    }
}
