//! At most one active alert per conversation in this reader and window.
use super::*;
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desk) enum Channel {
    Approval,
    #[cfg(mcb_chat_history)]
    Question,
    Finished,
    Failed,
}

impl Channel {
    pub(in crate::desk) const ALL: &'static [Channel] = &[
        Self::Approval,
        #[cfg(mcb_chat_history)]
        Self::Question,
        Self::Finished,
        Self::Failed,
    ];
    pub(in crate::desk) fn label(self) -> &'static str {
        match self {
            Self::Approval => "待批准",
            #[cfg(mcb_chat_history)]
            Self::Question => "待回答",
            Self::Finished => "已回复",
            Self::Failed => "需核对",
        }
    }
    pub(in crate::desk) fn body(self) -> &'static str {
        match self {
            Self::Approval => "有一项工具请求待你核对。",
            #[cfg(mcb_chat_history)]
            Self::Question => "有一条问题等你回答。",
            Self::Finished => "有一轮对话已收到回复。",
            Self::Failed => "有一轮对话未正常结束，请核对原记录。",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind {
    Approval(u64),
    #[cfg(mcb_chat_history)]
    Question(u64),
    Finished,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::desk) struct Event {
    pub(in crate::desk) chat: Id,
    turn: Id,
    kind: Kind,
}

impl Event {
    pub(in crate::desk) fn channel(self) -> Channel {
        match self.kind {
            Kind::Approval(_) => Channel::Approval,
            #[cfg(mcb_chat_history)]
            Kind::Question(_) => Channel::Question,
            Kind::Finished => Channel::Finished,
            Kind::Failed => Channel::Failed,
        }
    }
    pub(super) fn current(
        chat: Id,
        live: Option<&LiveReply>,
        receipt: Option<&TurnReceipt>,
    ) -> Option<Self> {
        if let Some(live) = live {
            if live.stopping || live.cancel.load(Ordering::Acquire) {
                return None;
            }
            #[cfg(mcb_chat_history)]
            if let Some(id) = live.dialogue.request_id() {
                return Some(Self {
                    chat,
                    turn: live.id,
                    kind: Kind::Question(id),
                });
            }
            return Some(Self {
                chat,
                turn: live.id,
                kind: Kind::Approval(live.approval?),
            });
        }
        let receipt = receipt?;
        if receipt.state.cancel.load(Ordering::Acquire) {
            return None;
        }
        let kind = if receipt.delivered {
            Kind::Finished
        } else {
            Kind::Failed
        };
        Some(Self {
            chat,
            turn: receipt.id,
            kind,
        })
    }
}

#[derive(Clone, Copy)]
pub(in crate::desk) struct Alert {
    pub(in crate::desk) event: Event,
    /// Random, single-event capability. Never expose IDs from the workspace.
    pub(in crate::desk) tag: Id,
    read: bool,
}

#[derive(Default)]
pub(in crate::desk) struct Inbox {
    entries: Vec<Alert>,
    enabled: Vec<Channel>,
    pub(in crate::desk) expanded: bool,
}

impl Inbox {
    pub(in crate::desk) fn enabled(&self, channel: Channel) -> bool {
        self.enabled.contains(&channel)
    }
    pub(in crate::desk) fn toggle(&mut self, channel: Channel) {
        if self.enabled(channel) {
            self.enabled.retain(|c| c != &channel);
        } else {
            self.enabled.push(channel);
        }
    }
    pub(in crate::desk) fn unread(&self) -> impl Iterator<Item = &Alert> {
        self.entries.iter().rev().filter(|a| !a.read)
    }
    pub(in crate::desk) fn activity(&self) -> impl Iterator<Item = &Alert> {
        self.entries
            .iter()
            .rev()
            .filter(|a| !a.read || !matches!(a.event.kind, Kind::Finished | Kind::Failed))
    }
    pub(in crate::desk) fn attention(&self) -> bool {
        self.unread().next().is_some()
    }
    pub(in crate::desk) fn by_tag(&self, tag: Id) -> Option<Event> {
        self.unread().find(|a| a.tag == tag).map(|a| a.event)
    }

    /// Consume suppressed changes too. Merely switching tab, enabling a
    /// channel, or sending the application into the background is not an event.
    pub(in crate::desk) fn sync(
        &mut self,
        events: impl IntoIterator<Item = Event>,
        reading: Option<Id>,
        active: bool,
    ) -> Vec<Alert> {
        let events: Vec<_> = events.into_iter().collect();
        self.entries.retain(|a| events.contains(&a.event));
        let mut send = Vec::new();
        for event in events {
            let read = reading == Some(event.chat);
            if let Some(old) = self.entries.iter_mut().find(|a| a.event == event) {
                old.read |= read;
                continue;
            }
            let alert = Alert {
                event,
                tag: Id::new_v4(),
                read,
            };
            self.entries.push(alert);
            if !active && !read && self.enabled(event.channel()) {
                send.push(alert);
            }
        }
        send
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(kind: Kind) -> Event {
        Event {
            chat: Id::new_v4(),
            turn: Id::new_v4(),
            kind,
        }
    }

    #[test]
    fn notices_are_off_until_requested_and_do_not_replay_on_change() {
        let mut inbox = Inbox::default();
        let first = event(Kind::Approval(3));
        assert!(inbox.sync([first], None, false).is_empty());
        assert!(inbox.attention());
        inbox.toggle(Channel::Approval);
        assert!(inbox.sync([first], None, false).is_empty());
        let next = Event {
            kind: Kind::Approval(4),
            ..first
        };
        let sent = inbox.sync([next], None, false);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].event, next);
        assert!(inbox.sync([next], None, false).is_empty());
        assert_eq!(inbox.unread().count(), 1);
        assert!(!sent[0].tag.to_string().contains(&next.chat.to_string()));
    }

    #[test]
    fn reading_visible_reply_does_not_cause_a_second_alert_on_parking() {
        let mut inbox = Inbox::default();
        inbox.toggle(Channel::Finished);
        let visible = event(Kind::Finished);
        let parked = event(Kind::Finished);
        assert!(
            inbox
                .sync([visible, parked], Some(visible.chat), true)
                .is_empty()
        );
        assert_eq!(inbox.unread().next().unwrap().event, parked);
        assert!(inbox.sync([visible, parked], None, false).is_empty());
        inbox.sync([visible, parked], Some(parked.chat), true);
        assert!(!inbox.attention());
        let newer = Event {
            turn: Id::new_v4(),
            ..visible
        };
        assert_eq!(inbox.sync([newer], None, false).len(), 1);
    }

    #[test]
    fn read_requests_stay_actionable_only_in_the_activity_drawer() {
        let mut inbox = Inbox::default();
        inbox.toggle(Channel::Approval);
        let pending = event(Kind::Approval(9));
        let tag = inbox.sync([pending], None, false)[0].tag;
        inbox.sync([pending], Some(pending.chat), true);
        assert!(!inbox.attention());
        assert_eq!(inbox.by_tag(tag), None);
        assert_eq!(inbox.activity().next().unwrap().event, pending);
        assert!(inbox.sync([pending], None, false).is_empty());
        inbox.sync([], None, true);
        assert!(inbox.activity().next().is_none());
    }

    #[test]
    fn playback_and_identity_retirement_invalidate_original_tags() {
        let mut inbox = Inbox::default();
        inbox.toggle(Channel::Failed);
        let a = event(Kind::Failed);
        let tag = inbox.sync([a], None, false)[0].tag;
        assert!(inbox.enabled(Channel::Failed));
        assert!(inbox.by_tag(tag).is_some());
        let b = Event {
            kind: Kind::Finished,
            ..a
        };
        assert!(inbox.sync([b], None, false).is_empty());
        assert!(inbox.by_tag(tag).is_none());
        let second = inbox.unread().next().unwrap().tag;
        inbox.sync([], None, true);
        assert!(inbox.by_tag(second).is_none());
        assert!(!inbox.attention());
    }
}
