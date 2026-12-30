//! The same receipt rules apply before and after a tab switch.
use super::*;
use std::sync::atomic::Ordering;

/// Display evidence is separate from authorizing any subsequent send.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Outcome {
    Replied,
    ReturnedAfterStop,
    Stopped,
    Check,
}

impl TurnReceipt {
    pub(super) fn outcome(&self) -> Outcome {
        if self.delivered {
            return Outcome::Replied;
        }
        if !self.state.cancel.load(Ordering::Acquire)
            || self.only_here
            || self.plan_unknown
            || self.state.interruption == Some(Interruption::WriteUnconfirmed)
        {
            return Outcome::Check;
        }
        #[cfg(feature = "team")]
        if self.state.timing.is_some() {
            return Outcome::Check;
        }
        match self.state.progress {
            QuestionProgress::Received => Outcome::ReturnedAfterStop,
            QuestionProgress::NotSent => Outcome::Stopped,
            QuestionProgress::Unknown
                if self.state.interruption == Some(Interruption::InterruptConfirmed) =>
            {
                Outcome::Stopped
            }
            QuestionProgress::Unknown => Outcome::Check,
        }
    }

    pub(super) fn complete(
        sent: &Submission,
        live: &LiveReply,
        desk: &Desk,
        turn: TurnState,
        failed: bool,
        plan_unknown: bool,
    ) -> Self {
        let only_here = desk.conversation_warning().is_some();
        #[cfg(target_os = "linux")]
        let turn = {
            let mut state = turn;
            state.settle_files(plan_unknown);
            state
        };
        let prompt = (turn.can_recover(plan_unknown)
            || failed
            || only_here
            || turn.progress == QuestionProgress::Unknown)
            .then(|| sent.recovery_prompt(&live.prompt));
        let copy_text = if (only_here || plan_unknown || failed)
            && turn.progress == QuestionProgress::Received
        {
            Self::copy_for(&sent.recovery_prompt(&live.prompt), desk.question_reply())
        } else {
            None
        };
        let mut receipt = Self {
            id: live.id,
            delivered: false,
            prompt,
            only_here,
            plan_unknown,
            copy_text,
            state: turn,
        };
        receipt.delivered = receipt.settled(desk, !failed).1;
        receipt
    }

    pub(super) fn settled(&self, desk: &Desk, success: bool) -> (Id, bool) {
        (
            self.id,
            success
                && !self.needs_check()
                && self.state.progress == QuestionProgress::Received
                && !self.state.cancel.load(Ordering::Acquire)
                && desk.write_status() == WriteStatus::Ready
                && desk.question_reply().is_some(),
        )
    }
}
