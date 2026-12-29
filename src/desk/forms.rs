//! Window-local editors. Validate inputs against the observation that opened the form.
use super::*;

/// The title has its own confirmed write. The proposed block is only a
/// window-local offer, never a pending command or a replacement undo step.
pub(super) struct CreatedSlot {
    seen: Observation,
    request: mcbtodo_client::RequestId,
    zone: chrono_tz::Tz,
    id: Id,
    pub(super) at: TimeBlock,
}

impl CreatedSlot {
    fn current(&self, desk: &Desk) -> bool {
        self.seen.is_current(desk)
            && desk.zone == self.zone
            && desk.focus == Some(self.id)
            && desk.last_acknowledged_write() == Some(self.request)
            && unscheduled_creation(desk, self.id)
    }
}

fn unscheduled_creation(desk: &Desk, id: Id) -> bool {
    desk.view.rows.iter().any(|r| {
        r.item.id == id
            && r.item.home == desk.scope
            && !r.item.inbox
            && r.item.status.is_active()
            && r.item.blocks().next().is_none()
    })
}

impl Workbench {
    pub(super) fn default_time(&self, day: chrono::NaiveDate, count: usize) -> FormValue {
        let hours = self.preference_layers.hours();
        let length = (hours.end - hours.start).min(60);
        let start = if hours.start <= 540
            && 540 + count as u64 * u64::from(length) <= u64::from(hours.end)
        {
            540
        } else {
            hours.start
        };
        let clock = |m: u32| format!("{:02}:{:02}", m / 60, m % 60);
        let a = if day == self.shown.view.date {
            clock(start)
        } else {
            format!("{day} {}", clock(start))
        };
        let b = if start + length == 1440 {
            day.succ_opt()
                .map(|d| format!("{d} 00:00"))
                .unwrap_or_default()
        } else {
            clock(start + length)
        };
        FormValue::Time(a, b)
    }

