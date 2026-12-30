//! Window-only measurements. A receipt opens the same collapsed summary as the
//! inspector. The provider's account limits never become part of the ledger.
use super::*;
use crate::desk::{
    session::usage::{Group, LIMIT, Sample, Summary},
    ui::materials::Recipient,
};
use composer::dialogue::{elapsed, meter};
use mcbtodo_client::desk::AgentTurnInfo;

mod clear;
mod gauges;
#[cfg(test)]
mod tests;

pub(super) struct Sheet {
    recipient: Recipient,
    group: Group,
    inspect: Option<Id>,
    page: usize,
    clear: Option<clear::Pending>,
    scroll: ScrollHandle,
}

impl Sheet {
    fn new(desk: &Desk) -> Self {
        Self {
            recipient: Recipient::current(desk),
            group: Group::Thread,
            inspect: None,
            page: 0,
            clear: None,
            scroll: ScrollHandle::new(),
        }
    }

    fn go_to(&mut self, page: usize) {
        self.page = page;
        self.inspect = None;
        self.scroll.set_offset(Default::default());
    }

    fn matches(&self, desk: &Desk) -> bool {
        self.recipient == Recipient::current(desk)
    }
}

const PAGE: usize = 10;

fn is_current_report(info: AgentTurnInfo, turn: u64, receipt: Id, latest: Option<Id>) -> bool {
    info.id != 0 && info.id == turn && latest == Some(receipt)
}

fn model_label(name: &str) -> String {
    match name.split_once(" · ") {
        Some((agent, model)) => format!("{} · {model}", composer::agent_label(agent)),
        None => name.to_owned(),
    }
}

fn coverage(title: &str, reports: usize, turns: usize) -> String {
    if reports > 0 && reports < turns {
        format!("{title} · {reports}/{turns} 轮")
    } else {
        title.to_owned()
    }
}

fn figure(reports: usize, value: String) -> String {
    if reports == 0 {
        "未报告".into()
    } else {
        value
    }
}

fn measure(title: &str, total: String, reports: usize, turns: usize) -> Div {
    let label = figure(reports, total);
    column()
        .flex_1()
        .gap_1()
        .child(caption(coverage(title, reports, turns)).whitespace_normal())
        .child(
            div()
                .text_color(rgb(if reports > 0 {
                    colors().text
                } else {
                    colors().muted
                }))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(match label.chars().count() {
                    _ if reports == 0 => 14.,
                    0..=10 => 18.,
                    11..=14 => 15.,
                    _ => 12.,
                }))
                .line_height(px(24.))
                .whitespace_normal()
                .child(label),
        )
}

fn totals(s: &Summary, heading: Option<String>) -> Div {
    let single = s.turns == 1;
    let mut count = match (s.confirmed, s.turns) {
        (0, 1) => "待核对".to_owned(),
        (1, 1) => "已返回".to_owned(),
        (n, total) => format!("已返回 {n}/{total} 轮"),
    };
    if s.retries > 0 {
        count.push_str(&format!("  ·  重试提示 {} 次", s.retries));
    }
    column()
        .flex_none()
        .gap_2()
        .children(heading.map(|name| {
            caption(name)
                .whitespace_normal()
                .text_color(rgb(colors().text))
                .font_weight(FontWeight::MEDIUM)
        }))
        .child(
            row()
                .items_start()
                .gap_2()
                .child(measure(
                    if single {
                        "末次用量"
                    } else {
                        "用量合计"
                    },
                    format!("{} tokens", s.tokens),
                    s.reported,
                    s.turns,
                ))
                .child(measure(
                    if single {
                        "整轮耗时"
                    } else {
                        "耗时合计"
                    },
                    elapsed(s.duration_ms),
                    s.durations,
                    s.turns,
                )),
        )
        .child(caption(count).whitespace_normal())
}

// The input count sits under the context gauge. A one-turn summary already
// shows the last total, duration, and retries. Never sum native thread totals.
fn breakdown(info: &AgentTurnInfo, single: bool) -> Vec<(&'static str, String)> {
    let mut rows = Vec::new();
    if let Some(t) = info.tokens {
        if !single {
            rows.push(("末次用量", format!("{} tokens", t.last_total)));
        }
        rows.push(("输入中已缓存", format!("{} tokens", t.last_cached)));
        rows.push(("输出", format!("{} tokens", t.last_output)));
        if t.total != t.last_total {
            rows.push(("模型会话累计", format!("{} tokens", t.total)));
        }
    } else if !single {
        rows.push(("末次用量", "未报告".into()));
    }
    let m = info.metrics;
    if !single {
        rows.push((
            "整轮耗时",
            m.duration_ms
                .map(elapsed)
                .unwrap_or_else(|| "未报告".into()),
        ));
        if m.retries > 0 {
            rows.push(("重试提示", format!("{} 次", m.retries)));
        }
    }
    if m.tools > 0 {
        rows.push((
            "工具计时",
            format!("{}/{} 项有记录", m.timed_tools, m.tools),
        ));
        rows.push((
            "工具耗时合计",
            if m.timed_tools > 0 {
                elapsed(m.tool_ms)
            } else {
                "未报告".into()
            },
        ));
    }
    if m.rerouted {
        rows.push(("实际模型", "改道后未确认".into()));
    }
    if m.compacted {
        rows.push(("上下文", "程序已压缩".into()));
    }
    rows
}

