//! Adapted from gloridifice/e-agent b5b6c93, MIT, Copyright (c) 2026
//! Koiro(gloridifice). See crates/e-runtime/src/session_activity.rs and
//! crates/e-client/src/activity.rs. A window owns actual SDK handles, so
//! turn identity replaces stream sequence numbers and mount subscriptions.

pub(super) const MAX_ACTORS: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Activity {
    Working,
    Blocked,
    #[cfg(mcb_chat_history)]
    Asking,
    Stopping,
    Finished,
    Failed,
}

impl Activity {
    pub(super) fn active(stopped: bool, approval: Option<u64>) -> Self {
        if stopped {
            Self::Stopping
        } else if approval.is_some() {
            Self::Blocked
        } else {
            Self::Working
        }
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Working => "回复中",
            Self::Blocked => "待批准",
            #[cfg(mcb_chat_history)]
            Self::Asking => "待回答",
            Self::Stopping => "正在停止",
            Self::Finished => "已回复",
            Self::Failed => "需核对",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stopping_supersedes_a_pending_decision() {
        assert_eq!(Activity::active(false, None), Activity::Working);
        assert_eq!(Activity::active(false, Some(4)), Activity::Blocked);
        assert_eq!(Activity::active(true, Some(4)), Activity::Stopping);
    }
}
