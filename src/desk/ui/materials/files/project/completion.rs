//! One folder per explicit @ token. No recursive index, provider process,
//! saved descriptors, or file bodies in the completion list.
use super::*;

pub(in crate::desk::ui::materials) struct Hints {
    recipient: Recipient,
    version: u64,
    query: String,
    entries: Vec<Entry>,
}

fn safe_scope(project: &Path, home: Option<&Path>) -> bool {
    project.parent().is_some()
        && home.is_some_and(|dir| dir.is_absolute() && !dir.starts_with(project))
}

impl Entry {
    pub(in crate::desk::ui::materials) fn inline_directory(&self) -> Option<String> {
        let path = format!("{}/", self.path.display());
        // An ambiguous mention would leave an orphaned prefix on the next
        // selection. Keep those names in the regular folder browser.
        mention_path(&path)?;
        path.chars()
            .all(|c| c.is_alphanumeric() || "/._-".contains(c))
            .then(|| format!("@{path}"))
    }
}

impl Folder {
    fn inline_entries(self, needle: &str) -> Vec<Entry> {
        let q = needle.to_lowercase();
        let mut hits = self
            .entries
            .into_iter()
            .filter_map(|e| {
                let name = e.name().to_lowercase();
                name.contains(&q)
                    .then_some(((name != q, !name.starts_with(&q), !e.directory), e))
            })
            .collect::<Vec<_>>();
        hits.sort_by_key(|(score, _)| *score);
        hits.into_iter().take(12).map(|(_, e)| e).collect()
    }
}

impl Workbench {
    pub(in crate::desk::ui::materials) fn project_mentions_allowed(&self) -> bool {
        self.shown.agent_project().is_some()
            && self.shown.can_select_project_agent()
            && self.shown.agent_name() != "local"
            && self.shown.agent_access().focus
            && self.permits_material()
            && self.materials.files.len() < 4
    }

    pub(in crate::desk::ui::materials) fn prepare_project_mentions(
        &mut self,
        query: &str,
        cx: &mut Context<Self>,
    ) {
        self.materials.project_lookup = None;
        self.materials.project_hints = None;
        let Some(project) = self.shown.agent_project() else {
            return;
        };
        let home = std::env::home_dir();
        if !self.project_mentions_allowed() || !safe_scope(project.path(), home.as_deref()) {
            return;
        }
        let Some((path, needle)) = mention_path(query) else {
            return;
        };
        let version = self.input_version;
        let desk = Arc::clone(&self.shown);
        let recipient = Recipient::current(&desk);
        let query = query.to_owned();
        self.materials.project_lookup = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(70))
                .await;
            let live = |app: &Workbench| {
                app.input_version == version
                    && app.ready_for_mentions()
                    && app.project_mentions_allowed()
                    && recipient == Recipient::current(&app.shown)
            };
            if !this.read_with(cx, |app, _| live(app)).unwrap_or(false) {
                return;
            }
            let result = cx
                .background_spawn(async move {
                    Folder::list(&desk.project_picker_root()?, &path)
                        .map(|folder| folder.inline_entries(&needle))
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if live(app)
                    && let Ok(entries) = result
                {
                    app.materials.project_hints = Some(Hints {
                        recipient: Recipient::current(&app.shown),
                        version,
                        query,
                        entries,
                    });
                    cx.notify();
                }
            });
        }));
    }

    pub(in crate::desk::ui::materials) fn project_matches(&self, query: &str) -> &[Entry] {
        self.materials
            .project_hints
            .as_ref()
            .filter(|h| {
                h.version == self.input_version
                    && h.query == query
                    && h.recipient == Recipient::current(&self.shown)
            })
            .map_or(&[], |h| h.entries.as_slice())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inline_project_mentions_limit_the_folder_and_skip_home_roots() -> Result<()> {
        let home = Some(Path::new("/users/person"));
        assert!(!safe_scope(Path::new("/users"), None));
        for path in ["/", "/users", "/users/person"] {
            assert!(!safe_scope(Path::new(path), home));
        }
        assert!(safe_scope(Path::new("/users/person/project"), home));
        let dir = tempfile::tempdir()?;
        let root = File::open(dir.path())?;
        std::fs::create_dir(dir.path().join("src"))?;
        std::fs::create_dir(dir.path().join("secret"))?;
        std::fs::write(dir.path().join(".gitignore"), "secret/\n")?;
        std::fs::write(dir.path().join("src/inner.txt"), [0xff])?;
        std::fs::write(dir.path().join("src.txt"), [0xff])?;
        std::fs::write(dir.path().join("mySrc.txt"), [0xff])?;
        let entries = Folder::list(&root, Path::new(""))?.inline_entries("sRc");
        assert_eq!(
            entries.iter().map(Entry::name).collect::<Vec<_>>(),
            ["src", "src.txt", "mySrc.txt"]
        );
        assert_eq!(entries[0].inline_directory().as_deref(), Some("@src/"));
        let mut name = entries[0].clone();
        name.path = PathBuf::from("a folder");
        assert!(name.inline_directory().is_none());
        name.path = PathBuf::from("a$b");
        assert!(name.inline_directory().is_none());
        let nested = Folder::list(&root, Path::new("src"))?.inline_entries("inner");
        assert_eq!(nested[0].name(), "inner.txt");
        assert!(nested[0].read(&root).is_err());
        Ok(())
    }
}
