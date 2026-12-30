//! Display the OMP builtin reports. Keep the RPC text for raw history and copy.
use super::{Message, reply_text, request_text};

pub(super) fn display(log: &[Message], i: usize) -> Option<String> {
    let reply = log.get(i)?;
    let command = log.get(i.checked_sub(1)?)?;
    if reply.user
        || reply.actor.as_deref() != Some("omp")
        || reply.plan.is_some()
        || !reply.tools.is_empty()
        || !command.user
    {
        return None;
    }
    let body = reply_text(reply.actor.as_deref(), &reply.text);
    match request_text(&command.text).trim() {
        "/context" => context(body),
        "/tools" if body == "No tools are available." => {
            Some("当前 OMP 会话没有可用工具。".to_owned())
        }
        _ => None,
    }
}

// v19.9.0 helpers/context-report.ts emits an integer percentage *per*
// row. Keep its rounding and the independent token counts. In particular,
// a reserve for auto-compaction is not part of the reported free space.
fn context(text: &str) -> Option<String> {
    use std::fmt::Write;
    let mut lines = text.lines();
    let (capacity, used) = lines
        .next()?
        .strip_prefix("Context window: ")?
        .strip_suffix("% used)")?
        .split_once(" tokens (")?;
    let capacity = capacity.parse::<u64>().ok().filter(|n| *n > 0)?;
    let used = used.parse::<u64>().ok()?;
    let mut rows = String::from("| 内容 | tokens | 占比（取整） |\n| --- | ---: | ---: |");
    let mut occupied = 0_u128;
    let mut unused = 0_u128;
    let mut seen = Vec::new();
    for line in lines {
        let (name, values) = line.trim().split_once('[')?;
        let label = match name.trim_end() {
            "System prompt" => "系统提示",
            "System tools" => "系统工具",
            "System context" => "系统上下文",
            "Instruction files" => "指令文件",
            "Skills" => "技能",
            "Messages" => "会话消息",
            "Auto-compact buf" => "自动压缩预留",
            "Free" => "可用",
            _ => return None,
        };
        if seen.contains(&label) {
            return None;
        }
        seen.push(label);
        let (bar, stats) = values.split_once("] ")?;
        if bar.chars().count() != 24
            || !bar
                .trim_start_matches('█')
                .trim_start_matches('░')
                .is_empty()
        {
            return None;
        }
        let (percent, tokens) = stats.strip_suffix(" tokens")?.split_once("% ")?;
        let percent = percent.parse::<u64>().ok()?;
        let tokens = tokens.trim_start().parse::<u64>().ok()?;
        if matches!(name.trim_end(), "Free" | "Auto-compact buf") {
            unused += u128::from(tokens);
        } else {
            occupied += u128::from(tokens);
        }
        write!(rows, "\n| {label} | {tokens} | {percent}% |").ok()?;
    }
    if seen.is_empty() {
        return None;
    }
    // Only show a derived total when it reconciles with both reported figures.
    let window = u128::from(capacity);
    let summary = if occupied + unused == window
        && (occupied * 100 + window / 2) / window == u128::from(used)
    {
        format!("已用 {occupied} / {capacity} tokens")
    } else {
        format!("{capacity} tokens · 已用约 {used}%")
    };
    Some(format!("**上下文窗口**　{summary}\n\n{rows}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "Context window: 128000 tokens (0% used)";
    const ROW: &str = "  System prompt    [░░░░░░░░░░░░░░░░░░░░░░░░] 0%  96 tokens";
    fn pair(command: &str, answer: &str) -> [Message; 2] {
        let mut m = Message {
            user: true,
            text: command.into(),
            actor: None,
            model: None,
            plan: None,
            tools: vec![],
        };
        let user = m.clone();
        m.user = false;
        m.actor = Some("omp".into());
        m.text = format!("omp · {answer}");
        [user, m]
    }
    #[test]
    fn table_preserves_token_counts_even_when_the_percent_rounds_to_zero() {
        let report = format!(
            "{HEADER}\n{ROW}\n  Auto-compact buf [██░░░░░░░░░░░░░░░░░░░░░░] 10%  12800 tokens\n  Free             [██████████████████████░░] 90%  115104 tokens"
        );
        let log = pair("/ask /context", &report);
        let text = display(&log, 1).unwrap();
        assert!(text.contains("已用 96 / 128000 tokens"));
        assert!(text.contains("| 系统提示 | 96 | 0% |"));
        assert!(text.contains("| 自动压缩预留 | 12800 | 10% |"));
        assert!(text.contains("| 可用 | 115104 | 90% |"));
        assert!(!text.contains('░') && !text.contains('█'));
        assert_eq!(log[1].text, format!("omp · {report}"));
    }
    #[test]
    fn inconsistent_or_partial_breakdowns_keep_the_reported_percentage() {
        for header in [HEADER, "Context window: 96 tokens (73% used)"] {
            let text = context(&format!("{header}\n{ROW}")).unwrap();
            assert!(!text.contains("已用 96 /"));
            assert!(text.contains("已用约"));
        }
        let full = context(&format!("Context window: 96 tokens (100% used)\n{ROW}")).unwrap();
        assert!(full.contains("已用 96 / 96 tokens"));
    }

    #[test]
    fn never_guess_a_command_or_drop_unrecognized_report_lines() {
        let report = format!("{HEADER}\n{ROW}");
        for other in [
            format!("{report}\nSnapcompact: active"),
            report.replace("prompt", "other"),
            report.replace("96", "-96"),
            report.replace('░', ""),
        ] {
            assert!(display(&pair("/context", &other), 1).is_none());
        }
        let mut log = pair("/tools", "No tools are available.");
        assert!(display(&log, 1).unwrap().contains("没有可用工具"));
        log[1].actor = Some("pi".into());
        assert!(display(&log, 1).is_none());
        assert!(display(&pair("翻译这段话", &report), 1).is_none());
        assert!(display(&log[1..], 0).is_none());
    }
}
