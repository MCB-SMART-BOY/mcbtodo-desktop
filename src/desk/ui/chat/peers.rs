//! A review point in the existing inspector, with no agent-to-agent
//! channel. Opening or waiting never adds any text to a request.
use super::*;
use crate::desk::{
    session::watch::{Stage, Ticket},
    ui::materials::Recipient,
};

fn display_name(title: &str, id: Id) -> String {
    let mut name = crate::reading::plain(title)
        .chars()
        .filter(|c| {
            !c.is_control() && !matches!(*c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .take(80)
        .collect::<String>();
    if name.trim().is_empty() {
        name = "新会话".into();
    }
    format!("#{} · {}", &id.to_string()[..6], name)
}

impl Workbench {
    pub(in crate::desk) fn report_peer(&mut self, chat: Id, turn: Id, cx: &mut Context<Self>) {
        if self.page == Page::Chat
            && let Some((ticket, stage)) = self.watched()
            && ticket.source == chat
            && ticket.turn == turn
        {
            let text = match stage {
                Stage::Reply => "等候的回复已到 · F4 查看",
                Stage::Returned => "已请求停止，仍有程序返回 · F4 查看",
                Stage::Stopped => "等候的那一轮已停止",
                Stage::Check => "等候的那一轮需要核对 · F4 查看",
                Stage::Waiting => return,
            };
            self.flash(FeedbackLine::Info(text), cx);
        }
    }

    fn peer_note(&self, ticket: Ticket) -> Option<String> {
        if self.sending || self.shown.confirm || self.routing_chat() || self.parked() {
            return None;
        }
        recap::peer_excerpt(&self.available_answer(ticket)?.messages)
    }

    pub(super) fn peer_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.background_replies()
            && self
                .turns
                .watches
                .get(self.shown.conversation_id())
                .is_none()
        {
            return None;
        }
        let catalog = self.catalog();
        let button = if self.viewport_width() < 700. || cfg!(target_os = "android") {
            44.
        } else {
            30.
        };
        let mut panel = column().flex_none().gap_1();
        let Some((ticket, state)) = self.watched() else {
            let mut present = false;
            for candidate in catalog {
                if let Some(t) = self.watch_target(candidate.id) {
                    if !present {
                        panel = panel.child(section("并行会话"));
                        present = true;
                    }
                    panel = panel.child(
                        row()
                            .flex_none()
                            .gap_1()
                            .child(
                                caption(display_name(&candidate.title, t.source))
                                    .min_w_0()
                                    .flex_1()
                                    .truncate(),
                            )
                            .child(
                                control(format!("wait-{}", t.source))
                                    .h(px(button))
                                    .child("等这一轮")
                                    .on_click(cx.listener(move |app, _, _, cx| {
                                        if app.wait_for_turn(t) {
                                            app.chat_panels.peer_excerpt = None;
                                            app.flash(
                                                FeedbackLine::Info("只等本轮结果，不会自动发送"),
                                                cx,
                                            );
                                        } else {
                                            app.flash(
                                                FeedbackLine::Info("会话已变化，请回原会话核对"),
                                                cx,
                                            );
                                        }
                                        cx.notify()
                                    })),
                            ),
                    );
                }
            }
            return present.then(|| panel.child(rule()));
        };
        let peer = catalog.iter().find(|row| row.id == ticket.source);
        let status = match state {
            Stage::Waiting => self.running_chat(ticket.source).unwrap_or("等候中"),
            Stage::Reply => "已回复",
            Stage::Returned => "请求停止后仍有返回",
            Stage::Stopped => "已停止",
            Stage::Check => "需核对",
        };
        let scope = self.shown.scope;
        let mut links = row().gap_1().flex_none();
        let title = peer.map_or("原会话", |c| c.title.as_str());
        panel = panel
            .child(
                row()
                    .gap_1()
                    .flex_none()
                    .child(section("等候的会话"))
                    .child(div().flex_1())
                    .child(caption(status).text_color(rgb(colors().info))),
            )
            .child(div().truncate().child(display_name(title, ticket.source)));
        if peer.is_some() {
            links = links.child(
                control("follow-wait")
                    .h(px(button))
                    .px_1()
                    .child("查看")
                    .on_click(cx.listener(move |app, _, w, cx| {
                        if app.watched().is_some_and(|(t, _)| t == ticket) {
                            app.select_conversation(scope, ticket.source, w, cx)
                        }
                    })),
            );
        }
        let revealed = self.chat_panels.peer_excerpt == Some(ticket);
        if state == Stage::Reply && !self.sending {
            if let Some(note) = self.peer_note(ticket) {
                links = links.child(
                    control("peek-wait")
                        .h(px(button))
                        .px_1()
                        .child(if revealed { "收起" } else { "看摘录" })
                        .on_click(cx.listener(move |app, _, _, cx| {
                            if app.peer_note(ticket).is_some() {
                                app.chat_panels.peer_excerpt = (!revealed).then_some(ticket);
                                cx.notify();
                            }
                        })),
                );
                if revealed {
                    let recipient = Recipient::current(&self.shown);
                    let label = if self.shown.agent_name() == "local" {
                        "放入本机草稿".into()
                    } else {
                        format!("放入 {} 草稿", agent_label(self.shown.agent_name()))
                    };
                    panel = panel
                        .child(
                            crate::reading::compact(
                                "peer-excerpt",
                                &crate::reading::written_source(&note),
                            )
                            .flex_none()
                            .text_color(rgb(colors().muted)),
                        )
                        .child(outline("insert-wait").h(px(button)).child(label).on_click(
                            cx.listener(move |app, _, w, cx| {
                                if app.chat_panels.peer_excerpt != Some(ticket)
                                    || Recipient::current(&app.shown) != recipient
                                    || app.peer_note(ticket).as_ref() != Some(&note)
                                {
                                    app.flash(
                                        FeedbackLine::Info("内容或接收方已变，请重新选择"),
                                        cx,
                                    );
                                    return;
                                }
                                if app.append_chat_note(&note, w, cx) {
                                    app.chat_panels.peer_excerpt = None;
                                    app.turns.watches.drop_ticket(ticket);
                                    if app.chat_drawer(w) == Some(false) {
                                        app.toggle_chat_panel(false, w, cx);
                                    }
                                }
                            }),
                        ));
                }
            } else {
                panel = panel.child(caption("请到原会话核对这一轮的内容。"));
            }
        }
        links = links.child(div().flex_1()).child(
            control("drop-wait")
                .h(px(button))
                .px_1()
                .child(if state == Stage::Waiting {
                    "不再等"
                } else {
                    "移除"
                })
                .on_click(cx.listener(move |app, _, _, cx| {
                    if app.shown.conversation_id() == ticket.home
                        && app.turns.watches.drop_ticket(ticket)
                    {
                        app.chat_panels.peer_excerpt = None;
                        cx.notify()
                    }
                })),
        );
        Some(panel.child(links).child(rule()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_peer_title_keeps_its_real_id_and_filters_bidi_before_truncating() {
        let title = format!("**{}**\u{202e}!", "影".repeat(79));
        let shown = display_name(&title, Id::from_u128(1));
        assert_eq!(shown, format!("#000000 · {}!", "影".repeat(79)));
        assert_eq!(
            display_name("\u{202e}\n", Id::from_u128(1)),
            "#000000 · 新会话"
        );
    }
}
