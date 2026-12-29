//! Keep the model's latest input distinct from provider-reported account limits.
//! Account data is read from the current turn only and never copied to a Sheet.
use super::*;
use chrono_tz::Tz;
use mcbtodo_client::desk::{Quota, TokenUsage};

pub(super) struct Share {
    pub label: String,
    pub fraction: Option<f32>,
    pub excess: bool,
}

pub(super) fn context(tokens: TokenUsage) -> Share {
    let input = tokens.last_input;
    let Some(window) = tokens.window.filter(|w| *w != 0) else {
        return Share {
            label: if tokens.window.is_some() {
                "上限为 0"
            } else {
                "上限未报告"
            }
            .into(),
            fraction: None,
            excess: false,
        };
    };
    // Use integers for the label, even at u64::MAX. A tiny positive value or
    // nearly full window must not round to an exact zero or a full window.
    let tenths = (u128::from(input) * 1000 + u128::from(window / 2)) / u128::from(window);
    let label = match tenths {
        _ if input > window => "超出上限".into(),
        _ if input == window => "100%".into(),
        _ if input == 0 => "0%".into(),
        0 => "< 0.1%".into(),
        1000 => "< 100%".into(),
        n if n.is_multiple_of(10) => format!("约 {}%", n / 10),
        n => format!("约 {}.{}%", n / 10, n % 10),
    };
    Share {
        label,
        fraction: Some(input.min(window) as f32 / window as f32),
        excess: input > window,
    }
}

pub(super) fn period(q: Quota) -> String {
    match q.minutes {
        None | Some(0) => "周期未报告".into(),
        Some(m) if m.is_multiple_of(1440) => format!("{} 天", m / 1440),
        Some(m) if m.is_multiple_of(60) => format!("{} 小时", m / 60),
        Some(m) => format!("{m} 分钟"),
    }
}

pub(super) fn reset(q: Quota, zone: Tz) -> Option<String> {
    let stamp = q.resets_at.filter(|t| *t > 0)?;
    let at = chrono::DateTime::<chrono::Utc>::from_timestamp(stamp, 0)?;
    Some(format!(
        "重置时间 {}",
        at.with_timezone(&zone).format("%Y/%m/%d %H:%M")
    ))
}

fn bar(fraction: f32, color: u32) -> Div {
    div()
        .w_full()
        .h(px(4.))
        .flex_none()
        .rounded_full()
        .bg(rgb(colors().select))
        .when(fraction > 0., |track| {
            track.child(
                div()
                    .h_full()
                    .w(gpui_kit::relative(fraction.min(1.)))
                    .min_w(px(1.))
                    .rounded_full()
                    .bg(rgb(color)),
            )
        })
}

pub(super) fn model(t: TokenUsage) -> Div {
    let share = context(t);
    let ink = if share.excess {
        colors().amber
    } else {
        colors().accent
    };
    let input = match t.window {
        Some(n) if n > 0 => format!("最近输入 {} / {n} tokens", t.last_input),
        _ => format!("最近输入 {} tokens", t.last_input),
    };
    column()
        .flex_none()
        .gap(px(7.))
        .child(
            row().justify_between().child(section("模型上下文")).child(
                caption(share.label)
                    .text_color(rgb(ink))
                    .font_weight(FontWeight::MEDIUM),
            ),
        )
        .children(share.fraction.map(|f| bar(f, ink)))
        .child(caption(input).whitespace_normal())
}

pub(super) fn account(info: AgentTurnInfo, desk: &Desk) -> Option<Div> {
    let mut limits = [info.primary, info.secondary]
        .into_iter()
        .flatten()
        .peekable();
    limits.peek()?;
    let source = format!("{} 回报", composer::agent_label(desk.agent_name()));
    Some(
        column()
            .flex_none()
            .gap(px(10.))
            .child(
                row()
                    .justify_between()
                    .flex_wrap()
                    .child(section("账号限额"))
                    .child(caption(source).whitespace_normal()),
            )
            .children(limits.map(|q| {
                let percent = q.used_percent;
                let color = if percent >= 100 {
                    colors().amber
                } else {
                    colors().info
                };
                column()
                    .flex_none()
                    .gap(px(5.))
                    .child(
                        row()
                            .justify_between()
                            .child(caption(period(q)).text_color(rgb(colors().subtle)))
                            .child(
                                caption(format!("已用 {percent}%")).text_color(rgb(colors().text)),
                            ),
                    )
                    .child(bar(f32::from(percent) / 100., color))
                    .children(reset(q, desk.zone).map(caption))
            })),
    )
}
