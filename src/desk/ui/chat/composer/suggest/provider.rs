//! Agent metadata helps write a prompt. Only the ordinary draft submission path
//! can send it. A remote command can never become a local work operation.
use super::*;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Direct,
    Prompt,
    Skill,
}

struct Query {
    kind: Kind,
    key: String,
    range: Range<usize>,
    suffix: bool,
    argument: bool,
}

impl Query {
    fn from_token(token: &input::Token<'_>, text: &str) -> Option<Self> {
        let mut range = token.range.clone();
        let (kind, raw, argument) = match token.trigger {
            Trigger::Command => {
                let local = |name: &str| {
                    name == "/models" || PROMPTS.iter().any(|p| p.0.trim_end() == name)
                };
                if local(token.query) || local(&text[range.clone()]) {
                    return None;
                }
                (Kind::Direct, token.query.strip_prefix('/')?, false)
            }
            Trigger::Argument("/ask") => {
                let name = token.query.strip_prefix('/')?;
                // Preserve a typed argument. Only offer a hint while it is blank.
                let word = name.trim_end();
                if word.contains(['/', '\n', '\r']) || word.contains(char::is_whitespace) {
                    return None;
                }
                let argument = text.ends_with(char::is_whitespace);
                range.end = range.start + 1 + word.len();
                (Kind::Prompt, word, argument)
            }
            Trigger::Mention('$') => (Kind::Skill, token.query, false),
            _ => return None,
        };
        if raw.len() > 96 {
            return None;
        }
        Some(Self {
            kind,
            key: raw.to_lowercase(),
            suffix: text[range.end..].starts_with(char::is_whitespace),
            argument,
            range,
        })
    }
}

pub(super) struct Remote<'a> {
    q: Query,
    sender: &'a str,
    options: Vec<(u8, Item)>,
    hint: Option<String>,
}

impl<'a> Remote<'a> {
    fn new(q: Query, sender: &'a str) -> Self {
        Self {
            q,
            sender,
            options: Vec::new(),
            hint: None,
        }
    }

    fn add(&mut self, word: &str, description: &str, hint: Option<&str>) {
        let q = &self.q;
        let sigil = if q.kind == Kind::Skill { '$' } else { '/' };
        let Some(name) = word.strip_prefix(sigil) else {
            return;
        };
        let key = name.to_lowercase();
        if q.argument {
            if key == q.key {
                self.hint = hint.map(|h| format!("{} · {word}　{h}", self.sender));
            }
            return;
        }
        let priority = if key == q.key {
            0
        } else if key.starts_with(&q.key) {
            1
        } else if key.contains(&q.key) || description.to_lowercase().contains(&q.key) {
            2
        } else {
            return;
        };
        // Explicitly quote the command as the *body* of an Agent question.
        // A peer offering "/done" or "/undo" never gets a local write action.
        let route = if q.kind == Kind::Direct { "/ask " } else { "" };
        let gap = if q.suffix { "" } else { " " };
        let value = format!("{route}{word}{gap}");
        let mut detail = format!(
            "{} · {}",
            self.sender,
            if q.kind == Kind::Skill {
                "程序技能"
            } else {
                "程序命令"
            }
        );
        if !description.is_empty() {
            detail.push('　');
            detail.push_str(description);
        }
        let cursor = value.len();
        self.options.push((
            priority,
            Item::edit(word, detail, q.range.clone(), value, cursor),
        ));
    }

    pub(super) fn extend(mut self, menu: &mut Menu) {
        if menu.hint.is_none() {
            menu.hint = self.hint;
        }
        if self.options.is_empty() {
            return;
        }
        if self.q.kind == Kind::Direct {
            for local in &mut menu.rows {
                if self
                    .options
                    .iter()
                    .any(|(_, remote)| local.title.eq_ignore_ascii_case(&remote.title))
                {
                    local.detail.insert_str(0, "工作台 · ");
                }
            }
        } else if self.q.kind == Kind::Skill && menu.rows.is_empty() {
            // A server skill is already available without a Vault skill.
            menu.hint = None;
        }
        self.options.sort_by_key(|(score, _)| *score);
        // Both sources should be discoverable on the first screen. Prefer a
        // local prefix over a fuzzy match but show an exact remote match first.
        let index = if self.options[0].0 == 0 || self.q.kind != Kind::Direct {
            0
        } else if self.q.key.is_empty() {
            2.min(menu.rows.len())
        } else {
            menu.rows
                .iter()
                .take_while(|row| row.title[1..].starts_with(&self.q.key))
                .count()
                .min(2)
        };
        let mut rows = self.options.into_iter().map(|(_, r)| r);
        menu.rows.splice(index..index, rows.by_ref().take(2));
        menu.rows.extend(rows);
    }
}

