//! Window-local SDK requests. A background callback owns only one turn in the
//! window that issued it, even when two windows show the exact same snapshot.
use mcbtodo_client::{
    ClientError,
    desk::Desk,
    model::{Id, workspace::Cursor},
};

use mcbtodo_client::workspace::{FailureReason, OperationEffect, Phase, WorkspaceError};

pub(crate) fn cause(error: &anyhow::Error) -> Option<ClientError> {
    error
        .downcast_ref::<WorkspaceError>()
        .map(|e| e.cause)
        .or_else(|| error.downcast_ref::<ClientError>().copied())
}

fn explanation(error: ClientError) -> &'static str {
    use ClientError::*;
    use FailureReason::*;
    match error {
        Reason(StalePlanProof) => "计划核对凭据已过期，请重新打开计划并核对差异。",
        Reason(StaleVersion) | Conflict => "工作区版本已变化，请刷新后核对改动。",
        Reason(PlanDecided) => "计划已有决定，请查看最新计划和工作记录。",
        Reason(PlanBlocked) => "计划仍有问题，请先处理审阅页中的阻断项。",
        Reason(PlanRequired) => "这项改动需要通过计划审阅。",
        Reason(PlanTimezoneMismatch) => "请切换回原时区后重新核对计划。",
        PermissionDenied => "当前身份没有所需权限，请联系管理者核对授权。",
        Authentication => "登录已失效，请重新登录。",
        RootChanged | ContextMismatch => "工作区或身份已变化，请重新打开并核对。",
        UpgradeRequired => "工作区格式需要升级，请保留原库并核对转换副本。",
        Incompatible => "核心与桌面的协议不匹配，请核对安装版本。",
        Unavailable => "暂时无法连接工作区，请检查服务状态。",
        Timeout => "等待工作区响应超时，请检查连接。",
        InvalidRequest => "请核对输入与当前工作状态。",
        ReceiptUnavailable => "暂时无法核对原回执，请勿重复提交。",
        ReplyTooLarge => "响应超过大小限制，请缩小查看范围。",
        InvalidResponse => "未能核验服务响应，请检查连接与版本。",
        _ => "请核对当前工作区和操作条件。",
    }
}

pub(crate) fn pending_hint(reason: Option<ClientError>) -> &'static str {
    match reason {
        Some(ClientError::Timeout) => "等待响应超时。请保持连接，等待核对原回执，请勿重复提交。",
        Some(ClientError::ReplyTooLarge) => "响应超过大小限制，正在核对原回执，请勿重复提交。",
        Some(ClientError::InvalidResponse) => "未能核验响应，正在核对原回执，请勿重复提交。",
        _ => "正在核对上次操作的回执，请勿重复提交。",
    }
}

pub(crate) fn operation_message(
    phase: Phase,
    cause: ClientError,
    effect: OperationEffect,
) -> String {
    match phase {
        Phase::NotSent => format!("请求未发送。{}", explanation(cause)),
        Phase::Rejected => format!("请求已被拒绝。{}", explanation(cause)),
        Phase::ReadFailed => format!("读取失败。{}", explanation(cause)),
        Phase::Unknown => match effect {
            OperationEffect::Receipt(_) => "写入结果未知，请核对原请求的回执，请勿重复提交。",
            OperationEffect::Plan => "计划变更结果未知，请重新打开计划并核对工作，请勿重复提交。",
            OperationEffect::Administration => {
                "管理操作结果未知，请核对授权和审计记录，请勿重复提交。"
            }
            OperationEffect::ReadOnly => "未能确认读取结果，请刷新工作区。",
        }
        .into(),
    }
}

pub(crate) fn plan_unknown(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<WorkspaceError>()
        .is_some_and(|e| e.recovery() == Some(OperationEffect::Plan))
        || error.is::<mcbtodo_client::desk::UnconfirmedPlan>()
}

#[cfg(feature = "team")]
#[derive(Debug)]
pub(crate) struct FinishFailure(pub anyhow::Error);

