//! A pasted role is an untrusted suggestion. It cannot configure a provider,
//! change a work assignment, select a program or supply arguments to a process.
use super::*;
use mcbtodo_client::desk::Performer;

pub(super) const ROUTE: &str = "建议接收 · ";

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Hint {
    id: Id,
    revision: Id,
    name: String,
    program: String,
    model: Option<String>,
    coordinator: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    guide: Option<String>,
}

pub(super) fn safe(s: &str, multiline: bool) -> bool {
    !s.trim().is_empty() && s.chars().all(|c| {
        (multiline && matches!(c, '\n' | '\t' | '\r')) ||
        !(c.is_control() || matches!(c,'\u{ad}'|'\u{61c}'|'\u{180e}'|'\u{200b}'..='\u{200f}'
            |'\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'))
    })
}

impl Hint {
    pub(super) fn validate(&self, row: &Row) -> Result<()> {
        ensure!(
            self.coordinator
                || matches!(&row.item.execution.assignment.executor,
                Some(Performer::Agent(agent)) if agent==&self.name),
            "接收角色与工作指派不符"
        );
        ensure!(
            self.name.len() <= 256
                && self.name == self.name.trim()
                && safe(&self.name, false)
                && self
                    .guide
                    .as_ref()
                    .is_none_or(|s| s.len() <= 1024 && safe(s, true)),
            "请核对角色名和说明"
        );
        ensure!(
            self.program.len() <= 64
                && self
                    .program
                    .as_bytes()
                    .first()
                    .is_some_and(u8::is_ascii_alphabetic)
                && self
                    .program
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                && self.model.as_ref().is_none_or(|s| s.len() <= 256
                    && safe(s, false)
                    && !s.contains(char::is_whitespace)),
            "请核对建议的程序和模型"
        );
        Ok(())
    }

    fn route(&self) -> String {
        match &self.model {
            Some(model) => format!("{} / {model}", self.program),
            None => self.program.clone(),
        }
    }

    pub(super) fn lines(&self, lines: &mut Vec<String>) {
        let kind = if self.coordinator {
            "项目协调"
        } else {
            "执行角色"
        };
        lines.push(format!("{kind} · {}", self.name));
        lines.push(format!("{ROUTE}{}", self.route()));
        if let Some(text) = &self.guide {
            lines.push(format!("角色说明 · 待核实\n{text}"));
        }
    }

    pub(super) fn matches(&self, desk: &Desk) -> bool {
        accepts(
            &self.route(),
            desk.agent_name(),
            desk.active_model().map(|m| m.0),
        )
    }
}

pub(super) fn accepts(route: &str, program: &str, model: Option<&str>) -> bool {
    if let Some((name, id)) = route.split_once(" / ") {
        program == name && model == Some(id)
    } else {
        program == route
    }
}

#[cfg(test)]
mod tests {
    use super::accepts;
    #[test]
    fn model_is_exact_when_specified_and_is_never_an_implicit_switch() {
        assert!(accepts("codex / a/b", "codex", Some("a/b")));
        assert!(accepts("codex", "codex", None));
        assert!(!accepts("codex / a/b", "codex", Some("a/b2")));
        assert!(!accepts("codex / a/b", "codex", None));
        assert!(!accepts("codex / a/b", "pi", Some("a/b")));
    }
}