fn details(info: &AgentTurnInfo, single: bool) -> Div {
    let rows = breakdown(info, single);
    column()
        .flex_none()
        .gap_2()
        .bg(rgb(colors().soft))
        .rounded(px(6.))
        .p(px(10.))
        .when(rows.is_empty(), |d| d.child(caption("本轮没有更多明细。")))
        .children(rows.into_iter().map(|(key, value)| {
            row()
                .flex_none()
                .justify_between()
                .flex_wrap()
                .child(caption(key))
                .child(
                    caption(value)
                        .text_color(rgb(colors().text))
                        .whitespace_normal(),
                )
        }))
}

impl Workbench {
    fn meter_allowed(&self) -> bool {
        self.page == Page::Chat
            && !self.read_denied
            && self.offline.is_none()
            && !self.parked()
            && !self.routing_chat()
    }

    pub(super) fn open_usage(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.meter_allowed()
            || self.session_composing(cx)
            || self.chat_input_composing(cx)
            || self.chat_panels.earlier.is_some()
        {
            return;
        }
        if !self.chat_panels.visible(false, self.viewport_width()) {
            self.toggle_chat_panel(false, w, cx);
        }
        self.chat_panels.usage = Some(Sheet::new(&self.shown));
        cx.notify();
    }

    fn usage_change(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut Sheet)) {
        if self.meter_allowed()
            && let Some(s) = self
                .chat_panels
                .usage
                .as_mut()
                .filter(|s| s.matches(&self.shown))
        {
            s.clear = None;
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
                        app.open_usage(w, cx)
                    }
                })),
        )
    }

    fn current_report(&self) -> Option<AgentTurnInfo> {
        // The SDK rechecks the program, service, model, project, and identity
        // for every read. Do not retain a stale snapshot across render passes.
        if !self.shown.agent_access().send || self.reconnect {
            return None;
        }
        self.shown.agent_turn_info()
    }

    pub(super) fn usage_details(&self, cx: &mut Context<Self>) -> Option<Div> {
        if !self.meter_allowed() {
            return None;
        }
        let info = self.current_report();
        let report = info.as_ref().map(meter).unwrap_or_default();
        if report.is_empty() && self.turns.ledger.recent(&self.shown).next().is_none() {
            return None;
        }
        let mut card = column().gap_2().flex_none();
        if let Some(i) = info.filter(|_| !report.is_empty()) {
            let mut line = Vec::new();
            if let Some(t) = i.tokens {
                line.push(format!("{} tokens", t.last_total));
            }
            if let Some(ms) = i.metrics.duration_ms {
                line.push(elapsed(ms));
            }
            if i.metrics.retries > 0 {
                line.push(if i.metrics.retrying {
                    format!("正在重试 · 第 {} 次", i.metrics.retries)
                } else {
                    format!("重试提示 {} 次", i.metrics.retries)
                });
            }
            card = card
                .child(section("本轮用量 · 程序回报"))
                .when(!line.is_empty(), |c| {
                    c.child(caption(line.join("  ·  ")).whitespace_normal())
                })
                .when(i.metrics.rerouted, |c| {
                    c.child(
                        caption("程序已改道，实际模型未确认。")
                            .whitespace_normal()
                            .text_color(rgb(colors().amber)),
                    )
                })
                .children(i.tokens.map(gauges::model))
                .children(gauges::account(i, &self.shown));
        }
        Some(
            card.child(
                control("usage-window")
                    .justify_start()
                    .px_0()
                    .child("查看本窗口记录")
                    .child(icon(Icon::Right, colors().info))
                    .aria_label(format!("查看本窗口记录。{}", report.join("。")))
                    .text_color(rgb(colors().info))
                    .on_click(cx.listener(|app, _, w, cx| app.open_usage(w, cx))),
            )
            .child(rule()),
        )
    }

    fn usage_row(
        &self,
        e: &Sample,
        label: &str,
        single: bool,
        latest: bool,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let id = e.id;
        let at =
            e.at.with_timezone(&self.shown.zone)
                .format("%m/%d %H:%M:%S")
                .to_string();
        let title = if single {
            "本轮明细"
        } else if e.delivered {
            "已返回"
        } else {
            "待核对"
        };
        let info = AgentTurnInfo {
            metrics: e.metrics,
            tokens: e.tokens,
            ..Default::default()
        };
        column()
            .flex_none()
            .gap_1()
            .child(
                control(format!("usage-sample-{id}"))
                    .px_0()
                    .gap(px(14.))
                    .h(px(
                        if self.viewport_width() <= crate::components::SMALL_WINDOW {
                            44.
                        } else {
                            38.
                        },
                    ))
                    .w_full()
                    .child(section(title))
                    .child(caption(at).flex_1())
                    .child(icon(
                        if expanded { Icon::Down } else { Icon::Right },
                        colors().muted,
                    ))
                    .on_click(cx.listener(move |app, _, _, cx| {
                        app.usage_change(cx, |s| s.inspect = (!expanded).then_some(id))
                    })),
            )
            .when(!single && (!latest || e.tokens.is_none()), |row| {
                row.child(caption(model_label(label)).whitespace_normal())
            })
            .when(expanded && !latest, |row| {
                row.children(e.tokens.map(gauges::model))
            })
            .when(expanded, |row| row.child(details(&info, single)))
    }

    pub(super) fn usage_panel(&self, cx: &mut Context<Self>) -> Option<Div> {
        let sheet = self
            .chat_panels
            .usage
            .as_ref()
            .filter(|s| s.matches(&self.shown) && self.meter_allowed())?;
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
                        s.go_to(0);
                    })
                }));
            if g == group {
                button = button
                    .bg(rgb(colors().select))
                    .text_color(rgb(colors().text))
                    .font_weight(FontWeight::MEDIUM);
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
            .track_scroll(&sheet.scroll)
            .gap_2()
            .p(px(14.))
            .text_size(px(12.))
            .line_height(px(19.));
        let thread = group == Group::Thread;
        if !thread {
            body = body.child(
                caption(if group == Group::Model {
                    "同范围、同项目 · 按所选模型和连接，改道另计"
                } else {
                    "同范围、同项目 · 按记录日期"
                })
                .whitespace_normal(),
            );
        }
        if summary.is_empty() {
            body = body.child(caption("暂时没有记录。"));
        }
        let pages = if thread {
            let labels = self.turns.ledger.model_labels(&self.shown);
            let entries: Vec<_> = self
                .turns
                .ledger
                .recent(&self.shown)
                .filter(|e| e.chat == self.shown.conversation_id())
                .collect();
            let single = entries.len() == 1;
            if let (Some(total), Some(latest)) = (summary.first(), entries.first()) {
                let latest_model = model_label(&labels(latest));
                let same_selection = latest.matches_selection(&self.shown);
                body = body
                    .when(!same_selection, |b| {
                        b.child(
                            caption("接收方已切换，最近一轮来自此前的选择。").whitespace_normal(),
                        )
                    })
                    .child(totals(total, single.then(|| latest_model.clone())))
                    .child(rule().my(px(5.)));
                if let Some(tokens) = latest.tokens {
                    body = body
                        .when(!single, |b| {
                            b.child(
                                caption(format!("最近一轮 · {latest_model}")).whitespace_normal(),
                            )
                        })
                        .child(gauges::model(tokens))
                        .child(rule().my(px(5.)));
                }
                if same_selection
                    && let Some(info) = self.current_report()
                    && is_current_report(
                        info,
                        latest.turn,
                        latest.id,
                        self.last_turn.as_ref().map(|t| t.id),
                    )
                    && let Some(account) = gauges::account(info, &self.shown)
                {
                    body = body.child(account).child(rule().my(px(5.)));
                }
            }
            for (index, entry) in entries
                .iter()
                .enumerate()
                .skip(sheet.page * PAGE)
                .take(PAGE)
            {
                body = body
                    .child(self.usage_row(
                        entry,
                        &labels(entry),
                        single,
                        index == 0,
                        sheet.inspect == Some(entry.id),
                        cx,
                    ))
                    .child(rule().my(px(4.)));
            }
            entries.len().div_ceil(PAGE)
        } else {
            for s in summary.iter().skip(sheet.page * PAGE).take(PAGE) {
                body = body
                    .child(totals(s, Some(model_label(&s.label))))
                    .child(rule());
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
                    |a, _, _, cx| a.usage_change(cx, |s| s.go_to(s.page.saturating_sub(1))),
                )))
            }
            if sheet.page + 1 < pages {
                bar = bar.child(control("usage-next").child("下一页").on_click(cx.listener(
                    move |a, _, _, cx| a.usage_change(cx, |s| s.go_to((s.page + 1).min(pages - 1))),
                )))
            }
            body = body.child(bar);
        }
        body = body.child(self.usage_footer(sheet, summary.is_empty(), cx));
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
                .child(rule().my_0())
                .child(body),
        )
    }
}
