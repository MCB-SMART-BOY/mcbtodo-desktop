//! Event policy adapted from e-agent's presentation spec (desktop notifications).
//! Only the local activity panel can show titles. A system click can request a
//! return to a still-current conversation, never an answer or an action grant.
use super::*;
use crate::desk::session::signals::{Alert, Channel};
use gpui_kit::{WeakEntity, WindowId};

#[derive(Default)]
struct Targets(HashMap<Id, (WindowId, WeakEntity<Workbench>)>);
impl gpui_kit::Global for Targets {}

fn tag(id: Id) -> String {
    format!("mcbtodo-session-{id}")
}

fn withdraw(entity: gpui_kit::EntityId, keep: impl Fn(Id) -> bool, cx: &mut App) {
    if !cx.has_global::<Targets>() {
        return;
    }
    let mut stale = Vec::new();
    cx.global_mut::<Targets>().0.retain(|id, (_, owner)| {
        if owner.entity_id() != entity || keep(*id) {
            return true;
        }
        stale.push(*id);
        false
    });
    for id in stale {
        cx.dismiss_system_notification(&tag(id)).detach();
    }
}

fn install(cx: &mut App) {
    if cx.has_global::<Targets>() {
        return;
    }
    cx.set_global(Targets::default());
    cx.on_system_notification_response(|response, cx| {
        if response.action_id.is_some() {
            return;
        }
        let Some(id) = response
            .tag
            .strip_prefix("mcbtodo-session-")
            .and_then(|s| s.parse::<Id>().ok())
        else {
            return;
        };
        let Some((window, owner)) = cx.global_mut::<Targets>().0.remove(&id) else {
            return;
        };
        let Some(handle) = cx.windows().into_iter().find(|h| h.window_id() == window) else {
            return;
        };
        let _ = handle.update(cx, |_, w, cx| {
            let _ = owner.update(cx, |app, cx| {
                if !app.valid_alert(id) {
                    return;
                }
                w.activate_window();
                if app.settings.is_none()
                    && app.activity_focus.is_none()
                    && app.palette.is_none()
                    && app.lookup.is_none()
                    && !app.weekly.is_open()
                    && !app.panels.drawer
                    && app.close_focus.is_none()
                    && app.model_picker.is_none()
                    && app.chat_drawer(w).is_none()
                    && !app.ai_search_open()
                {
                    app.visit_alert(id, w, cx);
                }
            });
        });
    });
}

impl Workbench {
    pub(in crate::desk::ui) fn sync_chat_signals(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let active = w.is_window_active();
        let reading = (active
            && self.page == Page::Chat
            && self.follow_latest
            && !self.parked()
            && self.activity_focus.is_none()
            && self.settings.is_none()
            && self.palette.is_none()
            && self.lookup.is_none()
            && !self.weekly.is_open()
            && self.close_focus.is_none()
            && self.model_picker.is_none()
            && !self.panels.drawer
            && self.chat_drawer(w).is_none()
            && !self.ai_search_open())
        .then(|| self.shown.conversation_id());
        let events = self.chat_events();
        let alerts = self.turns.signals.sync(events, reading, active);
        let window = w.window_handle().window_id();
        withdraw(
            cx.entity_id(),
            |id| {
                self.turns
                    .signals
                    .by_tag(id)
                    .is_some_and(|e| self.turns.signals.enabled(e.channel()))
            },
            cx,
        );
        if alerts.is_empty() {
            return;
        }
        install(cx);
        let owner = cx.weak_entity();
        let targets = &mut cx.global_mut::<Targets>().0;
        for a in &alerts {
            targets.insert(a.tag, (window, owner.clone()));
        }
        for Alert { tag: id, event, .. } in alerts {
            cx.show_system_notification(gpui_kit::SystemNotification {
                tag: tag(id).into(),
                title: "mcbtodo · 会话".into(),
                body: event.channel().body().into(),
                actions: vec![],
            });
        }
        w.request_attention();
    }

