//! A desk board intentionally omits inbox items. Use the inventory at the
//! same cursor, keeping them out of selection, completion and batch scheduling.
mod mail;
mod review;
mod store;
use super::*;
use crate::components::pane::{self, Role};
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
pub(in crate::desk) use mail::MailState;
use mcbtodo_client::{desk::Environment, model::workspace::WorkItem};
use std::collections::HashSet;
pub(in crate::desk) use store::Origin;

#[derive(Clone, Copy)]
enum Triage {
    File,
    Schedule,
    Move(Id),
}

impl Form {
    fn can_recheck_inbox(&self, desk: &Desk, id: Id) -> bool {
        self.kind.inbox_target() == Some(id)
            && self.context.seen.same_scope(desk)
            && desk.can_write_work()
    }
}

impl Navigation {
    // A targeted jump is stored in the ordinary bookmark query. Whole
    // UUIDs in this filter always refer to the object, never its title.
    fn inbox_target(&self) -> Option<Id> {
        if self.filter == Filter::Inbox && self.query.len() == 36 {
            self.query.parse().ok()
        } else {
            None
        }
    }

    fn matches_inbox(&self, item: &WorkItem) -> bool {
        self.inbox_target()
            .map_or_else(|| self.matches_query(item), |id| item.id == id)
    }
}

pub(in crate::desk::ui) fn inbox_indices(env: &Environment, scope: Id) -> Vec<usize> {
    let members: HashSet<_> = env
        .members
        .iter()
        .filter(|member| member.scope == scope)
        .map(|member| member.item)
        .collect();
    let mut items: Vec<_> = env
        .items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            (item.inbox && (item.home == scope || members.contains(&item.id))).then_some(index)
        })
        .collect();
    // Keep the same source grouping for pointer, keyboard and search.
    items.sort_by_key(|&index| {
        let home = env.items[index].home;
        (home != scope, home)
    });
    items
}