#[cfg(feature = "team")]
impl std::fmt::Display for FinishFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("结束记录也需要核对")
    }
}

const CHECK_RESULT: &str = "未能确认操作结果，请先核对当前工作区和输入。";

pub(crate) fn message(error: &anyhow::Error) -> String {
    specific_message(error).unwrap_or_else(|| CHECK_RESULT.into())
}

// Keep actionable errors. An uncertain turn already has a persistent
// receipt with next steps. Repeating the generic warning adds no evidence.
pub(crate) fn with_receipt(
    error: &anyhow::Error,
    progress: Option<mcbtodo_client::desk::QuestionProgress>,
) -> Option<String> {
    if progress == Some(mcbtodo_client::desk::QuestionProgress::Unknown) {
        specific_message(error)
    } else {
        Some(message(error))
    }
}

fn specific_message(error: &anyhow::Error) -> Option<String> {
    let primary = primary_message(error);
    #[cfg(feature = "team")]
    if let Some(finish) = error.downcast_ref::<FinishFailure>() {
        return Some(format!(
            "{}　结束记录也需要核对。{}",
            primary.as_deref().unwrap_or(CHECK_RESULT),
            primary_message(&finish.0)
                .as_deref()
                .unwrap_or(CHECK_RESULT)
        ));
    }
    primary
}

fn primary_message(error: &anyhow::Error) -> Option<String> {
    #[cfg(mcb_chat_history)]
    if let Some(e) = error.downcast_ref::<mcbtodo_client::desk::AgentProcessExit>() {
        return Some(e.to_string());
    }
    #[cfg(mcb_chat_history)]
    if let Some(e) = error.downcast_ref::<mcbtodo_client::desk::ImageUnsupported>() {
        return Some(e.to_string());
    }
    if let Some(e) = error.downcast_ref::<WorkspaceError>() {
        return Some(operation_message(
            e.phase,
            e.reason.map(ClientError::Reason).unwrap_or(e.cause),
            e.effect,
        ));
    }
    if error.is::<mcbtodo_client::desk::UnconfirmedPlan>() {
        return Some(operation_message(
            Phase::Unknown,
            ClientError::InvalidResponse,
            OperationEffect::Plan,
        ));
    }
    cause(error).map(|cause| explanation(cause).into())
}

