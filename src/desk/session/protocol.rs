//! Desktop uses the paired SDK for commands, failures and Linux process state.
use super::Desk;

// The SDK only exposes the retained process API on Linux.
#[cfg(not(target_os = "linux"))]
trait WithoutNativeSession {
    fn agent_session_continuity(&self) -> Option<(bool, bool)> {
        None
    }
    fn agent_session_expired(&self) -> bool {
        false
    }
    fn set_agent_session_continuity(&self, _enabled: bool) -> anyhow::Result<()> {
        anyhow::bail!("当前版本不支持保留程序对话")
    }
}
#[cfg(not(target_os = "linux"))]
impl WithoutNativeSession for Desk {}

pub(in crate::desk) fn completions(desk: &Desk, visit: impl FnMut(&str, &str, Option<&str>)) {
    desk.visit_agent_completions(visit);
}

pub(super) fn failure(error: &anyhow::Error) -> Option<&'static str> {
    Desk::agent_failure_code(error)
}

pub(in crate::desk) fn continuity(desk: &Desk) -> Option<(bool, bool)> {
    desk.agent_session_continuity()
}

pub(in crate::desk) fn expired(desk: &Desk) -> bool {
    desk.agent_session_expired()
}

pub(in crate::desk) fn set_continuity(desk: &Desk, enabled: bool) -> anyhow::Result<()> {
    desk.set_agent_session_continuity(enabled)
}

#[cfg(test)]
#[test]
fn local_desks_never_offer_session_retention() {
    let desk = crate::desk::tests::desk();
    assert_eq!(continuity(&desk), None);
    assert!(!expired(&desk));
    assert!(set_continuity(&desk, true).is_err());
}
