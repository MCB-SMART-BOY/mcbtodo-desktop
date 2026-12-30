//! Gaps within one loaded civil day, never a cross-workspace availability claim.
use super::*;
use crate::desk::ui::editor::overlaps;

pub(super) fn active(
    desk: &Desk,
) -> impl Iterator<Item = &mcbtodo_client::model::workspace::WorkItem> {
    desk.view
        .rows
        .iter()
        .map(|r| &r.item)
        .filter(|item| !item.inbox && item.status.is_active())
}

pub(super) fn conflict(desk: &Desk, slot: TimeBlock) -> Option<&'static str> {
    let mut other = false;
    for item in active(desk) {
        let own = desk.focus == Some(item.id);
        // /time replaces the primary appointment, retaining any later ones.
        for b in item.blocks().skip(usize::from(own)) {
            if overlaps(slot, b) {
                if own {
                    return Some("与本工作的另一时段重叠，请调整时间");
                }
                other = true;
            }
        }
    }
    other.then_some("与当前可见日程重叠，请核对是否并行")
}

pub(super) fn suggest(desk: &Desk, prefix: &str, hours: Hours, now: DateTime<Utc>) -> Choices {
    let day = desk.view.date;
    let zone = desk.zone;
    let date = parse_date(prefix.split_once('T').map_or(prefix, |(d, _)| d)).unwrap_or(day);
    let today = now.with_timezone(&zone).date_naive();
    let guide = format!("查看日 {day} · /time 09:00 10:00 或 /time {day}T09:00 10:00");
    if date < today {
        return if prefix.is_empty() {
            hint(format!(
                "查看日 {day} 已过去，可用 /day today 回到今天或手动输入时段"
            ))
        } else {
            hint(guide)
        };
    }
    let busy: Vec<_> = active(desk)
        .flat_map(|item| item.blocks_on(date, zone))
        .collect();
    let mut found = Vec::new();
    // Prefer the familiar morning, afternoon and evening starts. Move forward
    // in 15-minute steps, then fall back to earlier gaps within preferred hours.
    let mut selected = Vec::new();
    let length = (hours.end - hours.start).min(60);
    for anchor in [540, 840, 1140, 0] {
        for minute in (hours.start.max(anchor)..=hours.end - length).step_by(15) {
            let from = format!("{:02}:{:02}", minute / 60, minute % 60);
            let full = format!("{date}T{from}");
            let start = if from.starts_with(prefix) {
                &from
            } else if full.starts_with(prefix) {
                &full
            } else {
                continue;
            };
            let last = minute + length;
            let end = if last == 1440 {
                let Some(next) = date.succ_opt() else {
                    continue;
                };
                format!("{next}T00:00")
            } else {
                format!("{:02}:{:02}", last / 60, last % 60)
            };
            let Ok(span) = parse_block(&full, &end, zone) else {
                continue;
            };
            let block = TimeBlock {
                start: span.start_utc(),
                end: span.end_utc(),
            };
            if block.start < now
                || !hours.contains(block, zone)
                || busy.iter().chain(&selected).any(|b| overlaps(*b, block))
            {
                continue;
            }
            selected.push(block);
            let text = format!("{start} {end}");
            found.push(Entry::new(&text, text.clone(), format!("{date} · {zone}")));
            if found.len() == 3 {
                return (
                    found,
                    Some("仅按当前可见日程避开重叠，可手动输入其他时段".into()),
                );
            }
            if anchor > 0 {
                break;
            }
        }
    }
    if !found.is_empty() {
        (
            found,
            Some("仅按当前可见日程避开重叠，可手动输入其他时段".into()),
        )
    } else if prefix.is_empty() {
        hint(format!(
            "按当前可见日程，{} 内未找到合适的 {length} 分钟时段，可手动输入",
            hours.label()
        ))
    } else {
        hint(guide)
    }
}
