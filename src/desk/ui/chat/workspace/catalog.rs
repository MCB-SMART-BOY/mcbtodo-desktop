use super::*;
use gpui_kit::{
    Anchor, WeakEntity,
    component::{
        button::{Button, ButtonVariants as _},
        menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem},
        tooltip::Tooltip,
    },
};

#[derive(Clone)]
struct Target {
    reader: Observation,
    active: Id,
    id: Id,
}

impl Target {
    fn new(app: &Workbench, id: Id) -> Self {
        Self {
            reader: Observation::capture(&app.shown),
            active: app.shown.conversation_id(),
            id,
        }
    }
    fn current(&self, app: &Workbench) -> bool {
        app.page == Page::Chat
            && !app.read_denied
            && self.reader.same_scope(&app.shown)
            && self.active == app.shown.conversation_id()
            && app.catalog().iter().any(|c| c.id == self.id)
    }

    fn entry(
        &self,
        owner: &WeakEntity<Workbench>,
        name: impl Into<String>,
        action: Manage,
    ) -> PopupMenuItem {
        let target = self.clone();
        let owner = owner.clone();
        PopupMenuItem::new(name.into()).on_click(move |_, w, cx| {
            let _ = owner.update(cx, |app, cx| {
                if target.current(app) {
                    app.manage_tab(target.id, action, w, cx);
                }
            });
        })
    }

    fn popup(
        &self,
        mut menu: PopupMenu,
        owner: &WeakEntity<Workbench>,
        w: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        let Some(view) = owner.upgrade() else {
            return menu;
        };
        let app = view.read(cx);
        if !self.current(app) {
            return menu;
        }
        let mark = app.chat_mark(self.id);
        let open = app
            .current_book()
            .is_some_and(|b| b.tabs.open.contains(&self.id));
        let scope = app.shown.scope;
        let raw = app.chat_details;
        let has_messages = !app.shown.messages.is_empty();
        let recent = app.current_book().and_then(|b| {
            b.tabs
                .recent
                .iter()
                .find(|id| **id != self.active && !b.shelf.get(**id).hidden)
                .copied()
        });
        let can_hide = app.can_hide_chat(self.id, cx);
        let stoppable = app
            .running_turn_in(self.id)
            .filter(|_| app.running_chat(self.id) != Some("正在停止"));
        let groups = app
            .shown
            .scopes
            .iter()
            .filter(|s| s.id != scope)
            .map(|s| (s.id, app.shown.scope_path(s.id)))
            .collect::<Vec<_>>();
        let target = self.clone();
        menu = menu
            .min_w(px(184.))
            .max_w(px(290.))
            .scrollable(true)
            .max_h(w.viewport_size().height - px(64.));
        if self.active != self.id || app.parked() {
            menu = menu.item(self.entry(owner, "打开会话", Manage::Open));
        } else if !app.sending {
            menu = menu.item(self.entry(owner, "重命名…", Manage::Rename));
        }
        menu = menu
            .item(self.entry(
                owner,
                if mark.pinned {
                    "取消置顶"
                } else {
                    "置顶"
                },
                Manage::Pin,
            ))
            .item(self.entry(
                owner,
                if mark.follow {
                    "取消待跟进"
                } else {
                    "标为待跟进"
                },
                Manage::Follow,
            ));
        if self.active == self.id && !app.parked() {
            if has_messages {
                menu = menu.item(self.entry(
                    owner,
                    if raw {
                        "收起原始记录"
                    } else {
                        "查看原始记录"
                    },
                    Manage::ShowRaw(!raw),
                ));
            }
            if let Some(id) = recent {
                menu = menu.item(self.entry(owner, "上次会话    Ctrl Alt R", Manage::Recent(id)));
            }
        }
        if !groups.is_empty() || mark.group.is_some() {
            let owner = owner.clone();
            menu = menu.submenu("列表分组", w, cx, move |mut sub, w, _| {
                sub = sub
                    .max_w(px(320.))
                    .scrollable(true)
                    .max_h(w.viewport_size().height - px(80.))
                    .item(PopupMenuItem::new("仅整理列表，工作范围不变").disabled(true))
                    .item(
                        target
                            .entry(&owner, "当前范围", Manage::Group(None))
                            .checked(mark.group.is_none()),
                    );
                for (id, label) in &groups {
                    sub = sub.item(
                        target
                            .entry(&owner, label.clone(), Manage::Group(Some(*id)))
                            .checked(mark.group == Some(*id)),
                    );
                }
                sub
            });
        }
        if let Some(turn) = stoppable {
            menu = menu.item(self.entry(owner, "停止本轮回复", Manage::Stop(turn)));
        }
        menu = menu.separator();
        if open {
            menu = menu.item(self.entry(owner, "关闭标签", Manage::Close));
        }
        if mark.hidden {
            menu = menu.item(self.entry(owner, "恢复到列表", Manage::Restore));
        } else {
            menu = menu.item(
                self.entry(owner, "在本机隐藏", Manage::Hide)
                    .disabled(!can_hide),
            );
        }
        menu
    }
}

