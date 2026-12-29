//! A pasted role is an untrusted suggestion. It cannot configure a provider,
//! change a work assignment, select a program or supply arguments to a process.
use super::*;
use mcbtodo_client::desk::Performer;

pub(super) const ROUTE: &str = "建议接收 · ";

#[cfg(target_os = "linux")]
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Target {
    program: String,
    role: (Id, Id),
    pub(super) service: mcbtodo_client::desk::ModelService,
}

#[cfg(target_os = "linux")]
impl Target {
    pub(super) fn select(self) -> AgentSelection {
        AgentSelection::Service {
            agent: self.program,
            service: self.service.id,
            endpoint: self.service.endpoint,
            model: self.service.model,
        }
    }
}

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
    // A hint can narrow a known device-local binding, never create one or
    // supply an endpoint. Preserve ambiguous matches for human selection.
    #[cfg(target_os = "linux")]
    fn saved(
        &self,
        registered: &str,
        rows: Vec<mcbtodo_client::desk::ModelService>,
    ) -> Vec<Target> {
        rows.into_iter()
            .filter(|s| {
                registered == self.program && self.model.as_deref() == Some(s.model.as_str())
            })
            .map(|service| Target {
                program: registered.to_owned(),
                service,
                role: (self.id, self.revision),
            })
            .collect()
    }

    #[cfg(target_os = "linux")]
    pub(super) fn registered<'a>(&self, app: &'a Workbench) -> Option<&'a str> {
        self.model.as_ref()?;
        app.agents
            .recipients()
            .filter(|p| matches!(p.protocol.as_str(), "codex" | "opencode" | "pi"))
            .find(|p| p.name == self.program)
            .map(|p| p.name.as_str())
    }

    #[cfg(target_os = "linux")]
    pub(super) fn destinations(&self, app: &Workbench) -> Option<Vec<Target>> {
        let name = self.registered(app)?;
        Some(self.saved(name, app.shown.services(name).ok()?))
    }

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

    pub(super) fn suggestion(&self, desk: &Desk) -> String {
        let program = agent_label(&self.program);
        let mut text = format!("建议使用 {program}");
        if let Some(model) = &self.model {
            text.push_str(" · ");
            text.push_str(model);
        }
        if let Some(reason) = connection_hint(&self.route(), desk.agent_name(), desk.active_model())
        {
            text.push('\n');
            text.push_str(reason);
        }
        text
    }

    pub(super) fn guidance(&self) -> Option<&str> {
        self.guide.as_deref()
    }

    fn route(&self) -> String {
        match &self.model {
            Some(model) => format!("{} / {model}", self.program),
            None => self.program.clone(),
        }
    }

    pub(super) fn identity(&self) -> [String; 2] {
        let kind = if self.coordinator {
            "项目协调"
        } else {
            "执行角色"
        };
        [
            format!("{kind} · {}", self.name),
            format!("{ROUTE}{}", self.route()),
        ]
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

// Only explain a rejected route. Never use a shortened label for routing.
pub(super) fn connection_hint(
    route: &str,
    program: &str,
    current: Option<(&str, bool)>,
) -> Option<&'static str> {
    let (name, model) = route.split_once(" / ")?;
    let (full, true) = current? else { return None };
    (name == program && full != model && picker::display_name(full) == model)
        .then_some("当前使用程序已有配置。模型简称相同，完整标识不同。请核对已保存的连接。")
}

#[cfg(test)]
mod tests {
    use super::accepts;
    #[cfg(target_os = "linux")]
    #[test]
    fn targets_always_come_from_the_local_service_binding_and_exact_model() {
        use super::*;
        use mcbtodo_client::desk::ModelService;
        let mut hint = Hint {
            id: Id::new_v4(),
            revision: Id::new_v4(),
            name: "放映协调".into(),
            program: "codex".into(),
            coordinator: true,
            guide: None,
            model: Some("demo-alpha".into()),
        };
        let a = ModelService {
            id: Id::new_v4(),
            name: "放映室".into(),
            model: "demo-alpha".into(),
            endpoint: "http://127.0.0.1:1444/v1".into(),
            default: false,
        };
        let b = ModelService {
            id: Id::new_v4(),
            name: "录音室".into(),
            endpoint: "http://127.0.0.1:1445/v1".into(),
            ..a.clone()
        };
        let c = ModelService {
            model: "demo-alpha-2".into(),
            ..a.clone()
        };
        let rows = vec![a.clone(), b.clone(), c];
        let choices = hint.saved("codex", rows.clone());
        assert_eq!(choices.len(), 2);
        assert_eq!(choices[0].service, a);
        assert_eq!(choices[1].service, b);
        assert!(hint.saved("opencode", rows.clone()).is_empty());
        let mut next = a.clone();
        next.id = Id::new_v4();
        assert!(!hint.saved("codex", vec![next]).contains(&choices[0]));
        let mut redirected = a;
        redirected.endpoint = b.endpoint;
        assert!(!hint.saved("codex", vec![redirected]).contains(&choices[0]));
        hint.model = None;
        assert!(hint.saved("codex", rows).is_empty());
    }
    #[test]
    fn model_is_exact_when_specified_and_is_never_an_implicit_switch() {
        assert!(accepts("codex / a/b", "codex", Some("a/b")));
        assert!(accepts("codex", "codex", None));
        assert!(!accepts("codex / a/b", "codex", Some("a/b2")));
        assert!(!accepts("codex / a/b", "codex", None));
        assert!(!accepts("codex / a/b", "pi", Some("a/b")));
    }

    #[test]
    fn an_existing_connection_can_only_explain_a_short_name_collision() {
        let route = "opencode / studio/cinema";
        let full = "studio/cinema · https://private.example/v1";
        let existing = Some((full, true));
        assert!(!accepts(route, "opencode", Some(full)));
        let reason = super::connection_hint(route, "opencode", existing).unwrap();
        assert!(reason.contains("已有配置"));
        assert!(!reason.contains("http") && !reason.contains("private"));
        assert!(super::connection_hint(route, "codex", existing).is_none());
        assert!(super::connection_hint("opencode", "opencode", existing).is_none());
        for other in [
            None,
            Some((full, false)),
            Some(("studio/cinema", true)),
            Some(("studio/other", true)),
        ] {
            assert!(super::connection_hint(route, "opencode", other).is_none());
        }
    }
}
