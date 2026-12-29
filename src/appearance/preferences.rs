//! Local to this desktop account. Never part of a Vault or a conversation.
use super::Appearance;
use anyhow::{Result, ensure};
use clap::ValueEnum as _;
use mcbtodo_client::model::WorkspacePaths;
use mcbtodo_client::preferences::Preference;
use std::cell::RefCell;
pub(crate) mod layers;

const FILE: &str = "desktop-preferences";

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Preferences {
    pub(super) appearance: Appearance,
    pub ctrl_enter: bool,
    pub expand_tools: bool,
    pub show_context: bool,
    pub(super) visible_hours: Option<u8>,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            appearance: Appearance::System,
            ctrl_enter: false,
            expand_tools: false,
            show_context: false,
            visible_hours: None,
        }
    }
}

impl Preferences {
    pub(crate) const WEEK_HOURS: [Option<u8>; 6] =
        [None, Some(6), Some(7), Some(8), Some(10), Some(12)];

    /// None uses a fixed 56 logical pixels per hour, independent of window height.
    pub(crate) fn week_hours(self) -> Option<u8> {
        self.visible_hours
    }

    pub(crate) fn week_label(choice: Option<u8>) -> String {
        choice.map_or_else(|| "标准".into(), |hours| format!("约 {hours} 小时"))
    }

    pub(crate) fn with_week_hours(mut self, hours: Option<u8>) -> Self {
        debug_assert!(Self::WEEK_HOURS.contains(&hours));
        self.visible_hours = hours;
        self
    }

    fn encode(self) -> String {
        let mut output = format!(
            "appearance={}\nctrl_enter={}\nexpand_tools={}\nshow_context={}\n",
            self.appearance.to_possible_value().unwrap().get_name(),
            self.ctrl_enter,
            self.expand_tools,
            self.show_context,
        );
        match self.visible_hours {
            // The previous Desktop omitted the field for its eight-hour default.
            Some(8) => {}
            Some(hours) => output.push_str(&format!("week_hours={hours}\n")),
            None => output.push_str("week_hours=standard\n"),
        }
        output
    }

    fn decode(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut next = |field: &str| lines.next()?.strip_prefix(field);
        let value = Self {
            appearance: Appearance::from_str(next("appearance=")?, false).ok()?,
            ctrl_enter: next("ctrl_enter=")?.parse().ok()?,
            expand_tools: next("expand_tools=")?.parse().ok()?,
            show_context: next("show_context=")?.parse().ok()?,
            visible_hours: match lines.next() {
                None => Some(8),
                Some("week_hours=standard") => None,
                Some(line) => {
                    let hours = line.strip_prefix("week_hours=")?.parse().ok()?;
                    if !Self::WEEK_HOURS.contains(&Some(hours)) {
                        return None;
                    }
                    Some(hours)
                }
            },
        };
        lines.next().is_none().then_some(value)
    }
}

// GPUI renders every window on the same thread. Update the shared snapshot
// only after the platform has atomically published the complete file.
struct Settings {
    paths: WorkspacePaths,
    value: Preferences,
    raw: Option<String>,
    error: Option<String>,
}

impl Settings {
    fn save(&mut self, value: Preferences) -> Result<()> {
        let encoded = value.encode();
        ensure!(
            self.raw
                .as_ref()
                .is_none_or(|s| Preferences::decode(s).is_some()),
            "桌面设置格式不正确"
        );
        Preference::Device(FILE).save(&self.paths, self.raw.as_deref(), &encoded)?;
        self.raw = Some(encoded);
        self.value = value;
        Ok(())
    }
}

thread_local! {
    static SETTINGS: RefCell<Option<Settings>> = const { RefCell::new(None) };
}

pub(super) fn load(paths: &WorkspacePaths) {
    let (raw, value, error) = match Preference::Device(FILE).read(paths) {
        Ok(None) => (None, Preferences::default(), None),
        Ok(Some(text)) => match Preferences::decode(&text) {
            Some(value) => (Some(text), value, None),
            None => (
                Some(text),
                Preferences::default(),
                Some("桌面设置格式不正确，暂用默认设置。".into()),
            ),
        },
        Err(error) => (
            None,
            Preferences::default(),
            Some(format!("无法读取 {FILE}，暂用默认设置。{error}")),
        ),
    };
    SETTINGS.replace(Some(Settings {
        paths: paths.clone(),
        value,
        raw,
        error,
    }));
}

pub(super) fn reload() {
    if let Some(paths) = SETTINGS.with_borrow(|s| s.as_ref().map(|s| s.paths.clone())) {
        load(&paths);
    }
}

pub(crate) fn preferences() -> Preferences {
    SETTINGS.with_borrow(|s| s.as_ref().map(|s| s.value).unwrap_or_default())
}

