use super::*;
use crate::appearance::layers::Hours;
use chrono::{DateTime, Days, Duration, NaiveDate, Utc};
use mcbtodo_client::model::{edit::parse_start, time::parse_date};
mod openings;

// Only diagnose fields whose digits are complete. For example "09:4" can
// still mean "09:45", even though chrono already accepts it as 09:04.
fn date_error(value: &str, field: &str) -> Option<String> {
    let mut parts = value.split('-');
    let year = parts.next()?;
    let month = parts.next()?;
    if year.len() != 4 || !year.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if year == "0000" {
        return Some(format!("{field}年份应为 0001–9999"));
    }
    if month.len() == 2 && month.parse::<u32>().is_ok_and(|n| !(1..=12).contains(&n)) {
        return Some(format!(
            "{field}日期无效，月份 {month} 超出 01–12，请改为有效月份"
        ));
    }
    if parts.next()?.len() >= 2 && parse_date(value).is_err() {
        return Some(format!(
            "{field}日期无效，请核对该月天数与闰年，格式为 YYYY-MM-DD"
        ));
    }
    None
}
fn token(text: &str) -> (&str, &str) {
    text.split_once(['T', ' ']).unwrap_or(("", text))
}
fn complete(text: &str) -> bool {
    token(text)
        .1
        .split_once(':')
        .is_some_and(|(_, m)| m.bytes().take_while(u8::is_ascii_digit).count() >= 2)
}
fn field_error(text: &str, field: &str) -> Option<String> {
    let (day, clock) = token(text);
    if let Some(reason) = date_error(if day.is_empty() { text } else { day }, field) {
        return Some(reason);
    }
    let (hour, minute) = clock.split_once(':')?;
    if hour.parse::<u32>().is_ok_and(|h| h > 23) {
        return Some(format!("{field}小时应为 00–23，午夜请写次日 00:00"));
    }
    if minute
        .get(..2)
        .and_then(|m| m.parse::<u32>().ok())
        .is_some_and(|m| m > 59)
    {
        return Some(format!("{field}分钟应为 00–59，例如 09:45"));
    }
    None
}
pub(super) fn date(desk: &Desk, cmd: &str, arg: &str) -> Choices {
    date_at(desk, cmd, arg, Utc::now())
}
pub(super) fn date_at(desk: &Desk, cmd: &str, arg: &str, now: DateTime<Utc>) -> Choices {
    let day = cmd == "/day";
    if arg
        .parse::<NaiveDate>()
        .is_ok_and(|d| parse_date(&d.to_string()).is_ok())
        || day && arg == "today"
    {
        return Choices::default();
    }
    if let Some(problem) = date_error(arg, if day { "查看" } else { "截止" }) {
        return hint(problem);
    }
    let mut rows = vec![];
    if day && ("today".starts_with(arg) || "今天".contains(arg)) {
        rows.push(Entry::new("today", "今天", "以工作区时区为准"));
    }
    // Relative words refer to the workspace clock, even when browsing
    // another day. Always insert a concrete date for /due.
    if !arg.is_empty() {
        let today = now.with_timezone(&desk.zone).date_naive();
        for (n, label) in [(0, "今天"), (1, "明天"), (2, "后天")] {
            if (n != 0 || !day)
                && label.starts_with(arg)
                && let Some(d) = today.checked_add_days(Days::new(n))
                && parse_date(&d.to_string()).is_ok()
            {
                rows.push(Entry::new(
                    d,
                    d.to_string(),
                    format!("{label} · {}", desk.zone),
                ));
            }
        }
    }
    for (days, label) in [
        (0, "当前查看日"),
        (1, "查看日的次日"),
        (7, "查看日的一周后"),
    ] {
        let Some(d) = desk.view.date.checked_add_days(Days::new(days)) else {
            continue;
        };
        let value = d.to_string();
        if parse_date(&value).is_ok() && (value.starts_with(arg) || label.contains(arg)) {
            rows.push(Entry::new(&value, value.clone(), label));
        }
    }
    let guide = if day {
        "日期用 YYYY-MM-DD 或 today"
    } else {
        "截止日期用 YYYY-MM-DD，也可搜索今天、明天，清除请用 /clear"
    };
    (
        rows,
        Some(format!("{guide}，例如 {cmd} {}", desk.view.date)),
    )
}
pub(super) fn schedule(desk: &Desk, arg: &str, hours: Hours, now: DateTime<Utc>) -> Choices {
    let day = desk.view.date;
    let zone = desk.zone;
    let (start, end) = arg
        .split_once(char::is_whitespace)
        .map_or((arg, ""), |(a, b)| (a, b.trim()));
    if let Some(reason) = field_error(start, "开始").or_else(|| field_error(end, "结束")) {
        return hint(reason);
    }
    let qualified = if start.contains('T') {
        start.to_string()
    } else {
        format!("{day}T{start}")
    };
    let missing = format!("请核对日期与时刻，{zone} 缺失或重复时刻需写明 RFC3339 偏移");
    // Chrono accepts single-digit minutes. A valid range always wins
    // over a prefix such as "09:00 10:0" that could suggest 10:00.
    if !end.is_empty()
        && let Ok(span) = parse_block(&qualified, end, zone)
    {
        if span.duration() > Duration::days(366) {
            return hint("单个时段不能超过 366 天");
        }
        let block = TimeBlock {
            start: span.start_utc(),
            end: span.end_utc(),
        };
        return (vec![], openings::conflict(desk, block).map(str::to_owned));
    }
    if !complete(start) {
        if !end.is_empty() {
            return hint(format!(
                "日期和开始时刻之间请用 T，例如 /time {day}T09:00 10:00"
            ));
        }
        return openings::suggest(desk, start, hours, now);
    }
    let Ok(begin) = parse_start(&qualified, zone) else {
        return hint(missing);
    };
    if end.contains(char::is_whitespace) {
        return hint(
            "请只输入开始和结束两个时刻，例如 /time 09:00 10:00，跨日结束用 YYYY-MM-DDTHH:MM",
        );
    }
    if complete(end) {
        let only_clock = !end.contains(['T', ' ']);
        let stop = if only_clock {
            format!("{}T{end}", begin.date_naive())
        } else {
            end.into()
        };
        if parse_start(&stop, zone).is_ok_and(|t| t <= begin) {
            if only_clock && let Some(next) = begin.date_naive().succ_opt() {
                return hint(format!("结束须晚于开始，跨日可写 {next}T{end}"));
            }
            return hint("结束须晚于开始，请核对日期和时刻");
        }
        return hint(missing);
    }
    let mut rows = vec![];
    let mut occupied = false;
    for minutes in [30, 60, 90] {
        let Some(stop) = begin.checked_add_signed(Duration::minutes(minutes)) else {
            continue;
        };
        let local = stop.with_timezone(&zone);
        let mut to = if local.date_naive() == begin.date_naive() {
            local.format("%H:%M").to_string()
        } else {
            local.format("%Y-%m-%dT%H:%M").to_string()
        };
        // A repeated wall clock needs its explicit offset. Never offer a
        // duration the parser would interpret as a different instant.
        if !parse_block(&qualified, &to, zone).is_ok_and(|span| span.end() == stop) {
            to = local.to_rfc3339();
        }
        if to.starts_with(end) && parse_block(&qualified, &to, zone).is_ok() {
            if openings::conflict(
                desk,
                TimeBlock {
                    start: begin.to_utc(),
                    end: stop.to_utc(),
                },
            )
            .is_some()
            {
                occupied = true;
                continue;
            }
            let value = format!("{start} {to}");
            rows.push(Entry::new(
                &value,
                value.clone(),
                format!("{minutes} 分钟 · {zone}"),
            ));
        }
    }
    let guide = if occupied && rows.is_empty() {
        "建议时段与当前可见日程重叠，可手动指定结束时间"
    } else if !rows.is_empty() {
        "仅核对当前可见日程，跨日请写 YYYY-MM-DDTHH:MM"
    } else {
        "请补全结束时间，跨日请写 YYYY-MM-DDTHH:MM"
    };
    (rows, Some(guide.into()))
}