    pub(super) fn cancel_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sending {
            return;
        }
        if let Some(form) = self.form.as_ref()
            && form.page == Page::Board
            && form.page == self.page
            && (form.kind.inbox_target().is_some()
                || matches!(form.kind, FormKind::AddAt(_))
                || (form.kind == FormKind::Schedule && self.panels.created_slot.is_some()))
        {
            // An unverified submission may already have taken effect. Keep
            // its editor and pending request for normal receipt recovery.
            if !self.can_write() || self.shown.confirm {
                return;
            }
            if !self.read_denied && self.offline.is_none() {
                let current = form.context == DraftContext::new(&self.shown);
                if let Some(id) = form.kind.inbox_target() {
                    self.notice = Some(if current && self.inbox_selected(id) {
                        "已保留收件，未转换或排期。".into()
                    } else {
                        "收件状态已变化，请重新核对。".into()
                    });
                } else if self.scheduling_creation(form) && current {
                    let text = self.unscheduled_notice();
                    if let Some(edit) = &mut self.recent_edit
                        && edit.seq == self.shown.view.cursor.seq
                    {
                        *edit = RecentEdit::new(text.clone(), edit.seq);
                    }
                    self.notice = Some(text);
                }
            }
        }
        self.form = None;
        self.error = None;
        window.focus(&self.focus, cx);
        cx.notify();
    }

    fn unscheduled_notice(&self) -> String {
        format!(
            "工作已保留，未排期 · {}",
            ui::scope_caption(&self.shown, self.shown.scope)
        )
    }

    pub(super) fn scheduling_creation(&self, form: &Form) -> bool {
        form.kind == FormKind::Schedule
            && self.panels.created_slot.as_ref().is_some_and(|saved| {
                form.context.focus == Some(saved.id) && saved.current(&self.shown)
            })
    }

    pub(super) fn resume_created_id(&self) -> Option<Id> {
        let saved = self.panels.created_slot.as_ref()?;
        (self.page == Page::Board
            && self.form.is_none()
            && self.notice.is_some()
            && self.offline.is_none()
            && !self.read_denied
            && !self.shown.confirm
            && self.can_write()
            && self.shown.can_write_work()
            && !self.nav.multi
            && !self.nav.in_inbox()
            && !self.room.editing()
            && self.nav.shift.is_none()
            && saved.current(&self.shown)
            && self.notice.as_ref() == Some(&self.unscheduled_notice()))
        .then_some(saved.id)
    }

    pub(super) fn edit(
        &mut self,
        caption: &str,
        kind: FormKind,
        value: &FormValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.can_write()
            || self.form.is_some()
            || (self.page == Page::Review && kind.plan_row().is_none())
        {
            return;
        }
        self.panels.created_slot = None;
        self.error = None;
        self.notice = None;
        self.nav.finding = false;
        self.panels.fold_form = false;
        self.nav.confirmed_slot = None;
        let initial;
        let value = if kind == FormKind::Slots {
            initial = self.default_time(self.shown.view.date, self.nav.marked.len());
            &initial
        } else {
            value
        };
        self.form = Some(Form {
            page: self.page,
            slots: if kind == FormKind::Slots {
                self.nav.marked.clone()
            } else {
                vec![]
            },
            caption: caption.into(),
            kind,
            context: DraftContext::new(&self.shown),
            day: value.anchor(&self.shown),
        });
        let (value, end) = match value {
            FormValue::Text(value) => (value.clone(), String::new()),
            FormValue::Due(day) => (
                day.map_or_else(|| "-".into(), |d| d.to_string()),
                String::new(),
            ),
            FormValue::Time(start, end) => (start.clone(), end.clone()),
        };
        self.end.update(cx, |s, cx| s.set_value(end, window, cx));
        self.field.update(cx, |s, cx| {
            s.set_placeholder(
                match kind {
                    FormKind::Add
                    | FormKind::AddAt(_)
                    | FormKind::Rename
                    | FormKind::SetTitle(_) => "例如，准备周会提纲",
                    FormKind::Due | FormKind::SetDue(_) => "年-月-日",
                    _ => "09:00",
                },
                window,
                cx,
            );
            s.set_value(value, window, cx);
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        cx.notify();
    }

    pub(super) fn selected(&self) -> Option<&Row> {
        // A collected work outside the subtree must not be edited via a
        // shortcut while the graph shows a different, read-only preview.
        if self.page == Page::Board
            && self.nav.mode == Mode::Graph
            && self.nav.canvas.overview()
            && !self
                .overview_rows()?
                .iter()
                .any(|r| Some(r.item.id) == self.shown.focus)
        {
            return None;
        }
        if self.page == Page::Board
            && self.nav.filtering()
            && !self
                .agenda_rows()
                .iter()
                .any(|r| Some(r.item.id) == self.shown.focus)
        {
            return None;
        }
        self.shown
            .view
            .rows
            .iter()
            .find(|r| Some(r.item.id) == self.shown.focus)
    }

    pub(super) fn new_work(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.edit(
            "新工作",
            FormKind::Add,
            &FormValue::Text(String::new()),
            window,
            cx,
        );
    }

    // The SDK acknowledges creation separately from scheduling. Only the
    // acknowledged creation's new focus may receive the proposed time.
    pub(super) fn offer_created_slot(
        &mut self,
        (id, at): (Id, TimeBlock),
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.shown.focus != Some(id)
            || self.page != Page::Board
            || self.offline.is_some()
            || self.read_denied
            || self.shown.confirm
            || !self.shown.can_write_work()
            || !self.can_write()
            || self.form.is_some()
        {
            return;
        }
        self.nav.calendar_details = navigation::CalendarDetails::Work;
        self.nav.hide_details = false;
        self.nav.compact_details = self.needs_detail_sheet(w);
        self.edit(
            "工作已创建，确认排期",
            FormKind::Schedule,
            &FormValue::schedule(&self.shown, Some(at)),
            w,
            cx,
        );
        if let Some(request) = self.shown.last_acknowledged_write() {
            self.panels.created_slot = Some(CreatedSlot {
                seen: Observation::capture(&self.shown),
                request,
                zone: self.shown.zone,
                id,
                at,
            });
        }
    }

    pub(super) fn selected_segment(&self, row: &Row) -> Option<TimeBlock> {
        self.panels
            .segment_focus
            .filter(|(id, b)| *id == row.item.id && row.item.blocks().any(|value| value == *b))
            .map(|(_, b)| b)
            .or_else(|| row.item.block.filter(|_| row.item.extra_blocks.is_empty()))
    }

    pub(super) fn start_schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.schedule_editor(false, window, cx);
    }

    /// A trial explicitly targets the reference day. Never prefill a
    /// different date or silently reinterpret a repeated civil hour.
    pub(super) fn schedule_trial(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(row) = self.selected() else { return };
        if !row.item.status.is_active()
            || row.item.inbox
            || self.nav.multi
            || self.shown.confirm
            || !self.shown.can_write_work()
            || self.page != Page::Board
            || self.form.is_some()
            || self.sending
        {
            return;
        }
        let day = self.shown.view.date;
        let Some(old) = self.selected_segment(row) else {
            self.start_schedule(window, cx);
            return;
        };
        let original = old.start.with_timezone(&self.shown.zone);
        let start = day.and_time(original.time());
        let block = ui::place_block(start, Some(old), self.shown.zone);
        let value = block
            .map(|b| FormValue::schedule(&self.shown, Some(b)))
            .unwrap_or_else(|| FormValue::Time(start.format("%F %T").to_string(), String::new()));
        let label = format!(
            "试排 {} · 原 {}",
            day.format("%m/%d"),
            original.format("%m/%d %H:%M")
        );
        let kind = if row.item.extra_blocks.is_empty() {
            FormKind::Schedule
        } else {
            FormKind::Segment(Some(old))
        };
        self.nav.hide_details = false;
        self.nav.compact_details = self.needs_detail_sheet(window);
        self.edit(&label, kind, &value, window, cx);
        if block.is_none() {
            self.error = Some("试排时刻不存在或有两种偏移。请指定偏移或选择其他时间。".into());
        }
    }

    /// M explicitly brings a missed slot to the reference day. Opening a
    /// property or pressing T edits the existing appointment in place.
    pub(super) fn schedule_editor(
        &mut self,
        carry: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(row) = self.selected() else { return };
        if !row.item.status.is_active() {
            return;
        }
        // Paging the journal does not change the board's selected date.
        // Keep an existing block intact until the user chooses another day.
        let journal_day = if self.page == Page::Scopes {
            self.room.journal_day(self.shown.view.date)
        } else {
            None
        };
        let mut block = self.selected_segment(row);
        let kind = if row.item.extra_blocks.is_empty() {
            FormKind::Schedule
        } else if let Some(old) = block {
            FormKind::Segment(Some(old))
        } else {
            self.nav.hide_details = false;
            self.nav.compact_details = self.needs_detail_sheet(window);
            self.error = Some("这项工作有多个时段，请点选详情或日历中的具体时段。".into());
            cx.notify();
            return;
        };
        if carry
            && row.unscheduled
            && self.page == Page::Board
            && let Some(b) = block
        {
            let time = b.start.with_timezone(&self.shown.zone).time();
            let start = self.shown.view.date.and_time(time);
            let Some(moved) = ui::place_block(start, block, self.shown.zone) else {
                self.edit(
                    "指定新时段",
                    kind,
                    &FormValue::Time(start.format("%F %T").to_string(), String::new()),
                    window,
                    cx,
                );
                self.error = Some("这个本地时间不存在或有两个偏移，请明确指定时间和偏移。".into());
                cx.notify();
                return;
            };
            block = Some(moved);
        }
        let value = if block.is_some() {
            FormValue::schedule(&self.shown, block)
        } else {
            self.default_time(journal_day.unwrap_or(self.shown.view.date), 1)
        };
        self.edit(
            if row.item.block.is_some() {
                "移动时段"
            } else {
                "安排时间"
            },
            kind,
            &value,
            window,
            cx,
        );
    }

    pub(super) fn save_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_write() {
            return;
        }
        let Some(form) = self.form.as_ref() else {
            return;
        };
        if form.kind.plan_row().is_some() && form.context.awaiting_plan(&self.shown) {
            self.error = Some("计划变更结果未知。请返回审阅并重新读取计划，勿重复提交。".into());
            cx.notify();
            return;
        }
        if form.context != DraftContext::new(&self.shown) {
            self.error = Some(
                if form.kind.inbox_target().is_some() {
                    "工作区已更新，时间输入已保留。请先重新核对收件。"
                } else {
                    "目标已变化，请取消并重新选择工作或计划。"
                }
                .into(),
            );
            cx.notify();
            return;
        }
        let field = self.field.read(cx).value();
        match form.submission(&field, &self.end.read(cx).value(), self.shown.zone) {
            Ok(Source::Slots(_, first))
                if self.nav.confirmed_slot != Some(first)
                    && form.changed_durations(&self.shown, first) > 0 =>
            {
                self.nav.confirmed_slot = Some(first);
                cx.notify();
            }
            Ok(source) => self.submit(source, window, cx),
            Err(msg) => {
                self.error = Some(msg);
                cx.notify();
            }
        }
    }
}

