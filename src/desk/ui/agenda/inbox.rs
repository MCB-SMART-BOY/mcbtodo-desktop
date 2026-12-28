//! A desk board intentionally omits inbox items. Use the inventory at the
//! same cursor, keeping them out of selection, completion and batch scheduling.
mod mail;
mod review;
mod store;
use super::*;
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
        let width = w.viewport_size().width.to_f64() as f32;
        let focus = if id.is_none() && self.chat_width(width) >= 900. {
            self.inbox_entries().next().map(|(_, item)| item.id)
        } else {
            id
        };
        self.nav.inbox_focus = focus;
        self.nav.inbox_list.scroll_to_item(0, ScrollStrategy::Top);
        self.nav.hide_details = focus.is_none();
        self.nav.compact_details = id.is_some() && self.needs_detail_sheet(w);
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
            "up" | "down" | "j" | "k" | "enter" | "o" => {}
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
        if matches!(key, "enter" | "o") {
            self.inspect_inbox(ids[n], w, cx);
        }
        cx.notify();
    }

    fn inspect_inbox(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some()
            || self.sending
            || !self.nav.in_inbox()
            || !self
                .inbox_entries()
                .any(|(_, r)| r.id == id && self.matches_receipt(r))
        {
            return;
        }
        self.nav.inbox_focus = Some(id);
        self.nav.hide_details = false;
        self.nav.compact_details = self.needs_detail_sheet(w);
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
            Triage::Move(home) => InboxAction::Move { id, home },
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
        self.nav.hide_details = true;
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
                    primary_button("save-capture", "记入收件箱")
                        .on_click(cx.listener(|app, _, w, cx| app.capture_note(w, cx))),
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
        let path = if self.mail.index.has_reply(id) {
            format!("草稿 · {path}")
        } else {
            path
        };
        let full = format!("{path}\n{}\n#{id}", item.title);
        let ink = if selected {
            colors().accent
        } else {
            colors().muted
        };
        // One 94 px message and its 3 px gutter per virtual row. Keep the
        // identity, original wording and real home visible even for namesakes.
        let message = column()
            .id(format!("inbox-row-{id}"))
            .w_full()
            .h(px(94.))
            .flex_none()
            .px(px(11.))
            .py(px(13.))
            .rounded(px(7.))
            .cursor_pointer()
            .aria_label(full.clone())
            .child(
                row()
                    .h(px(17.))
                    .gap(px(6.))
                    .child(icons::icon_at(
                        if self.mail.index.sources(id).is_empty() {
                            Icon::Inbox
                        } else {
                            self.mail.index.origin(id).icon()
                        },
                        ink,
                        14.,
                    ))
                    .child(
                        caption(self.inbox_source(item))
                            .text_size(px(11.))
                            .text_color(rgb(ink)),
                    )
                    .child(div().flex_1())
                    .child(
                        mono(short_code(id))
                            .text_size(px(11.))
                            .text_color(rgb(colors().muted)),
                    ),
            )
            .child(
                row().mt(px(7.)).mb(px(4.)).h(px(20.)).gap(px(8.)).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(13.))
                        .line_height(px(20.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(item.title.clone()),
                ),
            )
            .child(
                caption(path)
                    .text_color(rgb(colors().subtle))
                    .text_size(px(12.))
                    .line_height(px(20.))
                    .truncate(),
            )
            .tooltip(move |w, cx| calendar::hover_note(&full).build(w, cx))
            .on_click(cx.listener(move |app, _, w, cx| app.inspect_inbox(id, w, cx)));
        let message = if selected {
            message.bg(rgb(colors().select))
        } else {
            message.hover(|s| s.bg(rgb(colors().hover)))
        };
        column()
            .w(px(width))
            .h(px(97.))
            .child(message)
            .into_any_element()
    }

    pub(super) fn inbox_selection(&self) -> Option<&WorkItem> {
        let selected = self.nav.inbox_focus.or_else(|| self.nav.inbox_target())?;
        self.inbox_entries()
            .find(|(_, item)| item.id == selected && self.matches_receipt(item))
            .map(|(_, item)| item)
    }

    fn inbox_reader(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let reader = column().flex_1();
        let Some(item) = self.inbox_selection() else {
            return reader
                .items_center()
                .justify_center()
                .child(caption("选择一条收件查看原文"));
        };
        let id = item.id;
        let home = item.home;
        let path = scope_caption(&self.shown, home);
        let mut tools = row()
            .flex_none()
            .gap_1()
            .child(
                row()
                    .h(px(24.))
                    .px_2()
                    .gap(px(5.))
                    .rounded(px(4.))
                    .bg(rgb(colors().soft))
                    .child(icons::icon_at(Icon::Inbox, colors().subtle, 14.))
                    .child(
                        caption(self.inbox_source(item))
                            .text_size(px(11.))
                            .text_color(rgb(colors().subtle)),
                    ),
            )
            .child(div().flex_1())
            .child(
                control("copy-inbox-original")
                    .px_1()
                    .h(px(28.))
                    .child(icons::icon_at(Icon::Duplicate, colors().subtle, 16.))
                    .aria_label("复制收件原文")
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new("复制收件原文").build(w, cx)
                    })
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if app.inbox_selected(id)
                            && let Some(text) = app.inbox_reference(id)
                        {
                            cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(text));
                        }
                    })),
            );
        if self.form.is_none() && self.nav.hide_details {
            tools = tools.child(
                control("open-inbox-detail")
                    .h(px(28.))
                    .child(icons::icon_at(Icon::Pane, colors().subtle, 16.))
                    .child("整理")
                    .on_click(cx.listener(move |app, _, w, cx| app.inspect_inbox(id, w, cx))),
            );
        }
        // Render a source only if local evidence actually exists.
        let evidence = self.mail.index.sources(id).first();
        let mut original = column()
            .id(format!("inbox-original-{id}"))
            .flex_1()
            .overflow_y_scroll()
            .pt(px(26.))
            .px(px(width * 0.05))
            .pb(px(65.))
            .child(tools)
            .child(
                div()
                    .mt(px(16.))
                    .mb(px(20.))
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
                    .pb(px(17.))
                    .border_b_1()
                    .border_color(rgb(colors().rule))
                    .child(
                        row()
                            .flex_none()
                            .size(px(34.))
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(colors().soft))
                            .child(icon(Icon::Folder, colors().subtle)),
                    )
                    .child(
                        column()
                            .flex_1()
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .whitespace_normal()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(evidence.map_or(path, |e| e.author.clone())),
                            )
                            .child(
                                caption(format!("收件原文  ·  {}", short_code(id)))
                                    .id("inbox-original-id")
                                    .tooltip(move |w, cx| {
                                        calendar::hover_note(&id.to_string()).build(w, cx)
                                    })
                                    .text_size(px(11.)),
                            ),
                    ),
            );
        if let Some(source) = evidence {
            original = original.child(
                div()
                    .flex_none()
                    .mt_4()
                    .text_size(px(14.))
                    .line_height(px(25.))
                    .whitespace_normal()
                    .child(source.text.clone())
                    .contain_text_selection(format!("original-body-{id}")),
            );
        }
        if self.nav.hide_details {
            original = original.child(
                row()
                    .mt_4()
                    .flex_wrap()
                    .flex_none()
                    .child(
                        button(
                            "reader-reply",
                            if self.mail.index.has_reply(id) {
                                "继续草稿"
                            } else {
                                "起草回复"
                            },
                        )
                        .on_click(cx.listener(move |a, _, w, cx| a.edit_reply(id, w, cx))),
                    )
                    .child(
                        control("reader-origin")
                            .child(icon(Icon::File, colors().subtle))
                            .child("原始来源")
                            .on_click(cx.listener(move |a, _, w, cx| a.view_evidence(id, w, cx))),
                    ),
            );
        } else if evidence.is_none() {
            original = original.child(
                control("reader-add-evidence")
                    .mt_4()
                    .px_1()
                    .justify_start()
                    .child(icon(Icon::Plus, colors().muted))
                    .child("补充原始来源")
                    .on_click(cx.listener(move |a, _, w, cx| a.add_evidence(id, w, cx))),
            );
        }
        original = original.child(self.work_resource_links(id, cx).mt(px(10.)));
        if let Some(env) = self.room.visible_env(&self.shown) {
            // Only show memberships present in this inventory and also in
            // the visible scope directory. Membership alone grants no access.
            let related = env
                .members
                .iter()
                .filter_map(|m| {
                    if m.item != id || m.scope == home {
                        return None;
                    }
                    self.shown
                        .scopes
                        .iter()
                        .find(|s| s.id == m.scope)
                        .map(|s| scope_caption(&self.shown, s.id))
                })
                .collect::<Vec<_>>();
            if !related.is_empty() {
                original = original.child(caption("同时收录于").mt_5().mb_2().text_size(px(12.)));
                for scope in related {
                    original = original.child(
                        row()
                            .flex_none()
                            .py_1()
                            .child(icons::icon_at(Icon::Folder, colors().muted, 14.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .whitespace_normal()
                                    .text_size(px(13.))
                                    .child(scope),
                            ),
                    );
                }
            }
        }
        reader.child(original)
    }

    pub(in crate::desk::ui) fn inbox_inspector(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let panel = inspect::inspector_panel("整理收件", width, cx);
        let Some(item) = self.inbox_selection() else {
            return panel.child(caption("请选择一条收件查看原文。").p_5());
        };
        let id = item.id;
        let mut body = column()
            .id(format!("inbox-detail-{id}"))
            .flex_1()
            .overflow_y_scroll()
            .p(px(17.))
            .gap(px(10.))
            .child(self.inbox_suggestions(item, cx));
        let mut actions = row().w_full().gap_2();
        if self.inbox_ready() {
            if self.shown.is_owner()
                && self.shown.session_id().is_none()
                && self.shown.scopes.len() > 1
                && self
                    .room
                    .visible_env(&self.shown)
                    .is_some_and(|e| e.editable)
            {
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
            for (schedule, text) in [(false, "转为工作"), (true, "转并排期")] {
                let seen = Observation::capture(&self.shown);
                let action = action_button(format!("file-{id}-{schedule}"), text, schedule)
                    .flex_1()
                    .on_click(cx.listener(move |app, _, w, cx| {
                        let choice = if schedule {
                            Triage::Schedule
                        } else {
                            Triage::File
                        };
                        app.triage(&seen, id, choice, w, cx);
                    }));
                actions = actions.child(action);
            }
        }
        let mut footer = column()
            .flex_none()
            .border_t_1()
            .border_color(rgb(colors().rule))
            .p(px(15.))
            .gap(px(10.));
        if self.inbox_ready() {
            footer = footer
                .child(
                    caption("沿用原编号。排期可先预览再保存。")
                        .text_size(px(12.))
                        .line_height(px(20.)),
                )
                .child(actions);
        } else {
            footer = footer.child(caption("暂时无法整理，请核对当前权限与写入状态。"));
        }
        panel.child(body).child(footer)
    }

    pub(super) fn inbox_panel(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> (Div, bool) {
        let indices = self
            .inbox_entries()
            .filter(|(_, item)| self.matches_receipt(item))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let count = indices.len();
        let composing = self.inbox_drafts.contains_key(&self.shown.scope);
        let mut panel = column();
        if let Some(receipt) = self.inbox_receipt(cx) {
            panel = panel.child(receipt);
        }
        if composing
            || self.room.visible_env(&self.shown).is_none()
            || (!self.inbox_ready() && self.form.is_none())
        {
            panel = panel.child(self.inbox_heading(count, cx).px_3().my_2());
        }
        if count == 0 {
            if let Some(origin) = self.nav.origin {
                return (
                    panel.flex_1().child(
                        column()
                            .flex_1()
                            .items_center()
                            .justify_center()
                            .gap_3()
                            .child(caption(format!("{} · 暂无匹配收件", origin.label())))
                            .child(
                                button("clear-origin", "查看全部收件")
                                    .on_click(cx.listener(|a, _, w, cx| a.open_inbox(None, w, cx))),
                            ),
                    ),
                    true,
                );
            }
            return (panel.flex_none(), false);
        }

        // The available paper already excludes the shell, rail and inspector.
        // Preserve the 266/232/216 px message column until the reader would
        // become narrower than a useful text line. Small windows use the
        // existing full-screen inspector after selecting a message.
        let list_width = if width >= 750. {
            266.
        } else if width >= 620. {
            232.
        } else if width >= 530. {
            216.
        } else {
            width
        };
        let split = list_width < width;
        // Uniform list measures children with an intrinsic width. Give it the
        // exact inner track, excluding both 8 px gutters and the divider.
        let message_width = (list_width - if split { 17. } else { 16. }).max(1.);
        let heading = row()
            .flex_none()
            .h(px(30.))
            .px(px(9.))
            .child(
                caption(self.nav.origin.map_or("按归属排序", Origin::label))
                    .text_size(px(11.))
                    .flex_1(),
            )
            .child(caption(format!("{count} 项")).text_size(px(11.)))
            .when(self.nav.origin.is_some(), |row| {
                row.child(
                    control("all-origins")
                        .size(px(20.))
                        .px_0()
                        .aria_label("清除来源筛选")
                        .child(icon(Icon::Close, colors().muted))
                        .on_click(cx.listener(|a, _, w, cx| a.open_inbox(None, w, cx))),
                )
            });
        let mut messages = column().p(px(8.)).child(heading).child(
            uniform_list(
                "inbox-list",
                count,
                cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                    range
                        .filter_map(|index| {
                            let item = app
                                .room
                                .visible_env(&app.shown)?
                                .items
                                .get(*indices.get(index)?)?;
                            Some(app.inbox_row(item, message_width, cx))
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.nav.inbox_list)
            .w_full()
            .flex_1()
            .min_h_0(),
        );
        if height > 420. {
            messages = messages.child(
                caption("↑ ↓ 选择    Enter 查看    Esc 返回")
                    .flex_none()
                    .text_size(px(11.))
                    .px_2()
                    .py_1(),
            );
        }
        let mut body = row().flex_1().min_h_0().items_stretch().gap_0();
        if split {
            body = body
                .child(
                    messages
                        .flex_none()
                        .w(px(list_width))
                        .border_r_1()
                        .border_color(rgb(colors().rule)),
                )
                .child(self.inbox_reader(width, cx));
        } else {
            body = body.child(messages.flex_1());
        }
        (panel.flex_1().child(body), true)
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
