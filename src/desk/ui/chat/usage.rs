//! Details stay behind the receipt and in the existing context inspector.
//! Only the current SDK snapshot can display an account's reported limits.
use super::*;
use crate::desk::session::usage::{Group, LIMIT, Sample, Summary};
use composer::{
    dialogue::{elapsed, meter},
    state::Key,
};
use mcbtodo_client::desk::AgentTurnInfo;

pub(super) struct Sheet {
    key: Key,
    group: Group,
    inspect: Option<Id>,
    page: usize,
    clear: bool,
}

const PAGE: usize = 10;

fn lines(values: Vec<String>) -> Div {
    column()
        .flex_none()
        .gap(px(2.))
        .children(values.into_iter().map(|s| {
            caption(s)
                .whitespace_normal()
                .line_height(px(19.))
                .flex_none()
        }))
}

fn model_label(name: &str) -> String {
    match name.split_once(" · ") {
        Some((agent, model)) => format!("{} · {model}", composer::agent_label(agent)),
        None => name.to_owned(),
    }
}

fn measure(title: &str, total: String, reports: usize, turns: usize) -> Div {
    let legend = if reports > 0 && reports < turns {
        format!("{title} · {reports}/{turns} 轮")
    } else {
        title.to_owned()
    };
    let label = if reports == 0 {
        "未报告".to_owned()
    } else {
        total
    };
    column()
        .flex_1()
        .min_w_0()
        .gap_1()
        .child(caption(legend).whitespace_normal())
        .child(
            div()
                .text_color(rgb(colors().text))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(if label.chars().count() < 13 { 15. } else { 12. }))
                .whitespace_normal()
                .child(label),
        )
}

fn totals(s: &Summary, group: Group) -> Div {
    let mut count = format!("已返回 {} / {} 轮", s.confirmed, s.turns);
    if s.retries > 0 {
        count.push_str(&format!(" · 重试提示 {} 次", s.retries));
    }
    column()
        .flex_none()
        .gap_2()
        .when(group != Group::Thread, |card| {
            card.child(
                caption(model_label(&s.label))
                    .whitespace_normal()
                    .text_color(rgb(colors().text)),
            )
        })
        .child(
            row()
                .items_start()
                .gap_2()
                .child(measure(
                    "末次用量合计",
                    format!("{} tokens", s.tokens),
                    s.reported,
                    s.turns,
                ))
                .child(measure(
                    "整轮耗时合计",
                    elapsed(s.duration_ms),
                    s.durations,
                    s.turns,
                )),
        )
        .child(caption(count).whitespace_normal())
}

impl Workbench {
    fn meter_allowed(&self) -> bool {
        self.page == Page::Chat
            && !self.read_denied
            && self.offline.is_none()
            && !self.parked()
            && !self.routing_chat()
    }

    fn open_usage(&mut self, id: Option<Id>, w: &mut Window, cx: &mut Context<Self>) {
        if !self.meter_allowed()
            || self.session_composing(cx)
            || self.input.read(cx).is_composing()
            || self.chat_panels.earlier.is_some()
        {
            return;
        }
        if !self.chat_panels.visible(false, self.viewport_width()) {
            self.toggle_chat_panel(false, w, cx);
        }
        self.chat_panels.usage = Some(Sheet {
            key: Key::of(&self.shown),
            group: Group::Thread,
            inspect: id,
            page: 0,
            clear: false,
        });
        cx.notify();
    }