#[derive(Clone, Copy)]
enum Manage {
    Open,
    Pin,
    Follow,
    Group(Option<Id>),
    Close,
    Hide,
    Restore,
    Rename,
    Stop(Id),
    ShowRaw(bool),
    Recent(Id),
}

enum Line {
    Header(Id, String, usize),
    Item(Conversation, Option<bool>),
}

impl Workbench {
    pub(in crate::desk::ui::chat) fn active_chat_menu(
        &self,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = Target::new(self, self.shown.conversation_id());
        let owner = cx.weak_entity();
        Button::new("current-chat-menu")
            .ghost()
            .accessibility_label("会话操作")
            .tooltip("会话操作与原始记录")
            .child(icons::icon_at(Icon::More, colors().subtle, 16.))
            .size(px(if compact { 42. } else { 32. }))
            .dropdown_menu(move |menu, w, cx| target.popup(menu, &owner, w, cx))
            .anchor(Anchor::TopRight)
            .into_any_element()
    }

    pub(in crate::desk::ui::chat) fn catalog(&self) -> Vec<Conversation> {
        self.chat_catalog()
    }

    fn manage_tab(&mut self, id: Id, action: Manage, w: &mut Window, cx: &mut Context<Self>) {
        let scope = self.shown.scope;
        let mut m = self.chat_mark(id);
        match action {
            Manage::ShowRaw(show) => {
                if id == self.shown.conversation_id() {
                    self.chat_details = show;
                    cx.notify();
                }
                return;
            }
            Manage::Recent(id) => return self.select_conversation(scope, id, w, cx),
            Manage::Stop(turn) => {
                if self.running_turn_in(id) == Some(turn) {
                    self.stop_chat(id, cx)
                }
                return;
            }
            Manage::Open => return self.select_conversation(scope, id, w, cx),
            Manage::Rename => return self.edit_chat_name(w, cx),
            Manage::Pin => m.pinned = !m.pinned,
            Manage::Follow => m.follow = !m.follow,
            Manage::Group(group) => {
                if group.is_some_and(|g| !self.shown.scopes.iter().any(|s| s.id == g)) {
                    return;
                }
                m.group = group;
                self.chat_panels
                    .workspace
                    .book_mut(scope)
                    .folded
                    .remove(&group.unwrap_or(scope));
            }
            Manage::Close => return self.close_tab(id, false, w, cx),
            Manage::Hide => return self.close_tab(id, true, w, cx),
            Manage::Restore => m.hidden = false,
        }
        self.chat_panels.workspace.book_mut(scope).shelf.set(id, m);
        if self.chat_panels.search.is_some() {
            self.chat_panels.session_cursor = Some(id);
            if let Some(i) = session_index(&self.matching_sessions(cx), Some(id)) {
                self.chat_panels
                    .session_scroll
                    .scroll_to_item(i, ScrollStrategy::Nearest)
            }
        }
        cx.notify();
    }

    pub(in crate::desk::ui::chat) fn visible_group(&self, id: Id) -> Id {
        self.chat_mark(id)
            .group
            .filter(|g| self.shown.scopes.iter().any(|s| s.id == *g))
            .unwrap_or(self.shown.scope)
    }

