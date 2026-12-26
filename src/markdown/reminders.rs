//! The Markdown daemon owns both durable reminder creation and the delivered
//! inbox. Opening a page never sends a reminder or acknowledges a notification.
use super::*;
use chrono::{DateTime, FixedOffset, NaiveDateTime, TimeZone as _, Utc};
use gpui_kit::{Entity, component::input::InputState};
use mcbtodo_client::daemon_client::{
    WriteFailure,
    markdown::{ReminderNotificationPage, reminder_notifications},
};

#[derive(Default)]
pub(super) struct Inbox {
    pub page: Option<ReminderNotificationPage>,
    pub previous: Vec<Option<Id>>,
    before: Option<Id>,
    ticket: Option<Id>,
    pub loading: Option<gpui_kit::Task<()>>,
    pub error: Option<String>,
    pub state: State,
}

#[derive(Default)]
pub(super) enum State {
    #[default]
    List,
    Edit(Fields),
    Review(Fields, Submission),
    Sending(Id, Fields),
    Receipt(Id, Result<bool, WriteFailure>, Fields),
}

#[derive(Clone)]
pub(super) struct Fields {
    pub title: Entity<InputState>,
    pub date: Entity<InputState>,
    default_date: String,
}

#[derive(Clone)]
pub(super) struct Submission {
    pub title: String,
    pub at: DateTime<FixedOffset>,
}

impl Inbox {
    pub fn uncertain(&self) -> bool {
        matches!(&self.state,State::Receipt(_,result,_) if needs_verification(result))
    }
    pub fn needs_review(&self) -> bool {
        !matches!(self.state, State::List | State::Receipt(_, Ok(true), _))
    }
    pub fn context(&self) -> &'static str {
        match self.state {
            State::List => REMINDERS,
            State::Edit(_) => REMINDER_DRAFT,
            State::Review(..) => REMINDER_CONFIRM,
            _ => REMINDER_RESULT,
        }
    }
}

fn needs_verification(result: &Result<bool, WriteFailure>) -> bool {
    matches!(result, Ok(false) | Err(WriteFailure::Unknown))
}

fn instant(text: &str, zone: Tz) -> Result<DateTime<FixedOffset>, String> {
    if let Ok(when) = DateTime::parse_from_rfc3339(text) {
        return Ok(when);
    }
    let wall = NaiveDateTime::parse_from_str(text, "%Y-%m-%d %H:%M")
        .map_err(|_| "请填写完整的 YYYY-MM-DD HH:MM 或带时差的 RFC 3339 时间。")?;
    zone.from_local_datetime(&wall)
        .single()
        .map(|d| d.fixed_offset())
        .ok_or_else(|| {
            "此时刻在当地不存在或有两次。请换一个时间，或用带时差的 RFC 3339 指定时刻。".into()
        })
}

impl Fields {
    fn preview(&self, zone: Tz, cx: &App) -> Result<Submission, String> {
        let title = self.title.read(cx).value().trim().to_owned();
        if title.is_empty() || title.contains(['\r', '\n']) {
            return Err("请用一行写下提醒内容。".into());
        }
        let at = instant(self.date.read(cx).value().trim(), zone)?;
        if at <= Utc::now() {
            return Err("请选择将来的时间。".into());
        }
        Ok(Submission { title, at })
    }
}