// Keep private content hidden after a denied read, including through a later
// network error. Only a successful read in this session restores visibility.
pub(crate) fn hide_after_read(hidden: bool, result: &anyhow::Result<bool>) -> bool {
    match result {
        Ok(_) => false,
        Err(error) => {
            hidden
                || matches!(
                    cause(error),
                    Some(
                        ClientError::PermissionDenied
                            | ClientError::Authentication
                            | ClientError::ContextMismatch
                            | ClientError::RootChanged
                    )
                )
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Observation {
    user: Id,
    session: Option<Id>,
    scope: Id,
    cursor: Cursor,
    day: chrono::NaiveDate,
}

impl Observation {
    pub(crate) fn capture(desk: &Desk) -> Self {
        Self {
            user: desk.user_id(),
            session: desk.session_id(),
            scope: desk.scope,
            cursor: desk.view.cursor.clone(),
            day: desk.view.date,
        }
    }

    pub(crate) fn same_identity(&self, desk: &Desk) -> bool {
        self.user == desk.user_id()
            && self.session == desk.session_id()
            && self.cursor.root == desk.view.cursor.root
            && self.cursor.epoch == desk.view.cursor.epoch
    }

    pub(crate) fn is_current(&self, desk: &Desk) -> bool {
        self.same_scope(desk) && self.cursor == desk.view.cursor && self.day == desk.view.date
    }
    pub(crate) fn same_scope(&self, desk: &Desk) -> bool {
        self.same_identity(desk) && self.scope == desk.scope
    }
}

#[derive(PartialEq)]
pub(crate) struct Completion {
    item: Id,
    seen: Observation,
}

impl Completion {
    pub(crate) fn capture(desk: &Desk) -> Option<Self> {
        Some(Self {
            item: desk.focus?,
            seen: Observation::capture(desk),
        })
    }

    fn current(&self, desk: &Desk) -> bool {
        Some(self.item) == desk.focus && self.seen == Observation::capture(desk)
    }

    pub(crate) fn apply(&self, desk: &mut Desk) -> anyhow::Result<()> {
        anyhow::ensure!(self.current(desk), "工作已变化，请重新选择。");
        desk.complete(self.item, &self.seen.cursor)
    }
}

pub(crate) struct Ticket {
    id: Id,
    seen: Observation,
}

impl Ticket {
    pub(crate) fn join_question(&self, shown: &Desk, next: &mut Desk) -> bool {
        let follows = |desk: &Desk| {
            self.seen.same_scope(desk)
                && (desk.view.cursor == self.seen.cursor
                    || desk.view.cursor.seq > self.seen.cursor.seq)
        };
        follows(shown) && follows(next) && next.merge_question_board(shown)
    }

    pub(crate) fn valid(&self, shown: &Desk, next: &Desk) -> bool {
        // A navigation command may change scope or day but never identity.
        self.seen == Observation::capture(shown)
            && self.seen.same_identity(next)
            && next.view.cursor.seq >= self.seen.cursor.seq
    }
}

/// The window retains one immutable observation. Only the issued ticket
/// may replace it. Read-only requests share the same Arc until it changes.
#[derive(Default)]
pub(crate) struct WindowSession {
    active: Option<Id>,
    live_read: Option<Id>,
}

impl WindowSession {
    pub(crate) fn begin(&mut self, shown: &Desk) -> Option<Ticket> {
        if self.active.is_some() {
            return None;
        }
        let ticket = Ticket {
            id: Id::new_v4(),
            seen: Observation::capture(shown),
        };
        self.active = Some(ticket.id);
        Some(ticket)
    }

    pub(crate) fn begin_live_read(&mut self, shown: &Desk) -> Option<Ticket> {
        if self.active.is_none() || self.live_read.is_some() {
            return None;
        }
        let ticket = Ticket {
            id: Id::new_v4(),
            seen: Observation::capture(shown),
        };
        self.live_read = Some(ticket.id);
        Some(ticket)
    }

    pub(crate) fn finish_live_read(&mut self, ticket: &Ticket) -> bool {
        if self.live_read != Some(ticket.id) {
            return false;
        }
        self.live_read = None;
        true
    }

    pub(crate) fn finish(&mut self, ticket: &Ticket) -> bool {
        if self.active != Some(ticket.id) {
            return false;
        }
        self.active = None;
        self.live_read = None;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::workspace::View;

    #[test]
    fn only_an_existing_uncertain_receipt_replaces_the_generic_error() {
        use mcbtodo_client::desk::QuestionProgress::*;
        let unknown = anyhow::anyhow!("opaque local failure");
        assert_eq!(with_receipt(&unknown, Some(Unknown)), None);
        for event in [None, Some(NotSent), Some(Received)] {
            assert_eq!(with_receipt(&unknown, event), Some(message(&unknown)));
        }
        let permission = anyhow::Error::new(ClientError::PermissionDenied);
        assert_eq!(
            with_receipt(&permission, Some(Unknown)),
            Some(message(&permission))
        );
        #[cfg(feature = "team")]
        {
            let finish = unknown.context(FinishFailure(anyhow::anyhow!("later failure")));
            assert!(
                with_receipt(&finish, Some(Unknown))
                    .unwrap()
                    .contains("结束记录")
            );
        }
    }

    #[cfg(mcb_chat_history)]
    #[test]
    fn agent_exit_guidance_is_specific_but_does_not_echo_the_process() {
        use mcbtodo_client::desk::AgentProcessExit;
        for (mode, hint) in [
            (AgentProcessExit::Restricted, "受限环境"),
            (AgentProcessExit::Project, "项目目录"),
        ] {
            let e = anyhow::Error::new(mode).context("private path and secret service");
            let result = message(&e);
            assert!(result.contains(hint));
            assert!(!result.contains("private") && !result.contains("secret"));
            assert!(!result.contains("重发"));
        }
        assert!(!message(&anyhow::anyhow!("private path")).contains("private"));
    }

    fn example() -> Desk {
        let view = View {
            cursor: Cursor {
                root: Id::from_u128(1),
                epoch: Id::from_u128(2),
                seq: 3,
                digest: "seen".into(),
            },
            date: "2026-12-19".parse().unwrap(),
            timezone: "UTC".into(),
            rows: vec![],
        };
        let mut desk = Desk::from_view("socket".into(), "vault".into(), chrono_tz::UTC, None, view);
        desk.focus = Some(Id::from_u128(4));
        desk
    }

    #[test]
    fn completion_is_bound_to_the_observed_item_scope_identity_and_full_cursor() {
        let mut desk = example();
        let action = Completion::capture(&desk).unwrap();
        assert!(action.current(&desk));
        assert_eq!(action.item, Id::from_u128(4));
        desk.focus = Some(Id::from_u128(5));
        assert!(!action.current(&desk));
        desk = example();
        desk.scope = Id::from_u128(6);
        assert!(!action.current(&desk));
        desk = example();
        std::sync::Arc::make_mut(&mut desk.view).cursor.digest = "another".into();
        assert!(!action.current(&desk));
        desk = example();
        let mut other_user = action;
        other_user.seen.user = Id::from_u128(7);
        assert!(!other_user.current(&desk));
        let mut other_session = Completion::capture(&desk).unwrap();
        other_session.seen.session = Some(Id::from_u128(10));
        assert!(!other_session.current(&desk));
        desk.focus = None;
        assert!(Completion::capture(&desk).is_none());
    }

    #[test]
    fn only_ambiguous_writes_offer_the_corresponding_recovery() {
        let receipt = OperationEffect::Receipt(Id::from_u128(32));
        for effect in [
            receipt,
            OperationEffect::Plan,
            OperationEffect::Administration,
        ] {
            let text = |phase| operation_message(phase, ClientError::Timeout, effect);
            assert!(text(Phase::NotSent).contains("未发送"));
            assert!(text(Phase::ReadFailed).contains("读取失败"));
            assert!(text(Phase::Rejected).contains("已被拒绝"));
            for phase in [Phase::NotSent, Phase::ReadFailed, Phase::Rejected] {
                assert!(!text(phase).contains("核对原请求"));
            }
            let label = text(Phase::Unknown);
            assert!(label.contains("请勿重复提交"));
            assert_eq!(label.contains("原请求的回执"), effect == receipt);
            assert_eq!(
                label.contains("核对授权"),
                effect == OperationEffect::Administration
            );
            assert_eq!(
                label.contains("重新打开计划"),
                effect == OperationEffect::Plan
            );
        }
        let stale = ClientError::Reason(FailureReason::StalePlanProof);
        let private = anyhow::Error::new(stale).context("secret /private/path");
        assert!(message(&private).contains("核对差异"));
        assert!(!message(&private).contains("secret"));
        assert!(!message(&anyhow::anyhow!("private")).contains("private"));
    }

    #[test]
    fn only_uncertain_plans_suppress_prompt_recovery() {
        for phase in [
            Phase::Unknown,
            Phase::Rejected,
            Phase::NotSent,
            Phase::ReadFailed,
        ] {
            for effect in [OperationEffect::Plan, OperationEffect::Administration] {
                let error = anyhow::Error::new(WorkspaceError {
                    phase,
                    effect,
                    cause: ClientError::Timeout,
                    code: None,
                    reason: None,
                    request_id: None,
                    scope: None,
                    plan_id: None,
                })
                .context("private /path 计划变更结果未知");
                assert_eq!(
                    plan_unknown(&error),
                    phase == Phase::Unknown && effect == OperationEffect::Plan
                );
                assert!(!message(&error).contains("private"));
            }
        }
    }

    #[test]
    fn restarting_without_a_reason_still_requires_the_original_receipt() {
        for cause in [
            None,
            Some(ClientError::Timeout),
            Some(ClientError::ReplyTooLarge),
            Some(ClientError::InvalidResponse),
        ] {
            let label = pending_hint(cause);
            assert!(label.contains("回执") && label.contains("请勿重复提交"));
            assert_eq!(label.contains("超时"), cause == Some(ClientError::Timeout));
            assert_eq!(
                label.contains("大小限制"),
                cause == Some(ClientError::ReplyTooLarge)
            );
        }
    }

    #[test]
    fn a_transient_disconnect_cannot_restore_a_revoked_view() {
        let denied = Err(anyhow::Error::new(ClientError::PermissionDenied).context("read"));
        let offline = Err(anyhow::Error::new(ClientError::Unavailable));
        assert!(!hide_after_read(false, &offline));
        assert!(hide_after_read(false, &denied));
        assert!(hide_after_read(true, &offline));
        assert!(!hide_after_read(true, &Ok(false)));
    }

    #[test]
    fn two_windows_reject_each_others_results_and_delayed_callbacks() {
        let first = example();
        let second = first.independent_view();
        let mut a = WindowSession::default();
        let mut b = WindowSession::default();
        let ticket_a = a.begin(&first).unwrap();
        assert!(a.begin(&first).is_none());
        let ticket_b = b.begin(&second).unwrap();
        assert!(!a.finish(&ticket_b));
        assert!(!b.finish(&ticket_a));
        assert!(ticket_a.valid(&first, &first));
        assert!(b.finish(&ticket_b));
        assert!(!b.finish(&ticket_b));
        let newer = b.begin(&second).unwrap();
        assert!(!b.finish(&ticket_b));
        assert!(b.finish(&newer));
        assert!(a.finish(&ticket_a));
        let mut stale = first.clone();
        std::sync::Arc::make_mut(&mut stale.view).cursor.seq += 1;
        assert!(!ticket_a.valid(&stale, &first));
        assert!(ticket_a.valid(&first, &stale));
        std::sync::Arc::make_mut(&mut stale.view).cursor.epoch = Id::from_u128(8);
        assert!(!ticket_a.valid(&first, &stale));
        let mut foreign = ticket_a;
        foreign.seen.user = Id::from_u128(9);
        assert!(!foreign.valid(&first, &first));
    }

    #[test]
    fn live_reads_are_single_flight_and_cannot_overwrite_a_finished_turn() {
        let mut shown = example();
        let mut session = WindowSession::default();
        assert!(session.begin_live_read(&shown).is_none());
        let turn = session.begin(&shown).unwrap();
        let read = session.begin_live_read(&shown).unwrap();
        assert!(session.begin_live_read(&shown).is_none());
        assert!(!session.finish(&read));
        assert!(session.finish_live_read(&read));
        let mut next = shown.clone();
        std::sync::Arc::make_mut(&mut shown.view).cursor.seq += 1;
        assert!(!turn.valid(&shown, &next));
        assert!(turn.join_question(&shown, &mut next));
        assert_eq!(next.view.cursor, shown.view.cursor);
        let other = shown.independent_view();
        assert!(!turn.join_question(&other, &mut next));
        let late = session.begin_live_read(&shown).unwrap();
        assert!(session.finish(&turn));
        let another = session.begin(&shown).unwrap();
        assert!(!session.finish_live_read(&late));
        assert!(session.finish(&another));
    }

    #[test]
    fn focus_on_a_snapshot_cannot_change_an_in_flight_target() {
        let mut shown = std::sync::Arc::new(example());
        let mut session = WindowSession::default();
        let ticket = session.begin(&shown).unwrap();
        let original = shown.clone();
        let action = Completion::capture(&original).unwrap();
        std::sync::Arc::make_mut(&mut shown).focus = None;
        assert!(action.current(&original));
        assert!(!action.current(&shown));
        assert!(ticket.valid(&shown, &original));
    }
}