impl FormKind {
    pub(super) fn adding(self) -> bool {
        matches!(self, Self::Add | Self::AddAt(_))
    }

    pub(super) fn plan_row(self) -> Option<usize> {
        match self {
            Self::SetTitle(row) | Self::SetDue(row) | Self::SetSchedule(row) => Some(row),
            _ => None,
        }
    }

    pub(super) fn schedule(self) -> bool {
        matches!(
            self,
            Self::Schedule | Self::Segment(_) | Self::Slots | Self::SetSchedule(_)
        ) || self.inbox_target().is_some()
    }

    pub(super) fn inbox_target(self) -> Option<Id> {
        #[cfg(feature = "inbox")]
        if let Self::ScheduleInbox(id) = self {
            return Some(id);
        }
        None
    }

    pub(super) fn due(self) -> bool {
        matches!(self, Self::Due | Self::SetDue(_))
    }
}

impl Form {
    pub(super) fn changed_durations(&self, desk: &Desk, first: TimeBlock) -> usize {
        desk.view
            .rows
            .iter()
            .filter(|r| {
                self.slots.contains(&r.item.id)
                    && r.item
                        .block
                        .is_some_and(|b| b.end - b.start != first.end - first.start)
            })
            .count()
    }

    pub(super) fn created_slot(&self, previous: &Desk, next: &Desk) -> Option<(Id, TimeBlock)> {
        let FormKind::AddAt(at) = self.kind else {
            return None;
        };
        Some((self.created_work(previous, next)?, at))
    }