    fn lines(&self, picker: bool, cx: &Context<Self>) -> Vec<Line> {
        if picker {
            let items = self.matching_sessions(cx);
            let cursor = session_index(&items, self.chat_panels.session_cursor);
            return items
                .into_iter()
                .enumerate()
                .map(|(i, s)| Line::Item(s, Some(cursor == Some(i))))
                .collect();
        }
        let mut groups = HashMap::<Id, Vec<Conversation>>::new();
        for s in self.ordered_sessions() {
            if !self.chat_mark(s.id).hidden || self.running_chat(s.id).is_some() {
                groups.entry(self.visible_group(s.id)).or_default().push(s);
            }
        }
        let mut rows = Vec::new();
        let scope = self.shown.scope;
        // An untouched list keeps the original title and two-line entries.
        if groups.len() == 1
            && let Some(items) = groups.remove(&scope)
        {
            return items.into_iter().map(|s| Line::Item(s, None)).collect();
        }
        for id in std::iter::once(scope).chain(
            self.shown
                .scopes
                .iter()
                .map(|s| s.id)
                .filter(|id| *id != scope),
        ) {
            let Some(items) = groups.remove(&id) else {
                continue;
            };
            let name = self.shown.scopes.iter().find(|s| s.id == id).map_or_else(
                || self.shown.scope_label(),
                |group| {
                    if self
                        .shown
                        .scopes
                        .iter()
                        .any(|g| g.id != id && g.name == group.name)
                    {
                        self.shown.scope_path(id)
                    } else {
                        group.name.clone()
                    }
                },
            );
            let label = if id == scope {
                "当前范围".to_owned()
            } else {
                name
            };
            rows.push(Line::Header(id, label, items.len()));
            let folded = self.current_book().is_some_and(|b| b.folded.contains(&id));
            // A collapsed group still exposes a pending decision and a stop in progress.
            rows.extend(
                items
                    .into_iter()
                    .filter(|s| !folded || self.running_chat(s.id).is_some())
                    .map(|s| Line::Item(s, None)),
            );
        }
        rows
    }

    pub(super) fn chat_badge(&self, id: Id) -> Option<(&'static str, u32)> {
        let c = colors();
        if let Some(status) = self.running_chat(id) {
            return Some(match status {
                "待批准" => ("待审批", c.amber),
                "回复中" => ("运行中", c.accent),
                "正在停止" => (status, c.muted),
                "需核对" => (status, c.amber),
                _ => (status, c.accent),
            });
        }
        if id == self.shown.conversation_id() && self.unread_reply
            || self
                .current_book()
                .and_then(|b| b.readings.get(&id))
                .is_some_and(|r| r.unread)
        {
            return Some(("新回复", c.accent));
        }
        if self.waiting_in_chat(id) > 0 {
            return Some(("待发送", c.muted));
        }
        let mark = self.chat_mark(id);
        if mark.hidden {
            Some(("已隐藏", c.muted))
        } else if mark.follow {
            Some(("待跟进", c.amber))
        } else {
            None
        }
    }

