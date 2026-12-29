//! Workbench task center. Current work never waits for the separate Agent history
//! query. Opening a record only navigates, it cannot submit a decision.
use super::queue::{Entry, Segment, SourceView, Viewer};
use super::*;
use gpui_kit::Focusable as _;
mod cards;
mod render;
const PAGE_SIZE: usize = 40;
const SPLIT: f32 = 820.;

pub(super) struct Center {
    query: Entity<InputState>,
    source: SourceView,
    segment: Segment,
    expanded: Option<RunKey>,
    scroll: ScrollHandle,
    limit: usize,
    origin: FocusHandle,
    // Folding hides only the inspector, not its selected work or run.
    folded: bool,
    details: bool,
    show_previous: bool,
    record_source: bool,
    feedback: Entity<TextareaState>,
    review_at: Option<(RunKey, u64)>,
    confirming: Option<(bool, Observation, String)>,
    message: Option<String>,
    submitting: bool,
    order: Vec<RunKey>,
    #[cfg(any(target_os = "linux", target_os = "android"))]
    history: History,
}

fn review_in_progress(text: &str, composing: bool, confirming: bool) -> bool {
    !text.is_empty() || composing || confirming
}

impl Center {
    pub(super) fn editing_review(&self, cx: &App) -> bool {
        let feedback = self.feedback.read(cx);
        review_in_progress(
            &feedback.value(),
            feedback.is_composing(),
            self.confirming.is_some(),
        )
    }
    #[cfg(target_os = "linux")]
    pub(super) fn shows_recovery(&self, key: RunKey) -> bool {
        self.source == SourceView::Scope && self.expanded == Some(key)
    }

    fn composing(&self, cx: &App) -> bool {
        self.query.read(cx).is_composing() || self.feedback.read(cx).is_composing()
    }

    fn can_leave(&mut self, cx: &App) -> bool {
        if self.editing_review(cx) {
            self.message = Some("请先完成复核或明确舍弃意见。".into());
            return false;
        }
        true
    }

    fn choose(&mut self, key: Option<(RunKey, u64)>) {
        self.expanded = key.map(|pair| pair.0);
        self.review_at = key;
        self.folded = false;
        self.details = false;
        self.confirming = None;
        self.show_previous = false;
        self.record_source = false;
        self.message = None;
        self.submitting = false;
    }
}

pub(super) struct ReturnTo {
    seen: Observation,
    item: Id,
    center: Center,
}

// background_rows may return a newer view than the one from which we started.
// The key invalidates the cache only. It is never presented as a response cursor.
#[cfg(any(target_os = "linux", target_os = "android"))]
#[derive(Default)]
struct History {
    ticket: Option<Id>,
    requested_from: Option<Observation>,
    loaded: Option<DateTime<Utc>>,
    failed: bool,
    rows: Vec<Row>,
}

impl Workbench {
    pub(in crate::desk::ui) fn center_input_busy(&self, cx: &App) -> bool {
        self.background
            .center
            .as_ref()
            .is_some_and(|p| p.composing(cx) || p.confirming.is_some() || p.submitting)
    }

    pub(in crate::desk) fn review_count(&self) -> Option<usize> {
        if self.read_denied
            || self.offline.is_some()
            || (self.sending && self.live.is_none())
            || self.shown.write_needs_refresh()
        {
            return None;
        }
        if let Some((seen, _, count)) = &self.background.observed
            && *seen == Observation::capture(&self.shown)
        {
            return Some(*count);
        }
        Some(Viewer::at(&self.shown).count(&self.shown.view.rows))
    }