    pub(super) fn created_work(&self, previous: &Desk, next: &Desk) -> Option<Id> {
        let id = next.focus?;
        if !self.kind.adding()
            || self.page != Page::Board
            || !self.context.seen.same_scope(previous)
            || !self.context.seen.same_scope(next)
            || previous.zone != next.zone
            || previous.last_acknowledged_write() == next.last_acknowledged_write()
            || next.last_acknowledged_write().is_none()
            || next.write_status() != WriteStatus::Ready
            || previous.view.rows.iter().any(|r| r.item.id == id)
            || !unscheduled_creation(next, id)
        {
            return None;
        }
        Some(id)
    }

    pub(super) fn submission(
        &self,
        field: &str,
        end: &str,
        zone: chrono_tz::Tz,
    ) -> Result<Source, String> {
        let field = field.trim();
        let action = match self.kind {
            #[cfg(feature = "inbox")]
            FormKind::ScheduleInbox(id) => {
                let block = schedule_value(field, end.trim(), self.day, zone)?;
                return Ok(Source::Inbox(
                    self.context.seen.clone(),
                    InboxAction::File {
                        id,
                        schedule: Some(block),
                    },
                ));
            }
            FormKind::Slots => {
                let first = schedule_value(field, end.trim(), self.day, zone)?;
                return Ok(Source::Slots(self.slots.clone(), first));
            }
            FormKind::Segment(from) => {
                let to = Some(schedule_value(field, end.trim(), self.day, zone)?);
                return Ok(Source::Segment(segments::Edit {
                    context: Box::new(self.context.clone()),
                    item: self.context.focus.ok_or("请重新选择工作。")?,
                    from,
                    to,
                }));
            }
            FormKind::Schedule | FormKind::SetSchedule(_) => {
                let block = schedule_value(field, end.trim(), self.day, zone)?;
                let start = block.start.with_timezone(&zone).to_rfc3339();
                let end = block.end.with_timezone(&zone).to_rfc3339();
                match self.kind.plan_row() {
                    Some(row) => DeskAction::SetSchedule { row, start, end },
                    None => DeskAction::Schedule { start, end },
                }
            }
            FormKind::Due | FormKind::SetDue(_) => {
                let date = if field.is_empty() {
                    return Err("请点选日期，或输入年-月-日。".into());
                } else if self.kind.plan_row().is_some() && field == "-" {
                    None
                } else {
                    Some(
                        field
                            .parse()
                            .map_err(|_| "请点选日期，或按年-月-日填写，例如 2026-12-21。")?,
                    )
                };
                match self.kind.plan_row() {
                    Some(row) => DeskAction::SetDue { row, date },
                    None => DeskAction::Due(date),
                }
            }
            _ if field.is_empty() => return Err("先写下工作名称。".into()),
            FormKind::Add | FormKind::AddAt(_) => DeskAction::Add(field.to_owned()),
            FormKind::Rename => DeskAction::Rename(field.to_owned()),
            FormKind::SetTitle(row) => DeskAction::Set {
                row,
                value: field.to_owned(),
            },
        };
        Ok(Source::Form(action))
    }
}