impl Workbench {
    fn inbox_source(&self, item: &WorkItem) -> &'static str {
        if !self.mail.index.sources(item.id).is_empty() {
            self.mail.index.origin(item.id).label()
        } else if item.home != self.shown.scope {
            "其他范围收录"
        } else if self.shown.is_owner() && self.shown.session_id().is_none() {
            "本地收集"
        } else {
            "工作区收件"
        }
    }

    pub(in crate::desk::ui) fn inbox_editor_heading(
        &self,
        form: &Form,
        id: Id,
        cx: &mut Context<Self>,
    ) -> Div {
        // Polls can invalidate a draft under the pointer. Keep all controls
        // below the heading in place while refreshing and rechecking.
        let heading = column().flex_none().h(px(100.)).gap_1();
        let Some((_, item)) = self.inbox_entries().find(|(_, item)| item.id == id) else {
            return heading.child(caption(if self.room.visible_env(&self.shown).is_some() {
                "原收件已移出当前收件箱，请取消本次编辑。"
            } else {
                "正在核对收件箱…"
            }));
        };
        let full = item.title.clone();
        let heading = heading
            .child(
                caption(format!("转入工作 · {}", scope_name(&self.shown, item.home)))
                    .truncate()
                    .h(px(20.)),
            )
            .child(
                div()
                    .id("inbox-draft-title")
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(17.))
                    .line_height(px(22.))
                    .line_clamp(2)
                    .text_ellipsis()
                    .max_h(px(44.))
                    .overflow_hidden()
                    .child(item.title.clone())
                    .tooltip(move |w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(w, cx)
                    }),
            );
        let visible = DraftContext::new(&self.shown);
        if form.context == visible {
            let target = self.first_time(form, cx).map_or_else(
                || "请核对排期时间".to_owned(),
                |block| {
                    format!(
                        "{}  {}",
                        block
                            .start
                            .with_timezone(&self.shown.zone)
                            .format("%Y-%m-%d"),
                        time_label(&self.shown, block)
                    )
                },
            );
            return heading.child(
                caption(target)
                    .text_size(px(12.))
                    .text_color(rgb(colors().accent)),
            );
        }
        let mut status = row()
            .gap_1()
            .child(caption("已更新，时间已保留").text_color(rgb(colors().amber)));
        if form.can_recheck_inbox(&self.shown, id)
            && self.can_write()
            && self.offline.is_none()
            && !self.read_denied
        {
            status = status.child(
                control("recheck-inbox")
                    .h(px(26.))
                    .text_size(px(13.))
                    .text_color(rgb(colors().accent))
                    .child("重新核对收件")
                    .on_click(cx.listener(move |app, _, _, cx| {
                        // A fresh read never submits or silently retargets the draft.
                        if !app.can_write()
                            || app.offline.is_some()
                            || app.read_denied
                            || visible != DraftContext::new(&app.shown)
                            || !app.inbox_entries().any(|(_, item)| item.id == id)
                        {
                            return;
                        }
                        if let Some(form) = app.form.as_mut()
                            && form.can_recheck_inbox(&app.shown, id)
                        {
                            form.context = DraftContext::new(&app.shown);
                            app.error = None;
                            cx.notify();
                        }
                    })),
            );
        }
        heading.child(status)
    }

    pub(super) fn has_inbox_panel(&self) -> bool {
        self.page == Page::Board
            && self.nav.mode == Mode::Items
            && !self.nav.multi
            && self.nav.in_inbox()
    }

    fn inbox_ready(&self) -> bool {
        self.has_inbox_panel()
            && self.shown.can_write_work()
            && self.can_write()
            && self.form.is_none()
            && !self.shown.confirm
            && self.offline.is_none()
            && !self.read_denied
    }

    pub(in crate::desk::ui) fn inbox_entries(&self) -> impl Iterator<Item = (usize, &WorkItem)> {
        self.room
            .visible_env(&self.shown)
            .filter(|_| !self.lost_access())
            .into_iter()
            .flat_map(|env| {
                self.room
                    .inbox
                    .iter()
                    .filter_map(|&i| Some((i, env.items.get(i)?)))
            })
    }

    fn matches_receipt(&self, item: &WorkItem) -> bool {
        self.nav.matches_inbox(item) && self.mail.index.matches(item.id, self.nav.origin)
    }

    fn queue(&self) -> Vec<Id> {
        self.inbox_entries()
            .filter(|(_, item)| self.matches_receipt(item))
            .map(|(_, item)| item.id)
            .collect()
    }

    // Capture the old position before refresh invalidates its inventory.
    // A direct jump is allowed to resolve only to that specific UUID.
    pub(in crate::desk) fn retain_inbox_position(&mut self, action: &InboxAction) {
        self.mail.next = None;
        if self.has_inbox_panel()
            && self.nav.inbox_target().is_none()
            && self.shown.write_status() == WriteStatus::Ready
            && let InboxAction::File { id, .. } | InboxAction::Move { id, .. } = action
        {
            self.mail.next = self.queue().iter().position(|x| x == id);
        }
    }

    pub(in crate::desk::ui) fn inbox_count(&self) -> Option<usize> {
        if self.lost_access() {
            return None;
        }
        self.room.visible_env(&self.shown)?;
        Some(self.room.inbox.len())
    }

    pub(in crate::desk) fn inbox_rows(&self) -> Option<Vec<(Id, String)>> {
        if self.lost_access() {
            return None;
        }
        self.room.visible_env(&self.shown)?;
        Some(
            self.inbox_entries()
                .map(|(_, item)| (item.id, item.title.clone()))
                .collect(),
        )
    }

    pub(in crate::desk::ui) fn show_inbox(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_inbox(Some(id), window, cx);
    }

    pub(in crate::desk) fn open_inbox(
        &mut self,
        id: Option<Id>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.sending
            || self.form.is_some()
            || self.room.editing()
            || self.nav.shift.is_some()
            || self.lost_access()
        {
            return;
        }
        if self.shown.confirm {
            self.notice = Some("请先处理正在确认的方案。".into());
            cx.notify();
            return;
        }
        if id.is_some_and(|id| !self.inbox_entries().any(|(_, item)| item.id == id)) {
            self.notice = Some("请打开这条收件的所属范围再整理。".into());
            cx.notify();
            return;
        }
        self.remember();
        if self.page != Page::Board {
            self.navigate(Page::Board, w, cx);
        }
        let calendar = self.nav.calendar;
        self.set_mode(Mode::Items, w, cx);
        self.nav.calendar = calendar;
        self.nav.filter = Filter::Inbox;
        self.nav.origin = None;
        self.mail.receipt = None;
        self.mail.next = None;
        self.nav.query = id.map(|id| id.to_string()).unwrap_or_default();
        // A wide inbox opens like a reader. Select only from this cursor's
        // inventory, and never replace an explicit target with a different ID.
        self.mail.reading = id.is_some() || self.chat_width(w.viewport_size().width.into()) >= 640.;
        self.nav.inbox_focus = id.or_else(|| self.inbox_entries().next().map(|(_, item)| item.id));
        self.nav.inbox_list.scroll_to_item(0, ScrollStrategy::Top);
        self.nav.compact_details = false;
        if id.is_some() && !self.needs_detail_sheet(w) {
            self.nav.hide_details = false;
        }
        self.notice = None;
        self.nav.reset_focus(Arc::make_mut(&mut self.shown));
        cx.notify();
    }

    pub(in crate::desk::ui) fn inbox_key(
        &mut self,
        key: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.nav.in_inbox()
            || self.form.is_some()
            || self.sending
            || self.nav.finding
            || self.read_denied
        {
            return;
        }
        match key {
            "a" => return self.new_capture(w, cx),
            "up" | "down" | "j" | "k" | "enter" | "o" | "f4" => {}
            _ => return,
        }
        let ids = self.queue();
        if ids.is_empty() {
            return;
        }
        let old = ids.iter().position(|&id| Some(id) == self.nav.inbox_focus);
        let n = match (old, key) {
            (Some(n), "up" | "k") => n.saturating_sub(1),
            (Some(n), "down" | "j") => (n + 1).min(ids.len() - 1),
            _ => old.unwrap_or(0),
        };
        self.nav.inbox_focus = Some(ids[n]);
        self.nav
            .inbox_list
            .scroll_to_item(n, ScrollStrategy::Nearest);
        if key == "f4" {
            self.details(w, cx);
        } else if matches!(key, "enter" | "o") {
            let width = self.panes(w.viewport_size().width.into()).paper_width();
            if width < 640. && !self.mail.reading {
                self.mail.reading = true;
            } else {
                self.nav.hide_details = false;
                self.nav.compact_details = self.needs_detail_sheet(w);
            }
        }
        cx.notify();
    }

    pub(in crate::desk::ui) fn back_inbox(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.nav.compact_details {
            self.nav.compact_details = false;
        } else if self.panes(w.viewport_size().width.into()).paper_width() < 640.
            && self.mail.reading
        {
            self.mail.reading = false;
        } else {
            self.nav.hide_details = true;
        }
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(in crate::desk::ui) fn new_capture(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.inbox_ready() {
            return;
        }
        let scope = self.shown.scope;
        self.nav.finding = false;
        self.nav.compact_details = false;
        if let Some(field) = self.inbox_drafts.get(&scope) {
            field.update(cx, |s, cx| s.focus(w, cx));
            cx.notify();
            return;
        }
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("先记下，稍后再整理"));
        cx.subscribe_in(&field, w, move |app, input, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. })
                && app.shown.scope == scope
                && app.inbox_drafts.get(&scope) == Some(input)
                && !input.read(cx).is_composing()
            {
                app.capture_note(w, cx);
            }
        })
        .detach();
        field.update(cx, |s, cx| s.focus(w, cx));
        self.inbox_drafts.insert(scope, field);
        cx.notify();
    }

    fn capture_note(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.inbox_ready() {
            return;
        }
        let Some(field) = self.inbox_drafts.get(&self.shown.scope) else {
            return;
        };
        let text = field.read(cx).value().trim().to_owned();
        if field.read(cx).is_composing() {
            return;
        }
        if text.is_empty() {
            self.notice = Some("请先填写收件内容。".into());
            cx.notify();
            return;
        }
        self.submit(
            Source::Inbox(
                Observation::capture(&self.shown),
                InboxAction::Capture(text),
            ),
            w,
            cx,
        );
    }

    fn triage(
        &mut self,
        seen: &Observation,
        id: Id,
        choice: Triage,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.inbox_ready() {
            return;
        }
        let now = Observation::capture(&self.shown);
        if seen != &now
            || self.nav.inbox_focus.or_else(|| self.nav.inbox_target()) != Some(id)
            || !self
                .inbox_entries()
                .any(|(_, item)| item.id == id && self.matches_receipt(item))
        {
            self.notice = Some("收件箱已变化，请重新选择。".into());
            cx.notify();
            return;
        }
        let action = match choice {
            Triage::Schedule => {
                let value = self.inbox_default_time(id);
                self.edit("转为工作并排期", FormKind::ScheduleInbox(id), &value, w, cx);
                return;
            }
            Triage::File => InboxAction::File { id, schedule: None },
            Triage::Move(home) => {
                if !self.can_move_inbox()
                    || !self.shown.scopes.iter().any(|s| s.id == home)
                    || self.inbox_selection().is_none_or(|item| item.home == home)
                {
                    return;
                }
                InboxAction::Move { id, home }
            }
        };
        self.submit(Source::Inbox(now, action), w, cx);
    }

    pub(in crate::desk) fn finish_inbox(
        &mut self,
        action: InboxAction,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Capture and structural moves do not add a local undo step. Never
        // attach an earlier work item's Undo control to their receipts.
        self.recent_edit = None;
        if matches!(action, InboxAction::Capture(_)) {
            self.pending_capture = self.shown.pending_write();
            if self.pending_capture.is_none() {
                self.inbox_drafts.remove(&self.shown.scope);
                w.focus(&self.focus, cx);
            }
        }
        if self.shown.write_status() != WriteStatus::Ready {
            if matches!(action, InboxAction::Import(_)) {
                w.focus(&self.focus, cx);
            }
            self.mail.next = None;
            return;
        }
        self.mail.receipt = None;
        if self.mail.next.is_some() {
            self.mail.receipt = Some((self.shown.scope, action.clone()));
        }
        self.nav.inbox_focus = None;
        self.mail.reading = false;
        self.nav.compact_details = false;
        match action {
            InboxAction::Import(_) => {
                w.focus(&self.focus, cx);
                self.notice = Some("正在核对原文归属…".into());
            }
            InboxAction::Capture(_) => {
                self.nav.filter = Filter::Inbox;
                self.nav.origin = None;
                self.clear_search(w, cx);
                self.notice = Some("已记入当前范围的收件箱。".into());
            }
            InboxAction::File { id, schedule } => {
                if !self
                    .shown
                    .view
                    .rows
                    .iter()
                    .any(|r| r.item.id == id && !r.item.inbox)
                {
                    self.notice = Some("已整理，工作不在当前视图中。".into());
                    return;
                }
                if self.mail.next.is_none() {
                    self.inspect_visible_work(id, w, cx);
                }
                self.notice = Some(if let Some(block) = schedule {
                    format!(
                        "已转为工作并排期 · {}",
                        block
                            .start
                            .with_timezone(&self.shown.zone)
                            .format("%m 月 %d 日 %H:%M")
                    )
                } else {
                    "已转为工作。".into()
                });
            }
            InboxAction::Move { home, id } => {
                if home == self.shown.scope {
                    self.notice = Some("已移入当前范围的收件箱。".into());
                } else if self.mail.next.is_some() {
                    self.notice = Some(format!("已移动到 {}", scope_caption(&self.shown, home)));
                } else {
                    self.room.moved_inbox = Some((home, id));
                    self.choose_scope(home, Page::Board, w, cx);
                }
            }
        }
    }

    fn inbox_heading(&self, count: usize, cx: &mut Context<Self>) -> Div {
        let scope = self.shown.scope;
        let mut heading = row().flex_none().gap_2().h(px(40.));
        if let Some(field) = self.inbox_drafts.get(&scope) {
            return heading
                .child(
                    div().flex_1().min_w_0().child(
                        Input::new(field)
                            .bg(gpui_kit::rgb(crate::appearance::colors().field))
                            .aria_label("收件内容")
                            .w_full()
                            .disabled(!self.inbox_ready()),
                    ),
                )
                .child(
                    control("cancel-capture")
                        .child("取消")
                        .on_click(cx.listener(move |app, _, w, cx| {
                            if app.inbox_ready() && app.shown.scope == scope {
                                app.inbox_drafts.remove(&scope);
                                w.focus(&app.focus, cx);
                                cx.notify();
                            }
                        })),
                )
                .child(
                    primary_button("save-capture", "记入收件箱").on_click(cx.listener(
                        move |app, _, w, cx| {
                            if app.shown.scope == scope {
                                app.capture_note(w, cx);
                            }
                        },
                    )),
                );
        }
        if self.room.visible_env(&self.shown).is_none() {
            heading = if self.room.inventory_error.is_some() {
                heading.child(
                    control("retry-inbox")
                        .child("收件箱读取失败 · 重试")
                        .on_click(cx.listener(|app, _, w, cx| app.refresh_room(w, cx))),
                )
            } else {
                heading.child(caption("正在读取收件箱…"))
            };
        } else {
            let state = if self.shown.can_write_work() {
                "暂时无法记入"
            } else {
                "当前范围只读"
            };
            heading = heading.child(caption(format!("{state} · {count} 项收件")));
        }
        heading
    }

    fn inbox_row(&self, item: &WorkItem, width: f32, cx: &mut Context<Self>) -> AnyElement {
        let id = item.id;
        let selected = self.nav.inbox_focus.or_else(|| self.nav.inbox_target()) == Some(id);
        let path = scope_caption(&self.shown, item.home);
        let full = format!("{path}\n{}\n#{id}", item.title);
        let source = self.inbox_source(item);
        let subtitle = if item.home == self.shown.scope {
            format!("{source} · {}", short_code(id))
        } else {
            format!("{} · {path}", short_code(id))
        };
        let seen = Observation::capture(&self.shown);
        pane::entry(
            format!("inbox-row-{id}"),
            self.receipt_icon(id),
            &item.title,
            Some(subtitle),
            selected,
        )
        .w(px(width))
        .aria_label(full.clone())
        .when(self.mail.index.has_reply(id), |line| {
            line.child(caption("草稿").flex_none())
        })
        .tooltip(move |w, cx| calendar::hover_note(&full).build(w, cx))
        .on_click(cx.listener(move |app, _, w, cx| {
            if !app.sending
                && app.form.is_none()
                && app.has_inbox_panel()
                && seen == Observation::capture(&app.shown)
                && app
                    .inbox_entries()
                    .any(|(_, r)| r.id == id && app.matches_receipt(r))
            {
                app.nav.inbox_focus = Some(id);
                app.mail.reading = true;
                w.focus(&app.focus, cx);
                cx.notify();
            }
        }))
        .into_any_element()
    }

    fn receipt_icon(&self, id: Id) -> Icon {
        self.mail
            .index
            .sources(id)
            .first()
            .map_or(Icon::Inbox, |s| s.origin.icon())
    }

    pub(super) fn inbox_selection(&self) -> Option<&WorkItem> {
        let selected = self.nav.inbox_focus.or_else(|| self.nav.inbox_target())?;
        self.inbox_entries()
            .find(|(_, item)| item.id == selected && self.matches_receipt(item))
            .map(|(_, item)| item)
    }

    fn inbox_reader(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let reader = column().flex_1();
        let mut header = pane::header("收件原文");
        let Some(item) = self.inbox_selection() else {
            return reader.child(header).child(
                column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .child(caption("选择一条收件查看原文")),
            );
        };
        let id = item.id;
        let home = item.home;
        let path = scope_caption(&self.shown, home);
        let entries = self.mail.index.sources(id);
        let failed = self.mail.index.failed.contains(&id);
        if !failed {
            header = header.child(
                control("copy-inbox-original")
                    .child(icon(Icon::Duplicate, colors().subtle))
                    .aria_label("复制收件原文")
                    .tooltip(|w, cx| calendar::hover_note("复制收件原文").build(w, cx))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.inbox_selected(id)
                            && let Some(text) = app.inbox_reference(id)
                        {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                        }
                    })),
            );
        }
        let sender = entries.first().map_or(&path, |e| &e.author);
        let reply = if self.mail.index.has_reply(id) {
            "继续草稿"
        } else {
            "起草回复"
        };
        let mut original = column()
            .id(format!("inbox-original-{id}"))
            .flex_1()
            .overflow_y_scroll()
            .pt(px(26.))
            .px(px(width * 0.05))
            .pb(px(65.))
            .child(
                row()
                    .self_start()
                    .min_w_0()
                    .max_w_full()
                    .flex_none()
                    .h(px(24.))
                    .px_2()
                    .rounded(px(4.))
                    .bg(rgb(colors().soft))
                    .child(icon(Icon::Folder, colors().subtle))
                    .child(caption(path.clone()).min_w_0().truncate())
                    .child(
                        mono(short_code(id))
                            .id("inbox-original-id")
                            .flex_none()
                            .text_size(px(11.))
                            .tooltip(move |w, cx| {
                                calendar::hover_note(&id.to_string()).build(w, cx)
                            }),
                    ),
            )
            .child(
                div()
                    .mt(px(16.))
                    .mb(px(16.))
                    .flex_none()
                    .whitespace_normal()
                    .text_size(px(22.))
                    .line_height(px(33.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(item.title.clone())
                    .contain_text_selection(format!("inbox-reader-text-{id}")),
            )
            .child(
                row()
                    .flex_none()
                    .pb(px(8.))
                    .child(
                        row()
                            .size(px(34.))
                            .flex_none()
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(colors().soft))
                            .child(icon(self.receipt_icon(id), colors().subtle)),
                    )
                    .child(
                        column()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(20.))
                                    .whitespace_normal()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(sender.clone()),
                            )
                            .child(caption(self.inbox_source(item))),
                    )
                    .when(!failed, |r| {
                        r.child(
                            outline("reader-reply")
                                .child(icon(Icon::Edit, colors().subtle))
                                .child(reply)
                                .on_click(cx.listener(move |a, _, w, cx| a.edit_reply(id, w, cx))),
                        )
                    }),
            )
            .child(pane::rule());
        if let Some(source) = entries.first() {
            original = original.child(
                div()
                    .flex_none()
                    .mt_2()
                    .mb_4()
                    .text_size(px(14.))
                    .line_height(px(25.))
                    .whitespace_normal()
                    .child(source.text.clone())
                    .contain_text_selection(format!("original-body-{id}")),
            );
        }
        if failed {
            original = original.child(
                caption("本机依据读取失败，请检查状态目录。").text_color(rgb(colors().amber)),
            );
        } else {
            original = original.child(
                row()
                    .flex_none()
                    .mt_2()
                    .child(
                        div()
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("原始来源 · {}", entries.len())),
                    )
                    .child(caption("仅本机").flex_1().truncate())
                    .child(
                        control("reader-add-evidence")
                            .px_1()
                            .text_color(rgb(colors().accent))
                            .child(icon(Icon::Plus, colors().accent))
                            .child("补充依据")
                            .on_click(cx.listener(move |a, _, w, cx| a.add_evidence(id, w, cx))),
                    ),
            );
            for (i, source) in entries.iter().enumerate() {
                let label = if i == 0 {
                    "上方原文"
                } else {
                    source.text.as_str()
                };
                original = original.child(
                    control(("reader-origin", i))
                        .justify_start()
                        .w_full()
                        .px_0()
                        .h(px(40.))
                        .rounded_none()
                        .border_t_1()
                        .border_color(rgb(colors().rule))
                        .child(icon(source.origin.icon(), colors().subtle))
                        .child(
                            div()
                                .max_w(px(width * 0.33))
                                .truncate()
                                .child(source.author.clone()),
                        )
                        .child(caption(label).flex_1().truncate())
                        .when(source.reported, |r| {
                            r.child(
                                caption("转述 · 未核实")
                                    .text_color(rgb(colors().amber))
                                    .flex_none(),
                            )
                        })
                        .child(icon(Icon::Right, colors().muted))
                        .on_click(cx.listener(move |a, _, w, cx| a.view_evidence(id, w, cx))),
                );
            }
        }
        original = original.child(self.work_resource_links(id, cx).mt(px(10.)));
        if let Some(env) = self.room.visible_env(&self.shown) {
            // A membership does not grant access to its scope.
            let mut related = env
                .members
                .iter()
                .filter(|m| {
                    m.item == id
                        && m.scope != home
                        && self.shown.scopes.iter().any(|s| s.id == m.scope)
                })
                .peekable();
            if related.peek().is_some() {
                original = original.child(pane::group("同时收录于"));
                for member in related {
                    original = original.child(
                        row()
                            .flex_none()
                            .py_1()
                            .child(icon(Icon::Folder, colors().muted))
                            .child(
                                caption(scope_caption(&self.shown, member.scope))
                                    .flex_1()
                                    .whitespace_normal(),
                            ),
                    );
                }
            }
        }
        reader.child(header).child(original)
    }

    pub(in crate::desk::ui) fn inbox_inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let panel = inspect::inspector_panel("整理收件", width, cx);
        let mut footer = pane::footer().child(self.details_toggle(true, cx));
        let Some(item) = self.inbox_selection() else {
            return panel
                .child(caption("请选择一条收件查看原文。").p_5().flex_1())
                .child(footer);
        };
        let id = item.id;
        let mut body = column()
            .id(format!("inbox-detail-{id}"))
            .flex_1()
            .overflow_y_scroll()
            .p(px(16.))
            .gap(px(6.))
            .child(
                row()
                    .flex_none()
                    .min_h(px(28.))
                    .child(icon(self.receipt_icon(id), colors().accent))
                    .child(
                        title(format!("{} · {}", self.inbox_source(item), short_code(id)))
                            .text_size(px(14.)),
                    ),
            )
            .when(self.nav.compact_details, |r| {
                r.child(
                    div()
                        .text_size(px(13.))
                        .whitespace_normal()
                        .child(item.title.clone()),
                )
            })
            .child(pane::fact("归属", scope_caption(&self.shown, item.home)));
        if self.inbox_ready() {
            if self.can_move_inbox() {
                let app = cx.weak_entity();
                let seen = Arc::new(Observation::capture(&self.shown));
                let home = item.home;
                body = body.child(
                    row().gap_1().child(
                        Button::new(format!("move-inbox-{id}"))
                            .small()
                            .ghost()
                            .label("移动到其他范围")
                            .dropdown_caret(true)
                            .tooltip("改变收件归属，保留收件状态")
                            .dropdown_menu(move |mut menu, w, cx| {
                                menu = menu
                                    .scrollable(true)
                                    .max_h(w.viewport_size().height - px(64.));
                                let Some(owner) = app.upgrade() else {
                                    return menu;
                                };
                                let desk = &owner.read(cx).shown;
                                for scope in desk.scopes.iter().filter(|scope| scope.id != home) {
                                    let app = app.clone();
                                    let seen = seen.clone();
                                    let home = scope.id;
                                    menu = menu.item(
                                        PopupMenuItem::new(scope_caption(desk, home)).on_click(
                                            move |_, w, cx| {
                                                let _ = app.update(cx, |app, cx| {
                                                    app.triage(&seen, id, Triage::Move(home), w, cx)
                                                });
                                            },
                                        ),
                                    );
                                }
                                menu
                            }),
                    ),
                );
            }
            for (choice, text) in [(Triage::File, "转为工作"), (Triage::Schedule, "转并排期")]
            {
                let schedule = matches!(choice, Triage::Schedule);
                let seen = Observation::capture(&self.shown);
                let action = action_button(format!("file-{id}-{schedule}"), text, schedule)
                    .flex_1()
                    .px_1()
                    .on_click(cx.listener(move |app, _, w, cx| {
                        app.triage(&seen, id, choice, w, cx);
                    }));
                footer = footer.child(action);
            }
        } else {
            footer = footer.child(caption("当前无法整理，请核对权限与写入状态。").flex_1());
        }
        panel
            .child(
                body.child(pane::rule())
                    .child(self.inbox_suggestions(item, cx)),
            )
            .child(footer)
    }

    fn can_move_inbox(&self) -> bool {
        self.shown.is_owner()
            && self.shown.session_id().is_none()
            && self.shown.scopes.len() > 1
            && self
                .room
                .visible_env(&self.shown)
                .is_some_and(|env| env.editable)
    }

    pub(in crate::desk::ui) fn toggle_inbox_reader(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.has_inbox_panel()
            || self.form.is_some()
            || self.sending
            || self.nav.compact_details
        {
            return;
        }
        if self.inbox_selection().is_none() {
            self.mail.reading = false;
            self.nav.inbox_focus = self.queue().first().copied();
        }
        self.mail.reading = !self.mail.reading && self.nav.inbox_focus.is_some();
        w.focus(&self.focus, cx);
        cx.notify();
    }

    pub(super) fn inbox_panel(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let indices = self
            .inbox_entries()
            .filter(|(_, item)| self.matches_receipt(item))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let count = indices.len();
        let narrow = width < 640.;
        let show_list = if narrow {
            !self.mail.reading || self.inbox_selection().is_none()
        } else {
            self.list_visible(width)
        };
        let mut panel = column().flex_1();
        if let Some(receipt) = self.inbox_receipt(cx) {
            panel = panel.child(receipt);
        }
        if self.inbox_drafts.contains_key(&self.shown.scope)
            || self.room.visible_env(&self.shown).is_none()
            || (!self.inbox_ready() && self.form.is_none())
        {
            panel = panel.child(self.inbox_heading(count, cx).px_3().my_2());
        }
        let mut body = row().flex_1().min_h_0().items_stretch().gap_0();
        let mut remaining = width;
        if show_list {
            let track = if narrow {
                width
            } else {
                pane::list_width(self.viewport_width())
            };
            remaining -= track;
            let mut list = pane::frame(Role::List, track)
                .child(pane::header("收件箱"))
                .child(
                    row()
                        .px_2()
                        .mt_2()
                        .flex_none()
                        .child(self.sources_button(track, cx))
                        .child(div().flex_1())
                        .child(caption(format!("{count} 项")).pr_2()),
                );
            if !self.nav.query.is_empty() && !self.nav.finding {
                list = list.child(
                    control("clear-inbox-filter")
                        .mx_2()
                        .child(caption(self.nav.query.clone()).flex_1().truncate())
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|app, _, w, cx| {
                            if !app.sending && app.form.is_none() {
                                app.clear_search(w, cx);
                            }
                        })),
                );
            }
            // Virtual rows are keyed by the original UUID. Ignore a stale range
            // if the inventory has changed between layout and drawing.
            if count == 0 {
                let filtered = self.nav.origin.is_some() || !self.nav.query.is_empty();
                let empty = column()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(caption(if filtered {
                        "没有匹配的收件"
                    } else {
                        "收件箱已清空"
                    }))
                    .when(filtered, |r| {
                        r.child(
                            button("clear-origin", "查看全部收件")
                                .on_click(cx.listener(|a, _, w, cx| a.open_inbox(None, w, cx))),
                        )
                    });
                list = list.child(empty);
            } else {
                let seen = Observation::capture(&self.shown);
                list = list.child(
                    column().flex_1().px_2().child(
                        uniform_list(
                            "inbox-list",
                            count,
                            cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                                if seen != Observation::capture(&app.shown) || app.read_denied {
                                    return Vec::new();
                                }
                                range
                                    .filter_map(|index| {
                                        let item = app
                                            .room
                                            .visible_env(&app.shown)?
                                            .items
                                            .get(*indices.get(index)?)?;
                                        Some(app.inbox_row(item, track - 17., cx))
                                    })
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.nav.inbox_list)
                        .w_full()
                        .flex_1()
                        .min_h_0(),
                    ),
                );
            }
            let mut footer = pane::footer();
            if !narrow || count > 0 {
                footer = footer.child(self.list_toggle(true, cx));
            }
            if self.inbox_ready() {
                if !self.mail.has_import() && self.room.visible_env(&self.shown).is_some() {
                    footer = footer.child(self.import_button(cx));
                }
                footer = footer.child(
                    primary_button("inbox-add", "＋ 记收件")
                        .px_1()
                        .flex_1()
                        .on_click(cx.listener(|app, _, w, cx| app.new_capture(w, cx))),
                );
            }
            body = body.child(list.child(footer));
        }
        if remaining > 0. {
            let mut reader = self.inbox_reader(remaining, cx).relative();
            if !show_list {
                reader = reader.child(
                    div()
                        .absolute()
                        .bottom(px(12.))
                        .left(px(12.))
                        .child(self.list_toggle(false, cx)),
                );
            }
            body = body.child(reader);
        }
        panel.child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::{WorkItemStatus, workspace::Member};

    #[test]
    fn targeting_an_inbox_entry_matches_only_the_exact_id_even_with_duplicate_titles() {
        let home = Id::from_u128(11);
        let first = item(1, home, true);
        let mut other = item(2, home, true);
        other.title = first.title.clone();
        let mut nav = Navigation {
            filter: Filter::Inbox,
            query: first.id.to_string(),
            ..Default::default()
        };
        assert!(nav.matches_inbox(&first));
        assert!(!nav.matches_inbox(&other));
        other.title = nav.query.clone();
        assert!(!nav.matches_inbox(&other));
        nav.query.clear();
        assert!(nav.matches_inbox(&first));
        assert!(nav.matches_inbox(&other));
    }

    #[test]
    fn rechecking_a_changed_inbox_draft_never_switches_scope_item_or_epoch() {
        let mut desk = crate::desk::tests::desk();
        let id = Id::from_u128(21);
        let form = Form {
            page: Page::Board,
            slots: vec![],
            caption: String::new(),
            kind: FormKind::ScheduleInbox(id),
            context: DraftContext::new(&desk),
            day: desk.view.date,
        };
        Arc::make_mut(&mut desk.view).cursor.seq += 1;
        assert!(form.can_recheck_inbox(&desk, id));
        assert!(!form.can_recheck_inbox(&desk, Id::from_u128(22)));
        let original = desk.scope;
        desk.scope = Id::from_u128(55);
        assert!(!form.can_recheck_inbox(&desk, id));
        desk.scope = original;
        Arc::make_mut(&mut desk.view).cursor.epoch = Id::from_u128(87);
        assert!(!form.can_recheck_inbox(&desk, id));
    }

    pub(super) fn item(id: u128, home: Id, inbox: bool) -> WorkItem {
        WorkItem {
            extra_blocks: vec![],
            execution: Default::default(),
            id: Id::from_u128(id),
            home,
            rev: 1,
            title: "Meros 图例".into(),
            status: WorkItemStatus::Todo,
            inbox,
            due: None,
            block: None,
        }
    }

    #[test]
    fn inventory_includes_only_local_or_directly_collected_inbox_entries_once() {
        let root = Id::from_u128(1);
        let child = Id::from_u128(2);
        let mut env = Environment {
            cursor: Cursor {
                root,
                epoch: Id::from_u128(3),
                seq: 1,
                digest: String::new(),
            },
            date: "2026-12-21".parse().unwrap(),
            scopes: vec![],
            items: vec![
                item(10, root, true),
                item(11, child, true),
                item(12, root, false),
                item(13, child, true),
            ],
            resources: vec![],
            labels: Default::default(),
            members: vec![
                Member {
                    scope: root,
                    item: Id::from_u128(11),
                },
                Member {
                    scope: root,
                    item: Id::from_u128(10),
                },
            ],
            relations: vec![],
            today: Default::default(),
            editable: true,
        };
        assert_eq!(inbox_indices(&env, root), [0, 1]);
        assert_eq!(inbox_indices(&env, child), [1, 3]);
        env.items.swap(0, 1);
        assert_eq!(inbox_indices(&env, root), [1, 0]);
        env.items.swap(0, 1);
        env.items[1].inbox = false;
        assert_eq!(inbox_indices(&env, root), [0]);
        assert_eq!(inbox_indices(&env, child), [3]);
    }

    #[test]
    fn one_query_matches_the_same_title_and_identity_before_and_after_filing() {
        let mut row = item(11, Id::from_u128(2), true);
        let mut nav = Navigation::default();
        for inbox in [true, false] {
            row.inbox = inbox;
            for term in ["", "meros", "图例", &row.id.to_string()] {
                nav.query = term.into();
                assert!(nav.matches_query(&row));
            }
            nav.query = "不存在的收件".into();
            assert!(!nav.matches_query(&row));
        }
    }
}