impl Workbench {
    pub(super) fn remote_options(
        &self,
        token: &input::Token<'_>,
        text: &str,
    ) -> Option<Remote<'_>> {
        let q = Query::from_token(token, text)?;
        if self.shown.agent_name() == "local"
            || self.read_denied
            || self.reconnect
            || self.offline.is_some()
            || self.shown.agent_access().blocked(false).is_some()
            || self.shown.confirm
            || self.shown.drafting()
            || (q.kind != Kind::Skill && !self.unadorned())
        {
            return None;
        }
        let mut remote = Remote::new(q, agent_label(self.shown.agent_name()));
        crate::desk::session::protocol::completions(&self.shown, |word, help, hint| {
            remote.add(word, help, hint)
        });
        Some(remote)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fill(text: &str) -> Menu {
        let mut menu = Menu::default();
        let token = parse(text, text.len()).unwrap();
        if let Some(query) = Query::from_token(&token, text) {
            let mut options = Remote::new(query, "Film ACP");
            options.add("/outline", "梳理提纲", Some("指定一个标题"));
            options.add("/done", "完成后端流程", None);
            options.add("$film", "逐帧预览", None);
            options.extend(&mut menu);
        }
        menu
    }
    fn first(menu: &Menu) -> &str {
        match &menu.rows[0].action {
            Action::Insert { value, .. } => value,
            _ => panic!("must edit only"),
        }
    }
    #[test]
    fn local_commands_win_and_remote_commands_remain_editable_questions() {
        assert!(fill("/done").rows.is_empty());
        assert_eq!(first(&fill("/ask /do")), "/done ");
        assert_eq!(first(&fill("/out")), "/ask /outline ");
        assert_eq!(first(&fill("/提纲")), "/ask /outline ");
        assert_eq!(first(&fill("请用 $fil")), "$film ");
        assert!(
            fill("/ask /outline ")
                .hint
                .unwrap()
                .contains("指定一个标题")
        );
        assert!(fill("/ask /outline 片尾").rows.is_empty());
        assert!(fill("/ask /tmp/file").rows.is_empty());
        assert!(fill("/add /out").rows.is_empty());
    }
    #[test]
    fn colliding_commands_identify_their_destination_without_changing_their_edit() {
        let token = parse("/rev", 4).unwrap();
        let q = Query::from_token(&token, "/rev").unwrap();
        let mut remote = Remote::new(q, "Film ACP");
        remote.add("/review", "检查变更", None);
        let mut menu = Menu::default();
        menu.rows
            .push(Item::edit("/review", "预览计划", 0..4, "/review", 7));
        remote.extend(&mut menu);
        assert_eq!(menu.rows.len(), 2);
        assert_eq!(first(&menu), "/review");
        assert_eq!(menu.rows[0].detail, "工作台 · 预览计划");
        assert!(menu.rows[1].detail.starts_with("Film ACP ·"));
        assert!(
            matches!(&menu.rows[1].action, Action::Insert {value, ..} if value == "/ask /review ")
        );
    }
    #[test]
    fn descriptions_and_hints_are_not_part_of_edits() {
        let result = fill("/out");
        assert!(result.rows[0].detail.contains("Film ACP"));
        assert!(result.rows[0].detail.contains("梳理提纲"));
        let Action::Insert {
            range,
            cursor,
            value,
        } = &result.rows[0].action
        else {
            panic!()
        };
        assert_eq!(*range, 0..4);
        assert_eq!(*cursor, value.len());
        assert_eq!(value, "/ask /outline ");
    }
}