impl WorkspaceApp {
    pub(super) fn open_reminders(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.editor.is_some() || self.board.panel.is_some() || self.reminders.is_some() {
            return;
        }
        self.reminders = Some(Inbox::default());
        w.focus(&self.focus_handle, cx);
        self.read_reminders(0, cx);
    }
    pub(super) fn read_reminders(&mut self, step: i8, cx: &mut Context<Self>) {
        let Some(inbox) = &mut self.reminders else {
            return;
        };
        if inbox.loading.is_some() || !matches!(inbox.state, State::List) {
            return;
        }
        let before = match step {
            -1 => match inbox.previous.last() {
                Some(cursor) => *cursor,
                None => return,
            },
            1 => match inbox.page.as_ref().and_then(|p| p.next_before) {
                Some(id) => Some(id),
                None => return,
            },
            _ => None,
        };
        inbox.error = None;
        let ticket = Id::new_v4();
        inbox.ticket = Some(ticket);
        let paths = self.paths.clone();
        inbox.loading = Some(cx.spawn(async move |this, cx| {
            let reply = cx
                .background_spawn(async move { reminder_notifications(&paths, before) })
                .await;
            let _ = this.update(cx, |app, cx| {
                let Some(inbox) = app.reminders.as_mut().filter(|i| i.ticket == Some(ticket))
                else {
                    return;
                };
                inbox.loading = None;
                inbox.ticket = None;
                match reply {
                    Ok(page) => {
                        match step {
                            -1 => {
                                inbox.previous.pop();
                            }
                            1 => inbox.previous.push(inbox.before),
                            _ => inbox.previous.clear(),
                        }
                        inbox.page = Some(page);
                        inbox.before = before;
                    }
                    Err(err) => inbox.error = Some(format!("提醒读取失败，请按 R 重试。{err}")),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }
    pub(super) fn new_reminder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = &mut self.reminders else {
            return;
        };
        if !matches!(inbox.state, State::List) {
            return;
        }
        let title = cx.new(|cx| InputState::new(w, cx).placeholder("提醒内容"));
        let local =
            (Utc::now() + chrono::Duration::minutes(15)).with_timezone(&self.workspace_zone);
        let date = cx.new(|cx| {
            InputState::new(w, cx).default_value(local.format("%Y-%m-%d %H:%M").to_string())
        });
        title.update(cx, |s, cx| s.focus(w, cx));
        inbox.loading = None;
        inbox.ticket = None;
        inbox.error = None;
        inbox.state = State::Edit(Fields {
            title,
            default_date: date.read(cx).value().to_string(),
            date,
        });
        cx.notify();
    }
    pub(super) fn review_reminder(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = &mut self.reminders else {
            return;
        };
        let State::Edit(fields) = &inbox.state else {
            return;
        };
        if fields.title.read(cx).is_composing() || fields.date.read(cx).is_composing() {
            return;
        }
        match fields.preview(self.workspace_zone, cx) {
            Ok(request) => {
                inbox.state = State::Review(fields.clone(), request);
                inbox.error = None;
                w.focus(&self.focus_handle, cx);
            }
            Err(err) => inbox.error = Some(err),
        }
        cx.notify();
    }
    pub(super) fn save_reminder(&mut self, cx: &mut Context<Self>) {
        let Some(inbox) = &mut self.reminders else {
            return;
        };
        let State::Review(fields, request) = &inbox.state else {
            return;
        };
        if request.at <= Utc::now() {
            inbox.error = Some("预览的时间已过，请返回并重新选择。".into());
            cx.notify();
            return;
        }
        let request = request.clone();
        let paths = self.paths.clone();
        let id = Id::new_v4();
        inbox.state = State::Sending(id, fields.clone());
        inbox.error = None;
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_spawn(async move {
                    daemon_client::create_reminder(&paths, id, None, request.title, request.at)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if let Some(inbox) = &mut app.reminders
                    && let State::Sending(sent, fields) = &inbox.state
                    && *sent == id
                {
                    inbox.state = State::Receipt(id, result, fields.clone());
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn leave_reminders(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = &self.reminders else {
            return;
        };
        let dirty = if let State::Edit(fields) = &inbox.state {
            if fields.title.read(cx).is_composing() || fields.date.read(cx).is_composing() {
                return;
            }
            !fields.title.read(cx).value().is_empty()
                || fields.date.read(cx).value().as_str() != fields.default_date
        } else {
            false
        };
        if inbox.uncertain() || dirty {
            self.ask_discard(CloseAction::Reminder, w, cx);
            return;
        }
        self.dismiss_reminders(w, cx);
    }
    pub(super) fn dismiss_reminders(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(inbox) = &mut self.reminders else {
            return;
        };
        match &inbox.state {
            State::Sending(..) => return,
            State::Receipt(
                _,
                Err(WriteFailure::Rejected(_) | WriteFailure::StaleRevision),
                fields,
            )
            | State::Review(fields, _) => {
                fields.title.update(cx, |s, cx| s.focus(w, cx));
                inbox.error = None;
                inbox.state = State::Edit(fields.clone());
            }
            State::Edit(_) => {
                inbox.state = State::List;
                inbox.error = None;
                w.focus(&self.focus_handle, cx);
                if inbox.page.is_none() {
                    self.read_reminders(0, cx);
                }
            }
            _ => {
                self.reminders = None;
                w.focus(&self.focus_handle, cx);
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_uncertain_reminder_outcomes_require_receipt_confirmation() {
        assert!(needs_verification(&Ok(false)));
        assert!(needs_verification(&Err(WriteFailure::Unknown)));
        assert!(!needs_verification(&Ok(true)));
        assert!(!needs_verification(&Err(WriteFailure::StaleRevision)));
    }
    #[test]
    fn require_explicit_offsets_for_repeated_hours_and_reject_missing_hours() {
        let zone = chrono_tz::America::New_York;
        assert!(instant("2026-03-08 02:30", zone).is_err());
        assert!(instant("2026-11-01 01:30", zone).is_err());
        let first = instant("2026-11-01T01:30:00-04:00", zone).unwrap();
        let second = instant("2026-11-01T01:30:00-05:00", zone).unwrap();
        assert_eq!((second - first).num_minutes(), 60);
        assert_eq!(
            instant("2026-11-01 02:30", zone)
                .unwrap()
                .offset()
                .local_minus_utc(),
            -18000
        );
    }
}