    fn usage_change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Sheet)) {
        if self.meter_allowed()
            && let Some(s) = self
                .chat_panels
                .usage
                .as_mut()
                .filter(|s| s.key == Key::of(&self.shown))
        {
            s.clear = false;
            f(s);
            cx.notify();
        }
    }

    pub(super) fn usage_badge(&self, id: Id, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        if !self.meter_allowed() || self.live.is_some() {
            return None;
        }
        let e = self
            .turns
            .ledger
            .recent(&self.shown)
            .find(|r| r.chat == self.shown.conversation_id() && r.id == id)?;
        let title = match (e.metrics.duration_ms, e.tokens) {
            (Some(ms), _) => format!("{} · 用量", elapsed(ms)),
            (None, Some(t)) => format!("{} tokens", t.last_total),
            _ if e.metrics == Default::default() => return None,
            _ => "执行详情".into(),
        };
        Some(
            control("turn-stats")
                .child(title)
                .text_color(rgb(colors().muted))
                .on_click(cx.listener(move |app, _, w, cx| {
                    if app.last_turn.as_ref().is_some_and(|r| r.id == id) {
                        app.open_usage(Some(id), w, cx)
                    }
                })),
        )
    }

    pub(super) fn usage_details(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.meter_allowed() {
            return None;
        }
        let values = self
            .shown
            .agent_turn_info()
            .as_ref()
            .map(meter)
            .unwrap_or_default();
        if values.is_empty() && self.turns.ledger.recent(&self.shown).next().is_none() {
            return None;
        }
        let mut card = column().gap_1().flex_none();
        if !values.is_empty() {
            card = card
                .child(section("本轮用量 · 程序回报"))
                .child(lines(values));
        }
        Some(
            card.child(
                control("usage-window")
                    .child("查看本窗口记录")
                    .text_color(rgb(colors().info))
                    .on_click(cx.listener(|app, _, w, cx| app.open_usage(None, w, cx))),
            )
            .child(rule()),
        )
    }

    fn usage_row(&self, e: &Sample, expanded: bool, cx: &mut Context<Self>) -> Div {
        let id = e.id;
        let at =
            e.at.with_timezone(&self.shown.zone)
                .format("%m/%d %H:%M:%S");
        let state = if e.delivered {
            "已返回"
        } else {
            "待核对"
        };
        let mut card = column()
            .flex_none()
            .min_w_0()
            .gap_1()
            .child(
                control(format!("usage-sample-{id}"))
                    .px_0()
                    .justify_start()
                    .w_full()
                    .child(format!("{at} · {state}"))
                    .child(icon(
                        if expanded { Icon::Down } else { Icon::Right },
                        colors().muted,
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.usage_change(cx, |s| s.inspect = (!expanded).then_some(id))
                    })),
            )
            .child(caption(model_label(&e.model)).whitespace_normal());
        if expanded {
            let current = self.shown.agent_turn_info().filter(|info| {
                info.id == e.turn && self.last_turn.as_ref().is_some_and(|t| t.id == id)
            });
            let mut details = meter(&AgentTurnInfo {
                primary: current.and_then(|v| v.primary),
                secondary: current.and_then(|v| v.secondary),
                tokens: e.tokens,
                metrics: e.metrics,
                ..Default::default()
            });
            if details.is_empty() {
                details.push("这轮未收到用量或计时。".into())
            }
            card = card.child(lines(details));
        }
        card
    }

    pub(super) fn usage_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let sheet = self
            .chat_panels
            .usage
            .as_ref()
            .filter(|s| s.key == Key::of(&self.shown) && self.meter_allowed())?;
        let group = sheet.group;
        let summary = self.turns.ledger.summary(&self.shown, group);
        let mut tabs = row().flex_none().gap_1();
        for (id, g, label) in [
            ("this", Group::Thread, "本会话"),
            ("model", Group::Model, "按模型"),
            ("day", Group::Day, "按日期"),
        ] {
            let mut button = control(id)
                .flex_1()
                .min_w_0()
                .px_0()
                .justify_center()
                .child(label)
                .on_click(cx.listener(move |app, _, _, cx| {
                    app.usage_change(cx, |s| {
                        s.group = g;
                        s.inspect = None;
                        s.page = 0;
                    })
                }));
            if g == group {
                button = button.bg(rgb(colors().select));
            }
            tabs = tabs.child(button);
        }
        let mut body = column()
            .id(match group {
                Group::Thread => "usage-this",
                Group::Model => "usage-model",
                Group::Day => "usage-date",
            })
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .gap_2()
            .p(px(14.))
            .text_size(px(12.))
            .line_height(px(19.));
        let thread = group == Group::Thread;
        if !thread {
            body = body.child(caption("本工作范围 · 同一项目").whitespace_normal());
        }
        if summary.is_empty() {
            body = body.child(caption("暂时没有记录。"));
        }
        let pages = if thread {
            let entries: Vec<_> = self
                .turns
                .ledger
                .recent(&self.shown)
                .filter(|e| e.chat == sheet.key.chat)
                .collect();
            if let Some(total) = summary.first() {
                body = body.child(totals(total, group)).child(rule())
            }
            for entry in entries.iter().skip(sheet.page * PAGE).take(PAGE) {
                body = body
                    .child(self.usage_row(entry, sheet.inspect == Some(entry.id), cx))
                    .child(rule());
            }
            entries.len().div_ceil(PAGE)
        } else {
            for s in summary.iter().skip(sheet.page * PAGE).take(PAGE) {
                body = body.child(totals(s, group)).child(rule());
            }
            summary.len().div_ceil(PAGE)
        };
        if pages > 1 || sheet.page > 0 {
            let mut bar =
                row()
                    .flex_none()
                    .child(caption(format!("{} / {}", sheet.page + 1, pages.max(1))));
            if sheet.page > 0 {
                bar = bar.child(control("usage-prev").child("上一页").on_click(cx.listener(
                    |a, _, _, cx| a.usage_change(cx, |s| s.page = s.page.saturating_sub(1)),
                )))
            }
            if sheet.page + 1 < pages {
                bar = bar.child(control("usage-next").child("下一页").on_click(cx.listener(
                    move |a, _, _, cx| a.usage_change(cx, |s| s.page = (s.page + 1).min(pages - 1)),
                )))
            }
            body = body.child(bar);
        }
        body=body.child(caption(format!("每轮取末次回报，缺数不计。耗时可能重叠。模型按所选配置分组。仅留最近 {LIMIT} 轮，关窗清空。")).whitespace_normal());
        if !summary.is_empty() {
            let clear = sheet.clear;
            if clear {
                body = body.child(
                    caption("清除本窗口中同范围、同项目的各会话统计。当前程序回报和会话原文保留。")
                        .whitespace_normal(),
                )
            }
            body = body.child(
                control("clear-stats")
                    .child(if clear {
                        "确认清除统计"
                    } else {
                        "清除窗口统计…"
                    })
                    .text_color(rgb(if clear { colors().red } else { colors().muted }))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        if !clear {
                            return app.usage_change(cx, |s| s.clear = true);
                        }
                        if app.meter_allowed()
                            && app
                                .chat_panels
                                .usage
                                .as_ref()
                                .is_some_and(|s| s.clear && s.key == Key::of(&app.shown))
                        {
                            app.turns.ledger.clear(&app.shown);
                            app.usage_change(cx, |s| {
                                s.page = 0;
                                s.inspect = None
                            });
                        }
                    })),
            );
        }
        Some(
            column()
                .flex_1()
                .min_h_0()
                .child(
                    pane::bar().pl(px(8.)).child(
                        control("usage-back")
                            .child(icon(Icon::Left, colors().subtle))
                            .child("本窗口用量")
                            .on_click(cx.listener(|app, _, _, cx| {
                                app.chat_panels.usage = None;
                                cx.notify()
                            })),
                    ),
                )
                .child(tabs.px(px(12.)).py(px(6.)))
                .child(rule())
                .child(body),
        )
    }
}