    fn catalog_item(
        &self,
        s: &Conversation,
        highlight: Option<bool>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = s.id;
        let scope = self.shown.scope;
        let current = self.shown.conversation_id();
        let active = !self.parked() && id == current;
        let picker = highlight.is_some();
        let selected = highlight.unwrap_or(active);
        let mark = self.chat_mark(id);
        let draft = self.drafts.0.contains_key(&(scope, id))
            || id == current && !self.input.read(cx).value().is_empty();
        let state = self.chat_badge(id);
        let c = colors();
        let note = match state {
            Some(("待发送", _)) => format!("待发 {}", self.waiting_in_chat(id)),
            Some((name, _)) => name.to_owned(),
            None if draft => "草稿".to_owned(),
            None => "本机会话".to_owned(),
        };
        let count = self.visible_log(id).map(transcript::message_count);
        let (lead, summary) = session_summary(active, &note, count);
        let summary = if picker && let Some(preview) = self.archive_preview(id, cx) {
            format!("正文 · {preview}")
        } else {
            summary
        };
        let mut tip = format!("{} · {summary}", s.title);
        if draft && state.is_some() {
            tip.push_str(" · 草稿");
        }
        if s.updated > 0
            && let Some(time) = chrono::DateTime::from_timestamp(s.updated, 0)
        {
            tip.push_str(
                &time
                    .with_timezone(&self.shown.zone)
                    .format(" · %m/%d %H:%M")
                    .to_string(),
            );
        }
        let owner = cx.weak_entity();
        let target = Target::new(self, id);
        let pin = target.clone();
        let popup = move |menu: PopupMenu, w: &mut Window, cx: &mut Context<PopupMenu>| {
            target.popup(menu, &owner, w, cx)
        };
        let mut line = pane::entry_mark_inline(
            format!("thread-{picker}-{id}"),
            icons::icon_at(
                lead,
                state.map_or(if selected { c.text } else { c.muted }, |(_, ink)| ink),
                15.,
            ),
            s.title.clone(),
            Some(summary.clone()),
            selected,
        )
        .aria_label(format!("{} · {summary}", s.title))
        .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
        .on_click(cx.listener(move |a, _, w, cx| {
            if a.shown.conversation_id() == current {
                a.select_conversation(scope, id, w, cx)
            }
        }));
        if picker || cfg!(target_os = "android") {
            line = line.child(
                Button::new(format!("thread-menu-{picker}-{id}"))
                    .ghost()
                    .accessibility_label("会话操作")
                    .tooltip("置顶、跟进、分组与隐藏")
                    .size(px(if cfg!(target_os = "android") {
                        44.
                    } else {
                        28.
                    }))
                    .child(icons::icon_at(Icon::More, c.muted, 15.))
                    .dropdown_menu(popup.clone())
                    .anchor(Anchor::TopRight),
            );
        } else {
            let label = if mark.pinned {
                "取消置顶"
            } else {
                "置顶"
            };
            line = line.child(
                control(format!("pin-chat-{picker}-{id}"))
                    .size(px(28.))
                    .px_0()
                    .aria_label(label)
                    .child(icons::icon_at(
                        Icon::Pin,
                        if mark.pinned { c.accent } else { c.muted },
                        14.,
                    ))
                    .tooltip(move |w, cx| Tooltip::new(label).build(w, cx))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        cx.stop_propagation();
                        if pin.current(app) {
                            app.manage_tab(id, Manage::Pin, w, cx);
                        }
                    })),
            );
        }
        line.context_menu(popup).into_any_element()
    }

    fn catalog_line(&self, line: &Line, cx: &mut Context<Self>) -> AnyElement {
        match line {
            Line::Item(s, cursor) => self.catalog_item(s, *cursor, cx),
            Line::Header(group, name, count) => {
                let id = *group;
                let scope = self.shown.scope;
                let folded = self.current_book().is_some_and(|b| b.folded.contains(&id));
                clickable(format!("chat-group-{id}"))
                    .w_full()
                    .h(px(pane::SUMMARY_HEIGHT))
                    .justify_start()
                    .px(px(6.))
                    .gap(px(7.))
                    .child(icons::icon_at(
                        if folded { Icon::Right } else { Icon::Down },
                        colors().muted,
                        13.,
                    ))
                    .child(caption(name.clone()).truncate().min_w_0().flex_1())
                    .child(caption(count.to_string()).pr(px(4.)))
                    .on_click(cx.listener(move |a, _, _, cx| {
                        if a.shown.scope != scope {
                            return;
                        }
                        let groups = &mut a.chat_panels.workspace.book_mut(scope).folded;
                        if !groups.remove(&id) {
                            groups.insert(id);
                        }
                        cx.notify();
                    }))
                    .into_any_element()
            }
        }
    }

    pub(in crate::desk::ui::chat) fn catalog_list(
        &self,
        picker: bool,
        cx: &mut Context<Self>,
    ) -> (Div, usize) {
        let lines = self.lines(picker, cx);
        let count = lines.len();
        let (id, scroll) = if picker {
            ("chat-picker", &self.chat_panels.session_scroll)
        } else {
            ("chat-threads", &self.chat_panels.dock_scroll)
        };
        let view = column()
            .min_h_0()
            .flex_1()
            .px_2()
            .py_1()
            .when(count == 0, |v| {
                v.child(
                    caption(if picker {
                        "没有匹配的会话"
                    } else {
                        "可通过查找找回隐藏会话"
                    })
                    .p_2(),
                )
            })
            .when(count > 0, |v| {
                v.child(
                    uniform_list(
                        id,
                        count,
                        cx.processor(move |app, range: std::ops::Range<usize>, _, cx| {
                            range
                                .filter_map(|i| lines.get(i).map(|l| app.catalog_line(l, cx)))
                                .collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(scroll)
                    .flex_1(),
                )
            });
        (view, count)
    }
}

// The SDK archive count excludes the current turn until its receipt arrives.
fn session_summary(active: bool, note: &str, count: Option<usize>) -> (Icon, String) {
    match note {
        "待审批" | "运行中" | "正在停止" => (Icon::Clock, note.into()),
        "需核对" => (Icon::Alert, note.into()),
        _ => (
            if active { Icon::Check } else { Icon::Chat },
            count.map_or_else(|| note.to_owned(), |n| format!("{note} · {n} 条消息")),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pending_turn_is_neither_checked_nor_counted_as_an_empty_archive() {
        for active in [true, false] {
            for status in ["待审批", "运行中", "正在停止"] {
                let (icon, text) = session_summary(active, status, Some(0));
                assert!(matches!(icon, Icon::Clock));
                assert_eq!(text, status);
            }
        }
        let (icon, text) = session_summary(true, "本机会话", Some(2));
        assert!(matches!(icon, Icon::Check));
        assert_eq!(text, "本机会话 · 2 条消息");
        assert_eq!(session_summary(false, "本机会话", None).1, "本机会话");
    }
}