    fn navigation_blocker(&self) -> Option<&'static str> {
        if self.read_denied || self.offline.is_some() {
            Some("当前仅有上次观察，恢复连接后再操作。")
        } else if self.live.is_some() {
            Some("会话回复中，列表仍可刷新。请等本轮结束再提交。")
        } else if self.sending {
            Some("窗口正在处理操作，当前只读。")
        } else if self.form.is_some()
            || self.room.editing()
            || self.team_panel.editing()
            || self.chat_rename.is_some()
        {
            Some("请先保存或取消当前编辑。")
        } else if self.nav.shift.is_some() || self.shown.confirm {
            Some("请先退出当前计划或排期确认。")
        } else {
            None
        }
    }

    pub(in crate::desk::ui) fn center_blocker(&self) -> Option<&'static str> {
        self.navigation_blocker()
            .or(match self.shown.write_status() {
                WriteStatus::Ready => None,
                WriteStatus::Pending(_) => Some("请先核对原写入回执，当前窗口暂不能提交。"),
                WriteStatus::SavedAwaitingRefresh => Some("写入已保存，等工作台刷新后再操作。"),
            })
    }

    pub(in crate::desk) fn open_center(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.center_for(SourceView::Scope, Segment::All, None, w, cx)
    }

    pub(in crate::desk::ui) fn open_my_reviews(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.center_for(SourceView::Scope, Segment::Mine, None, w, cx)
    }

    pub(in crate::desk::ui) fn open_chat_attempt(
        &mut self,
        key: RunKey,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Use the normal inspector, including its review confirmation and stale-write checks.
        self.center_for(SourceView::Scope, Segment::All, Some(key), w, cx)
    }

    #[cfg(target_os = "linux")]
    pub(in crate::desk::ui) fn open_device_list(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.center_for(SourceView::Scope, Segment::Device, None, w, cx)
    }
    #[cfg(target_os = "linux")]
    pub(in crate::desk::ui) fn open_device_result(
        &mut self,
        key: RunKey,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.center_for(SourceView::Scope, Segment::Device, Some(key), w, cx)
    }

    fn center_for(
        &mut self,
        source: SourceView,
        segment: Segment,
        selected: Option<RunKey>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.read_denied
            || self
                .background
                .center
                .as_mut()
                .is_some_and(|p| !p.can_leave(cx))
        {
            cx.notify();
            return;
        }
        let origin = self
            .background
            .center
            .as_ref()
            .map(|panel| panel.origin.clone())
            .or_else(|| w.focused(cx))
            .unwrap_or_else(|| self.focus.clone());
        #[cfg(target_os = "linux")]
        {
            self.background.recovery = None;
        }
        self.close_chat_popovers(w);
        self.panels.drawer = false;
        self.scope_picker = false;
        self.review_picker = false;
        let feedback = cx.new(|cx| {
            TextareaState::new(w, cx)
                .rows(2)
                .placeholder("可补充说明，退回时请说明原因")
        });
        cx.observe(&feedback, |_, _, cx| cx.notify()).detach();
        let query = cx.new(|cx| InputState::new(w, cx).placeholder("筛选执行记录"));
        cx.subscribe_in(&query, w, |app, query, event: &InputEvent, w, cx| {
            if !app
                .background
                .center
                .as_ref()
                .is_some_and(|p| p.query == *query)
            {
                return;
            }
            if matches!(event, InputEvent::PressEnter { .. }) && !query.read(cx).is_composing() {
                w.focus(&app.focus, cx);
                app.center_key("enter", w, cx);
                return;
            }
            if !matches!(event, InputEvent::Change) {
                return;
            }
            if let Some(panel) = app.background.center.as_mut()
                && panel.can_leave(cx)
            {
                panel.clear_position();
                #[cfg(target_os = "linux")]
                {
                    app.background.recovery = None;
                }
            }
            cx.notify();
        })
        .detach();
        let width = w.viewport_size().width.to_f64() as f32;
        let rows = self.center_entries(&self.shown.view.rows, source);
        let target = if source == SourceView::Scope
            && (selected.is_some() || self.paper_space(width) >= SPLIT)
        {
            rows.iter()
                .find(|e| e.accepts(segment) && selected.is_none_or(|key| key == e.key()))
                .map(|e| (e.key(), e.row.item.rev))
        } else {
            None
        };
        let order = if source == SourceView::Scope {
            rows.iter().map(Entry::key).collect()
        } else {
            vec![]
        };
        self.background.center = Some(Center {
            query,
            source,
            segment,
            origin,
            feedback,
            folded: false,
            details: false,
            show_previous: false,
            record_source: false,
            review_at: target,
            confirming: None,
            submitting: false,
            message: None,
            order,
            expanded: selected.or(target.map(|t| t.0)),
            scroll: ScrollHandle::new(),
            limit: PAGE_SIZE,
            #[cfg(any(target_os = "linux", target_os = "android"))]
            history: History::default(),
        });
        self.background.returning = None;
        w.focus(&self.focus, cx);
        self.sync_center(cx);
        cx.notify();
    }

    pub(in crate::desk::ui) fn close_center(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.background.center.as_mut()
            && !p.can_leave(cx)
        {
            // A stale record may expose only Copy/Discard. Never focus a
            // hidden text field or the disabled field of a confirmation.
            let feedback = p.feedback.focus_handle(cx);
            if p.confirming.is_none() && feedback.is_rendered(w) {
                w.focus(&feedback, cx);
            } else {
                w.focus(&self.focus, cx);
            }
            cx.notify();
            return;
        }
        #[cfg(target_os = "linux")]
        {
            self.background.recovery = None;
        }
        if let Some(p) = self.background.center.take() {
            w.focus(&p.origin, cx);
        } else {
            w.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub(in crate::desk) fn reconcile_center_review(
        &mut self,
        desk: &Desk,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.background.center.as_mut().filter(|p| p.submitting) else {
            return;
        };
        if desk.write_status() != WriteStatus::Ready {
            return;
        }
        let Some(((item, run), _)) = panel.review_at else {
            return;
        };
        let Some(record) = desk
            .view
            .rows
            .iter()
            .find(|r| r.item.id == item && r.item.home == desk.scope)
            .and_then(|r| r.item.execution.runs.iter().find(|r| r.id == run))
        else {
            return;
        };
        if record.reviewed_by != Some(desk.user_id())
            || !matches!(record.status, RunStatus::Approved | RunStatus::Returned)
            || record.feedback != panel.feedback.read(cx).value().trim()
        {
            return;
        }
        panel
            .feedback
            .update(cx, |field, cx| field.set_value("", w, cx));
        panel.submitting = false;
        panel.message = Some(
            if record.status == RunStatus::Approved {
                "执行复核已通过，工作状态未更改。"
            } else {
                "已退回执行，工作状态未更改。"
            }
            .to_owned(),
        );
        if panel.segment != Segment::All {
            panel.expanded = None;
            panel.review_at = None;
        }
        cx.notify();
    }

    pub(super) fn sync_center(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.background.center.as_mut() else {
            return;
        };
        cx.notify();
        if panel.source != SourceView::Agents {
            return;
        }
        #[cfg(any(target_os = "linux", target_os = "android"))]
        {
            let history = &mut panel.history;
            if self.offline.is_some() || self.read_denied {
                *history = History::default();
                return;
            }
            let seen = Observation::capture(&self.shown);
            if (self.sending && self.live.is_none())
                || history.ticket.is_some()
                || history.requested_from.as_ref() == Some(&seen)
            {
                return;
            }
            let desk = self.shown.clone();
            let ticket = Id::new_v4();
            *history = History {
                ticket: Some(ticket),
                ..Default::default()
            };
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_spawn(async move { desk.background_rows() })
                    .await;
                let _ = this.update(cx, |app, cx| {
                    let Some(panel) = app
                        .background
                        .center
                        .as_mut()
                        .filter(|p| p.history.ticket == Some(ticket))
                    else {
                        return;
                    };
                    let history = &mut panel.history;
                    history.ticket = None;
                    if app.read_denied
                        || app.offline.is_some()
                        || seen != Observation::capture(&app.shown)
                    {
                        *history = History::default();
                        cx.notify();
                        return;
                    }
                    history.requested_from = Some(seen);
                    match result {
                        Ok(rows) => {
                            history.rows = rows;
                            history.loaded = Some(Utc::now());
                        }
                        Err(_) => history.failed = true,
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    pub(in crate::desk) fn open_run(
        &mut self,
        scope: Id,
        item: Id,
        run: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .background
            .center
            .as_mut()
            .is_some_and(|p| !p.can_leave(cx))
        {
            cx.notify();
            return;
        }
        #[cfg(target_os = "linux")]
        {
            self.background.recovery = None;
        }
        if let Some(reason) = self.navigation_blocker() {
            self.error = Some(reason.into());
            cx.notify();
            return;
        }
        let already_here =
            scope == self.shown.scope || self.shown.view.rows.iter().any(|r| r.item.id == item);
        if !already_here && self.unsent.get(&scope).is_some_and(|s| s.form.is_some()) {
            self.error = Some("目标范围有未保存的表单，请先继续编辑。".into());
            self.close_center(w, cx);
            return;
        }
        let seen = Observation::capture(&self.shown);
        if let Some(mut center) = self.background.center.take() {
            // Do not retain independent snapshots while the task center is closed.
            #[cfg(any(target_os = "linux", target_os = "android"))]
            {
                center.history = History::default();
            }
            center.expanded = Some((item, run));
            self.background.returning = Some(ReturnTo {
                seen: seen.clone(),
                item,
                center,
            });
        }
        w.focus(&self.focus, cx);
        // A collected work is already readable here. Do not force another
        // scope just to view its result. Write actions stay home-bound.
        if already_here {
            self.inspect_run(scope, item, run, w, cx);
        } else {
            self.background.locate = Some((seen, scope, (item, run)));
            self.choose_scope(scope, Page::Board, w, cx);
        }
    }

    fn inspect_run(
        &mut self,
        scope: Id,
        item: Id,
        run: Id,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.navigation_blocker().is_some()
            || !self.shown.view.rows.iter().any(|r| {
                r.item.id == item
                    && r.item.home == scope
                    && !r.item.inbox
                    && r.item.execution.runs.iter().any(|r| r.id == run)
            })
        {
            self.error = Some("原执行记录已不可见或归属改变，未选择其他执行。".into());
            self.background.returning = None;
            cx.notify();
            return;
        }
        // Remember the old selection and its order before leaving batch mode.
        self.remember();
        self.nav.clear_marks();
        if self.page == Page::Review {
            self.navigate(Page::Board, w, cx);
        }
        self.inspect_visible_work(item, w, cx);
        self.team_panel.select_run(item, Some(run));
        cx.notify();
    }

    pub(in crate::desk) fn finish_job_jump(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.sending || self.queued.is_some() {
            return;
        }
        let Some((seen, scope, (item, run))) = self.background.locate.take() else {
            return;
        };
        if self.shown.scope == scope
            && seen.same_identity(&self.shown)
            && !self.read_denied
            && self.offline.is_none()
        {
            self.inspect_run(scope, item, run, w, cx);
        } else {
            self.background.returning = None;
            self.error
                .get_or_insert_with(|| "原归属范围已不可达，请重新核对。".into());
        }
    }

    pub(in crate::desk::ui) fn return_center_button(
        &self,
        item: Id,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let back = self.background.returning.as_ref()?;
        if back.item != item || !back.seen.same_identity(&self.shown) || self.team_panel.editing() {
            return None;
        }
        Some(
            control("return-task-center")
                .justify_start()
                .child("返回任务中心")
                .text_color(rgb(colors().accent))
                .on_click(cx.listener(move |app, _, w, cx| {
                    let Some(back) = app.background.returning.take() else {
                        return;
                    };
                    if back.item != item || !back.seen.same_identity(&app.shown) || app.read_denied
                    {
                        return;
                    }
                    // Keep local search state in its scope. A cross-project jump
                    // can only originate from the owner's independent history.
                    if !back.seen.same_scope(&app.shown) && back.center.source != SourceView::Agents
                    {
                        app.open_center(w, cx);
                        return;
                    }
                    app.background.center = Some(back.center);
                    app.sync_center(cx);
                    w.focus(&app.focus, cx);
                    cx.notify();
                })),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::review_in_progress;
    #[test]
    fn review_navigation_guards_text_preedit_and_pending_confirmation() {
        assert!(!review_in_progress("", false, false));
        assert!(review_in_progress("复核意见", false, false));
        assert!(review_in_progress(" ", false, false));
        assert!(review_in_progress("", true, false));
        assert!(review_in_progress("", false, true));
    }
}