    pub(in crate::desk) fn watch_conversation_alerts(w: &mut Window, cx: &mut Context<Self>) {
        let id = cx.entity_id();
        cx.on_release(move |_, cx| withdraw(id, |_| false, cx))
            .detach();
        cx.observe_window_activation(w, |_, _, cx| cx.notify())
            .detach();
    }

    fn valid_alert(&self, id: Id) -> bool {
        self.turns
            .signals
            .by_tag(id)
            .is_some_and(|e| self.chat_events().contains(&e))
    }

    fn visit_alert(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(event) = self.turns.signals.by_tag(id)
            && self.valid_alert(id)
        {
            self.visit_chat(event.chat, w, cx);
        }
    }

    pub(super) fn visit_chat(&mut self, id: Id, w: &mut Window, cx: &mut Context<Self>) {
        if !self.can_route_chat()
            || self.session_composing(cx)
            || self.chat_input_composing(cx)
            || self.room.editing()
            || !self.chat_catalog().iter().any(|c| c.id == id)
        {
            return;
        }
        let scope = self.shown.scope;
        self.close_activity(w, cx);
        if self.page != Page::Chat {
            self.navigate(Page::Chat, w, cx);
        }
        if self.page != Page::Chat {
            return;
        }
        self.select_conversation(scope, id, w, cx);
        if self.shown.conversation_id() == id && !self.parked() {
            self.follow_latest = true;
            self.unread_reply = false;
            cx.notify();
        }
    }

    pub(super) fn chat_alerts(&self, cx: &mut Context<Self>) -> Option<Div> {
        let inbox = &self.turns.signals;
        inbox.activity().next()?;
        let catalog = self.chat_catalog();
        let mut list = column()
            .flex_none()
            .gap_1()
            .child(title("会话动态").px_2().text_size(px(14.)));
        for a in inbox.activity() {
            let id = a.tag;
            let label = catalog
                .iter()
                .find(|c| c.id == a.event.chat)
                .map(|c| c.title.as_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("新会话");
            list = list.child(
                pane::entry_inline(format!("chat-alert-{id}"), Icon::Chat, label, None, false)
                    .child(caption(a.event.channel().label()).text_color(rgb(colors().accent)))
                    .child(icon(Icon::Right, colors().muted))
                    .on_click(cx.listener(move |app, _, w, cx| {
                        let active = app
                            .turns
                            .signals
                            .activity()
                            .find(|a| a.tag == id)
                            .map(|a| a.event);
                        if let Some(event) = active
                            && app.chat_events().contains(&event)
                        {
                            app.visit_chat(event.chat, w, cx);
                        }
                    })),
            );
        }
        Some(list)
    }

    pub(super) fn chat_notification_options(&self, cx: &mut Context<Self>) -> Div {
        let inbox = &self.turns.signals;
        let n = Channel::ALL.iter().filter(|&&c| inbox.enabled(c)).count();
        let mut list = column().flex_none().child(
            pane::entry("chat-notify-options", Icon::Bell, "会话提醒", None, false)
                .child(caption(if n == 0 {
                    "已关闭".to_string()
                } else {
                    format!("开启 {n} 项")
                }))
                .child(icon(
                    if inbox.expanded {
                        Icon::Down
                    } else {
                        Icon::Right
                    },
                    colors().muted,
                ))
                .on_click(cx.listener(|app, _, _, cx| {
                    app.turns.signals.expanded ^= true;
                    cx.notify();
                })),
        );
        if inbox.expanded {
            list = list.child(
                caption("仅本窗口。切到其他应用时发送系统提醒，隐藏会话名和正文。")
                    .px_2()
                    .whitespace_normal()
                    .line_height(px(20.)),
            );
            for &channel in Channel::ALL {
                let on = inbox.enabled(channel);
                list = list.child(
                    pane::entry(
                        format!("signal-{channel:?}"),
                        Icon::Bell,
                        channel.label(),
                        None,
                        false,
                    )
                    .child(
                        caption(if on { "开启" } else { "关闭" }).text_color(rgb(if on {
                            colors().accent
                        } else {
                            colors().muted
                        })),
                    )
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.turns.signals.toggle(channel);
                        cx.notify();
                    })),
                );
            }
        }
        list
    }
}
