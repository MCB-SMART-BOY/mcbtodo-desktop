//! Optional native metadata. The SDK owns the protocol, process and access
//! checks. A registry build with 0.16.0 still has the ordinary typed receipt
//! and the local workbench commands, but no provider metadata.
use super::Desk;

// Rust resolves inherent methods first. Remove the compatibility shim when
// the minimum published SDK has these additive APIs.
#[allow(dead_code)]
trait LegacyClient {
    fn visit_agent_completions(&self, _visit: impl FnMut(&str, &str, Option<&str>)) {}
    fn agent_session_continuity(&self) -> Option<(bool, bool)> {
        None
    }
    fn agent_session_expired(&self) -> bool {
        false
    }
    fn set_agent_session_continuity(&self, _enabled: bool) -> anyhow::Result<()> {
        anyhow::bail!("当前版本不支持保留程序对话")
    }
    fn agent_failure_code(_: &anyhow::Error) -> Option<&'static str> {
        None
    }
}
impl LegacyClient for Desk {}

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
fn legacy_and_local_desks_never_offer_session_retention() {
    let desk = crate::desk::tests::desk();
    assert_eq!(LegacyClient::agent_session_continuity(&desk), None);
    assert!(LegacyClient::set_agent_session_continuity(&desk, true).is_err());
    assert_eq!(continuity(&desk), None);
}
