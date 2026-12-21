//! A desk board intentionally omits inbox items. Use the inventory at the
//! same cursor, keeping them out of selection, completion and batch scheduling.
use super::*;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::{DropdownMenu as _, PopupMenuItem},
};
use mcbtodo_client::{desk::Environment, model::workspace::WorkItem};
use std::collections::HashSet;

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

pub(in crate::desk::ui) fn inbox_indices(env: &Environment, scope: Id) -> Vec<usize> {
    let members: HashSet<_> = env
        .members
        .iter()
        .filter(|member| member.scope == scope)
        .map(|member| member.item)
        .collect();
    env.items
        .iter()
        .enumerate()
        .filter_map(|(index, item)| {
            (item.inbox && (item.home == scope || members.contains(&item.id))).then_some(index)
        })
        .collect()
}

impl Workbench {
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
                caption(format!("收件箱 · {}", scope_name(&self.shown, item.home)))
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
            return heading.child(caption("保存时才转为工作，取消后仍在收件箱。"));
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
                    .text_color(rgb(colors().blue))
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
            && matches!(self.nav.filter, Filter::All | Filter::Inbox)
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

    fn inbox_entries(&self) -> impl Iterator<Item = (usize, &WorkItem)> {
        self.room
            .visible_env(&self.shown)
            .into_iter()
            .flat_map(|env| {
                self.room
                    .inbox
                    .iter()
                    .filter_map(|&i| Some((i, env.items.get(i)?)))
            })
    }

    pub(in crate::desk::ui) fn item_counts(&self, visible: usize) -> (usize, usize) {
        let total = self.shown.view.rows.len();
        if self.page != Page::Board
            || self.nav.multi
            || self.room.visible_env(&self.shown).is_none()
        {
            return (visible, total);
        }
        let extra = if self.has_inbox_panel() {
            self.inbox_entries()
                .filter(|(_, item)| self.nav.matches_query(item))
                .count()
        } else {
            0
        };
        (visible + extra, total + self.room.inbox.len())
    }

    pub(in crate::desk::ui) fn show_inbox(
        &mut self,
        id: Id,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, item)) = self.inbox_entries().find(|(_, item)| item.id == id) else {
            self.notice = Some("请打开这条收件的所属范围再整理。".into());
            cx.notify();
            return;
        };
        let query = item.title.to_lowercase();
        self.set_mode(Mode::Items, window, cx);
        self.nav.filter = Filter::Inbox;
        self.nav.query = query;
        self.nav.reset_focus(Arc::make_mut(&mut self.shown));
        cx.notify();
    }

    fn new_capture(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.inbox_ready() {
            return;
        }
        let scope = self.shown.scope;
        let field = cx.new(|cx| InputState::new(w, cx).placeholder("先记下，稍后再整理"));
        cx.subscribe_in(&field, w, move |app, _, event: &InputEvent, w, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) && app.shown.scope == scope {
                app.capture_note(w, cx);
            }
        })
        .detach();
        self.nav.finding = false;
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
        if seen != &now || !self.inbox_entries().any(|(_, item)| item.id == id) {
            self.notice = Some("收件箱已变化，请重新选择。".into());
            cx.notify();
            return;
        }
        let action = match choice {
            Triage::Schedule => {
                let value = self.default_time(self.shown.view.date, 1);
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
            return;
        }
        match action {
            InboxAction::Capture(_) => {
                self.nav.filter = Filter::Inbox;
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
                self.inspect_visible_work(id, w, cx);
                self.notice = Some(if let Some(block) = schedule {
                    format!(
                        "已转为工作并排期 · {}",
                        block
                            .start
                            .with_timezone(&self.shown.zone)
                            .format("%m 月 %d 日 %H:%M")
                    )
                } else {
                    "已转为工作，可在详情中安排时间。".into()
                });
            }
            InboxAction::Move { home, .. } => {
                if home == self.shown.scope {
                    self.notice = Some("已移入当前范围的收件箱。".into());
                } else {
                    self.room.moved_inbox = Some(home);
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
                .child(primary(button("save-capture", "记入收件箱").on_click(
                    cx.listener(|app, _, w, cx| app.capture_note(w, cx)),
                )));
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
            heading = heading.child(caption(format!("收件箱 · {count} 项")));
        }
        if self.inbox_ready() {
            heading = heading.child(
                control("new-capture")
                    .text_color(rgb(colors().blue))
                    .child("＋ 记收件")
                    .on_click(cx.listener(|app, _, w, cx| app.new_capture(w, cx))),
            );
        }
        heading
    }

    fn inbox_row(&self, item: &WorkItem, width: f32, cx: &mut Context<Self>) -> Div {
        let id = item.id;
        let name = item.title.clone();
        let full = format!("{} · {}", scope_caption(&self.shown, item.home), name);
        let label = row().min_w_0().flex_1().child(
            div()
                .id(format!("inbox-name-{id}"))
                .truncate()
                .child(name)
                .tooltip(move |w, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(full.clone()).build(w, cx)
                }),
        );
        let mut actions = row().flex_none().gap_1();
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
                actions = actions.child(
                    Button::new(format!("move-inbox-{id}"))
                        .small()
                        .ghost()
                        .label("移入")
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
                );
            }
            for (schedule, text) in [(false, "转为工作"), (true, "转并排期")] {
                let seen = Observation::capture(&self.shown);
                actions = actions.child(
                    control(format!("file-{id}-{schedule}"))
                        .child(text)
                        .text_color(rgb(if schedule {
                            colors().blue
                        } else {
                            colors().text
                        }))
                        .on_click(cx.listener(move |app, _, w, cx| {
                            let choice = if schedule {
                                Triage::Schedule
                            } else {
                                Triage::File
                            };
                            app.triage(&seen, id, choice, w, cx)
                        })),
                );
            }
        }
        let line = if width < 520. { column() } else { row() };
        line.w_full()
            .border_b_1()
            .border_color(rgb(colors().rule))
            .h(px(if width < 520. { 72. } else { 44. }))
            .child(label)
            .child(actions)
    }

    pub(super) fn inbox_panel(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> (Div, bool) {
        let indices = self
            .inbox_entries()
            .filter(|(_, item)| self.nav.matches_query(item))
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let count = indices.len();
        let mut panel = column()
            .flex_none()
            .px(px(if width < 510. { 16. } else { 32. }))
            .child(self.inbox_heading(count, cx));
        if count > 0 {
            let row_height = if width < 520. { 72. } else { 44. };
            let available = if self.nav.filter == Filter::Inbox {
                height - 90.
            } else {
                height * 0.33
            };
            let h = (row_height * count as f32).min(available.max(row_height));
            panel = panel.child(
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
                                Some(app.inbox_row(item, width, cx).into_any_element())
                            })
                            .collect::<Vec<_>>()
                    }),
                )
                .flex_none()
                .w_full()
                .h(px(h)),
            );
        }
        (panel, count > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::{WorkItemStatus, workspace::Member};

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

    fn item(id: u128, home: Id, inbox: bool) -> WorkItem {
        WorkItem {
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
