//! An inventory entry is a suggestion, never a grant. Only the SDK may bind
//! a reviewed native program. Terminal launchers are not conversation agents.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Choice {
    pub name: String,
    pub project: bool,
    pub recipient: Option<AgentProgram>,
}

pub(super) fn inventory(kit: &AgentKit, native: &[&str]) -> Vec<Choice> {
    let mut entries = Vec::new();
    for &name in native {
        if chat::composer::LOCAL_MODEL_EDITORS.contains(&name) {
            continue;
        }
        entries.push(Choice {
            name: name.to_owned(),
            project: true,
            recipient: kit.recipients().find(|p| p.name == name).cloned(),
        });
    }
    entries.extend(
        kit.recipients()
            .filter(|p| {
                !native.contains(&p.name.as_str())
                    || chat::composer::LOCAL_MODEL_EDITORS.contains(&p.name.as_str())
            })
            .map(|p| Choice {
                name: p.name.clone(),
                project: false,
                recipient: Some(p.clone()),
            }),
    );
    entries
}

pub(super) fn initial(choices: &[Choice], current: &str) -> Option<usize> {
    if current != "local" {
        return choices.iter().position(|p| p.name == current);
    }
    let mut projects = choices.iter().enumerate().filter(|(_, p)| p.project);
    let (index, _) = projects.next()?;
    projects.next().is_none().then_some(index)
}

// Project launchers and managed conversation programs have different
// discovery rules. Never discard an explicit entry in favour of PATH.
pub(super) fn projects(desk: &Desk) -> Result<Vec<&'static str>, &'static str> {
    let owner = location::Owner::current(desk).ok_or("当前身份不能选择项目。")?;
    let saved = location::Saved::load(owner)?;
    let mut names: Vec<_> = chat::composer::MODEL_EDITORS
        .into_iter()
        .filter(|name| match saved.get(name) {
            Some(c) => c.matches(),
            None => location::find(name).is_ok_and(|set| set.automatic().is_some()),
        })
        .collect();
    names.sort_unstable();
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn program(name: &str, protocol: &str) -> AgentProgram {
        AgentProgram {
            name: name.into(),
            protocol: protocol.into(),
            program: format!("/usr/bin/{name}").into(),
        }
    }

    #[test]
    fn inventory_keeps_configured_agents_and_does_not_upgrade_their_permissions() {
        let kit = AgentKit {
            programs: vec![
                program("echo", "text"),
                program("pi", "pi"),
                program("writer", "acp"),
                program("runner", "cli"),
                program("legacy", "json"),
                program("console", "tui"),
                program("mystery", "other"),
                program("local", "text"),
                program("studio", "acp"),
            ],
            ..Default::default()
        };
        let choices = inventory(&kit, &["studio", "manual"]);
        assert_eq!(choices.len(), 7);
        let selected = initial(&choices, "writer").unwrap();
        assert_eq!(choices[selected].name, "writer");
        assert!(!choices[selected].project);
        assert!(
            choices
                .iter()
                .filter(|p| p.project)
                .map(|p| p.name.as_str())
                .eq(["studio", "manual"])
        );
        assert_eq!(choices.iter().filter(|p| p.name == "studio").count(), 1);
        assert!(
            !choices
                .iter()
                .any(|p| matches!(p.name.as_str(), "console" | "mystery" | "local"))
        );
        assert_eq!(initial(&choices, "missing"), None);
        assert_eq!(initial(&choices, "local"), None);
    }

    #[test]
    fn local_model_clients_never_inherit_a_project_directory() {
        let kit = AgentKit {
            programs: vec![program("pi", "pi"), program("omp", "omp")],
            ..Default::default()
        };
        let choices = inventory(&kit, &["pi", "omp"]);
        assert_eq!(choices.len(), 2);
        assert!(choices.iter().all(|c| !c.project && c.recipient.is_some()));
        assert_eq!(initial(&choices, "local"), None);
        assert_eq!(initial(&choices, "omp"), Some(1));
    }

    #[test]
    fn single_project_is_suggested_for_a_local_note_never_for_a_missing_agent() {
        let kit = AgentKit::default();
        assert!(inventory(&kit, &[]).is_empty());
        let choices = inventory(&kit, &["manual"]);
        assert_eq!(initial(&choices, "local"), Some(0));
        assert_eq!(initial(&choices, "missing"), None);
        assert_eq!(initial(&choices, "manual"), Some(0));
    }
}