pub(crate) fn preferences_error() -> Option<String> {
    SETTINGS.with_borrow(|s| s.as_ref()?.error.clone())
}

pub(crate) fn save_preferences(value: Preferences) -> Result<(), String> {
    SETTINGS.with_borrow_mut(|s| {
        let settings = s.as_mut().ok_or("尚未读取桌面设置")?;
        let result = settings
            .save(value)
            .map_err(|error| format!("未保存 {FILE}。{error}"));
        settings.error = result.as_ref().err().cloned();
        result
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mcbtodo_client::model::Id;

    fn temporary_home() -> WorkspacePaths {
        let home = std::env::temp_dir().join(format!("desktop-{}", Id::new_v4()));
        std::fs::create_dir(&home).unwrap();
        WorkspacePaths::from_home(home)
    }

    #[test]
    fn old_preferences_default_to_eight_hours_and_zoom_round_trips() {
        let old = "appearance=dark\nctrl_enter=true\nexpand_tools=true\nshow_context=false\n";
        let settings = Preferences::decode(old).unwrap();
        assert_eq!(settings.week_hours(), Some(8));
        assert_eq!(settings.encode(), old);
        assert_eq!(Preferences::default().week_hours(), None);
        assert_eq!(Preferences::week_label(None), "标准");
        assert_eq!(Preferences::week_label(Some(8)), "约 8 小时");
        assert_eq!(
            Preferences::decode(&format!("{old}week_hours=8\n")),
            Some(settings)
        );
        for h in Preferences::WEEK_HOURS {
            let zoomed = settings.with_week_hours(h);
            let saved = Preferences::decode(&zoomed.encode()).unwrap();
            assert_eq!(saved.week_hours(), h);
            assert_eq!(saved.with_week_hours(Some(8)), settings);
        }
        for invalid in [
            "week_hours=0",
            "week_hours=25",
            "week_hours=7\nunknown=0",
            "week_hours=standard\nweek_hours=8",
        ] {
            assert!(Preferences::decode(&format!("{old}{invalid}")).is_none());
        }
    }

    #[test]
    fn fresh_zoom_and_every_adaptive_choice_survive_full_reload() {
        let paths = temporary_home();
        Appearance::initialize(&paths, None);
        assert_eq!(preferences().week_hours(), None);
        for choice in Preferences::WEEK_HOURS.into_iter().chain([None]) {
            save_preferences(preferences().with_week_hours(choice)).unwrap();
            Appearance::initialize(&paths, None);
            assert_eq!(preferences_error(), None);
            assert_eq!(preferences().week_hours(), choice);
        }
        std::fs::remove_dir_all(paths.home_dir()).unwrap();
    }

    #[test]
    fn temporary_appearance_does_not_leak_into_chat_preferences() {
        let paths = temporary_home();
        Appearance::initialize(&paths, None);
        assert_eq!(preferences(), Preferences::default());
        assert_eq!(preferences_error(), None);
        assert!(!paths.data_dir().exists());
        let mut settings = Preferences {
            appearance: Appearance::Dark,
            ..Preferences::default()
        };
        save_preferences(settings).unwrap();
        Appearance::initialize(&paths, Some(Appearance::System));
        assert_eq!(Appearance::preference(), Appearance::System);
        settings.ctrl_enter = true;
        settings.expand_tools = true;
        assert!(!settings.show_context);
        settings.show_context = true;
        save_preferences(settings).unwrap();
        assert_eq!(Appearance::preference(), Appearance::System);
        Appearance::initialize(&paths, None);
        assert_eq!(Appearance::preference(), Appearance::Dark);
        assert_eq!(preferences(), settings);
        assert!(!paths.vault_root().exists());
        std::fs::remove_dir_all(paths.home_dir()).unwrap();
    }

    #[test]
    fn invalid_or_externally_changed_state_is_not_replaced() {
        let paths = temporary_home();
        let file = paths.state_dir().join(FILE);
        paths.write_state_file(&file, b"appearance=dark\n").unwrap();
        Appearance::initialize(&paths, None);
        assert_eq!(preferences(), Preferences::default());
        assert!(preferences_error().is_some());
        let settings = Preferences {
            ctrl_enter: true,
            ..Preferences::default()
        };
        assert!(save_preferences(settings).is_err());
        assert_eq!(paths.read_state_file(&file).unwrap(), "appearance=dark\n");
        assert_eq!(preferences(), Preferences::default());
        paths
            .write_state_file(&file, settings.encode().as_bytes())
            .unwrap();
        assert!(save_preferences(Preferences::default()).is_err());
        reload();
        assert_eq!(preferences(), settings);
        assert_eq!(preferences_error(), None);
        std::fs::remove_dir_all(paths.home_dir()).unwrap();
    }
}