#[cfg(test)]
mod offer_tests {
    use super::*;

    #[test]
    fn a_matching_title_never_retargets_an_offer_to_a_different_row_or_scope() {
        let (mut desk, first, _) = segments::test::fixture();
        let id = desk.focus.unwrap();
        assert!(!unscheduled_creation(&desk, id));
        let item = &mut Arc::make_mut(&mut desk.view).rows[0].item;
        item.block = None;
        assert!(!unscheduled_creation(&desk, id));
        Arc::make_mut(&mut desk.view).rows[0]
            .item
            .extra_blocks
            .clear();
        assert!(unscheduled_creation(&desk, id));
        let offer = CreatedSlot {
            seen: Observation::capture(&desk),
            request: Id::new_v4().to_string().parse().unwrap(),
            zone: desk.zone,
            id,
            at: first,
        };
        // No receipt means no continuation even if the observed row matches.
        assert!(!offer.current(&desk));
        Arc::make_mut(&mut desk.view).rows[0].item.inbox = true;
        assert!(!unscheduled_creation(&desk, id));
        let item = &mut Arc::make_mut(&mut desk.view).rows[0].item;
        item.inbox = false;
        item.id = Id::new_v4();
        assert!(!unscheduled_creation(&desk, id));
        let item = &mut Arc::make_mut(&mut desk.view).rows[0].item;
        item.id = id;
        item.home = Id::new_v4();
        assert!(!unscheduled_creation(&desk, id));
    }
}
