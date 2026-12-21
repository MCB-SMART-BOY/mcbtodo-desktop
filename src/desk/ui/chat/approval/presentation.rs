//! Only the host's typed Vault reviews may collapse duplicate raw arguments.
//! Provider commands always remain fully visible, even with a date hint.
use super::AgentApproval;
use chrono::NaiveDate;
use mcbtodo_client::model::workspace::Action;

pub(super) struct Change<'a> {
    pub action: &'a str,
    pub zone: &'a str,
    pub fields: Vec<(&'a str, String)>,
    pub raw: &'a str,
}

pub(super) fn change(request: &AgentApproval) -> Option<Change<'_>> {
    if request.name != "mcbtodo · 变更确认" {
        return None;
    }
    let (description, raw) = request.detail.split_once("\n原始参数\n")?;
    let actions: Vec<Action> = serde_json::from_str(raw).ok()?;
    let mut lines = description.lines();
    let (action, zone) = lines.next()?.split_once(" · ")?;
    zone.parse::<chrono_tz::Tz>().ok()?;
    let mut fields = Vec::new();
    for line in lines {
        let (label, json) = line.split_once("  ")?;
        let value = serde_json::from_str::<String>(json).ok()?;
        if value.trim().is_empty() || value.chars().any(char::is_control) {
            return None;
        }
        fields.push((label, value));
    }
    let labels: Vec<_> = fields.iter().map(|f| f.0).collect();
    let valid = match actions.as_slice() {
        [
            Action::Add {
                id,
                title,
                requires,
                ..
            },
            Action::Inbox {
                id: filed,
                present: true,
            },
        ] => {
            id == filed
                && requires.is_empty()
                && labels == ["工作", "影响"]
                && fields[0].1 == *title
        }
        [Action::Inbox { .. }] => labels == ["工作", "影响"],
        [Action::Due { .. }] => labels == ["工作", "原截止", "新截止", "影响"],
        [Action::Schedule { block, .. }] => {
            labels.starts_with(&["工作", "原时段", "新时段", "影响"])
                && match (&labels[4..], block) {
                    ([], None) | (["冲突" | "并行"], Some(_)) => true,
                    (tail, Some(_)) => {
                        !tail.is_empty()
                            && (tail.iter().all(|s| *s == "时段冲突")
                                || tail.iter().all(|s| *s == "同时段"))
                    }
                    _ => false,
                }
        }
        _ => false,
    };
    valid.then_some(Change {
        action,
        zone,
        fields,
        raw,
    })
}

// This is intentionally not a general shell parser. Recognize just the
// native calendar arguments and one single-quoted jq filter. The complete
// command remains on screen; never classify a pipeline as read-only.
fn calendar(command: &str) -> Option<String> {
    if command.chars().any(char::is_control) {
        return None;
    }
    let (args, suffix) = match command.split_once(" | jq ") {
        Some((args, tail)) => {
            let (flags, filter) = tail.split_once('\'')?;
            if !matches!(flags, "" | "-c " | "-e " | "-ce " | "-ec " | "-r ")
                || filter.strip_suffix('\'')?.contains('\'')
            {
                return None;
            }
            (args, " · 结果交给 jq 处理")
        }
        None => (command, ""),
    };
    let values = args.split_ascii_whitespace().collect::<Vec<_>>();
    let (from, to) = match values.as_slice() {
        ["mcbtodo", "calendar", "--date", date, "--json"] => (*date, *date),
        [
            "mcbtodo",
            "calendar",
            "--date",
            from,
            "--through",
            to,
            "--json",
        ] => (*from, *to),
        _ => return None,
    };
    let from: NaiveDate = from.parse().ok()?;
    let to: NaiveDate = to.parse().ok()?;
    if from > to {
        return None;
    }
    let range = if from == to {
        from.to_string()
    } else {
        format!("{from} 至 {to}")
    };
    Some(format!("查询日历 · {range}{suffix}"))
}

pub(super) fn shell_hint(name: &str, detail: &str) -> Option<String> {
    if name != "shell" {
        return None;
    }
    let command = detail
        .lines()
        .find_map(|line| line.strip_prefix("命令  "))?;
    calendar(&serde_json::from_str::<String>(command).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::Id;

    #[test]
    fn no_other_commands_are_hidden_by_a_calendar_summary() {
        let base = "mcbtodo calendar --date 2026-12-21 --through 2026-12-27 --json";
        let pipeline = format!("{base} | jq -ce '.rows|map(.item.title)'");
        let detail = format!("命令  {}\n说明  \"查询\"", serde_json::json!(pipeline));
        assert!(
            shell_hint("shell", &detail)
                .unwrap()
                .contains("2026-12-21 至 2026-12-27")
        );
        assert!(shell_hint("skill", &detail).is_none());
        for tail in [
            "; echo x",
            " && echo x",
            " | cat",
            "\ntrue",
            " $(echo x)",
            ">out",
        ] {
            assert!(calendar(&format!("{pipeline}{tail}")).is_none());
            assert!(calendar(&format!("{base}{tail}")).is_none());
        }
    }

    #[test]
    fn schedule_hints_accept_either_version_without_hiding_unknown_fields() {
        let action = Action::Schedule {
            id: Id::new_v4(),
            block: Some(mcbtodo_client::model::workspace::TimeBlock {
                start: "2026-12-21T08:00:00Z".parse().unwrap(),
                end: "2026-12-21T09:00:00Z".parse().unwrap(),
            }),
        };
        let raw = serde_json::json!([action]).to_string();
        let request = |label: &str| AgentApproval {
            id: 2,
            name: "mcbtodo · 变更确认".into(),
            detail: format!(
                "排期 · UTC\n工作  \"甲\"\n原时段  \"无\"\n新时段  \"08:00–09:00\"\n影响  \"排期\"\n{label}  \"提示\"\n原始参数\n{raw}"
            ),
        };
        for label in ["并行", "同时段", "冲突", "时段冲突"] {
            assert_eq!(change(&request(label)).unwrap().raw, raw);
        }
        assert!(change(&request("未知变更")).is_none());
    }

    #[test]
    fn unrecognized_arguments_titles_or_missing_fields_do_not_collapse() {
        let id = Id::new_v4();
        let action = Action::Inbox { id, present: false };
        let valid = format!(
            "整理收件 · UTC\n工作  \"甲\"\n影响  \"移出收件箱\"\n原始参数\n{}",
            serde_json::json!([action])
        );
        let request = |detail: String| AgentApproval {
            id: 1,
            name: "mcbtodo · 变更确认".into(),
            detail,
        };
        assert_eq!(change(&request(valid.clone())).unwrap().fields[0].1, "甲");
        assert!(change(&request(valid.replace("工作  ", "说明  "))).is_none());
        assert!(change(&request(valid.replace("甲", "甲\\n新时段"))).is_none());
        assert!(change(&request(valid.replace("inbox", "future_action"))).is_none());
        let mut shell = request(valid);
        shell.name = "shell".into();
        assert!(change(&shell).is_none());
    }
}
