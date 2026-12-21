//! Window geometry is independent of business selection and navigation history.
//! A narrow drawer never changes the user's regular-width layout.
use super::*;
use mcbtodo_client::{model::WorkspacePaths, preferences::Preference};

pub(super) const SPLIT: f32 = 780.;
const REVIEW_SPLIT: f32 = 900.;
const SIDEBAR: f32 = 1100.;
const VISIBILITY: Preference = Preference::Device("desktop-sidebar");

pub(super) struct Panels {
    pub sidebar: bool,
    sidebar_setting: Option<String>,
    pub drawer: bool,
    pub fold_form: bool,
    pub journal_work: Option<Id>,
    pub tree: UniformListScrollHandle,
}

impl Default for Panels {
    fn default() -> Self {
        let sidebar_setting = WorkspacePaths::discover()
            .ok()
            .and_then(|p| VISIBILITY.read(&p).ok().flatten());
        let sidebar = sidebar_setting
            .as_deref()
            .is_none_or(|s| s.trim() != "hidden");
        Self {
            sidebar,
            sidebar_setting,
            drawer: false,
            fold_form: false,
            journal_work: None,
            tree: Default::default(),
        }
    }
}
impl Panels {
    pub fn toggle(&mut self, width: f32) -> anyhow::Result<()> {
        if width < SIDEBAR {
            self.drawer = !self.drawer;
            return Ok(());
        }
        let paths = WorkspacePaths::discover()?;
        let value = if self.sidebar { "hidden" } else { "shown" };
        if let Err(err) = VISIBILITY.save(&paths, self.sidebar_setting.as_deref(), value) {
            self.sidebar_setting = VISIBILITY.read(&paths)?;
            self.sidebar = self
                .sidebar_setting
                .as_deref()
                .is_none_or(|s| s.trim() != "hidden");
            return Err(err);
        }
        self.sidebar_setting = Some(value.to_owned());
        self.sidebar = !self.sidebar;
        Ok(())
    }
}

pub(super) struct Panes {
    pub floating: bool,
    pub rail: f32,
    pub drawer: bool,
    pub inspector: bool,
    pub center: f32,
    pub right: f32,
}

impl Workbench {
    pub(super) fn panes(&self, width: f32) -> Panes {
        let details = if self
            .form
            .as_ref()
            .is_some_and(|form| form.page == self.page)
        {
            !self.panels.fold_form
        } else if self.page == Page::Scopes {
            self.room.is_journal()
                && !self.room.editing()
                && self
                    .panels
                    .journal_work
                    .is_some_and(|id| Some(id) == self.shown.focus && self.selected().is_some())
        } else if width < SPLIT {
            self.nav.compact_details
        } else {
            !self.nav.hide_details
        };
        let mut panes = Panes::fit(
            width,
            self.panels.sidebar,
            self.panels.drawer,
            self.page == Page::Review,
            details && !self.first_work(),
            self.nav.detail_width,
        );
        if self.page == Page::Board && matches!(self.nav.mode, Mode::Week | Mode::Month) {
            panes.keep_columns();
        }
        panes
    }
}

impl Panes {
    // Preserve the calendar's width and hit testing. The temporary sheet
    // never changes the split size saved for a larger window.
    fn keep_columns(&mut self) {
        let min_width = 64. + 7. * 120.;
        if self.inspector && self.center < min_width && self.center + self.right >= 440. {
            self.floating = true;
            self.center += self.right;
            self.right = (self.center * 0.43).clamp(336., 400.);
        }
    }

    fn fit(
        width: f32,
        sidebar: bool,
        temporary: bool,
        review: bool,
        inspector: bool,
        preferred: Option<f32>,
    ) -> Self {
        let drawer = temporary && width < SIDEBAR;
        let rail = if drawer || sidebar && width >= SIDEBAR {
            if width >= 1220. || drawer { 224. } else { 198. }
        } else {
            0.
        };
        let available = width - if drawer { 0. } else { rail };
        let right = if review {
            if available < REVIEW_SPLIT {
                available
            } else {
                (available * 0.35).clamp(396., 500.)
            }
        } else if !inspector {
            0.
        } else if available < SPLIT {
            available
        } else {
            preferred
                .unwrap_or(315.)
                .clamp(282., (available - 470.).clamp(282., 540.))
        };
        Self {
            floating: false,
            rail,
            drawer,
            inspector: inspector && !review,
            center: available - right,
            right,
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn week_sheet_leaves_all_seven_column_hit_targets_in_place() {
        for width in [456., 600., 780., 850., 1100., 1200., 1350.] {
            let mut p = Panes::fit(width, true, false, false, true, None);
            p.keep_columns();
            assert!(p.floating);
            assert_eq!(p.rail + p.center, width);
            assert!(p.right < p.center);
        }
        let mut wide = Panes::fit(1700., true, false, false, true, None);
        wide.keep_columns();
        assert!(!wide.floating);
        assert_eq!(wide.center + wide.right + wide.rail, 1700.);
    }

    #[test]
    fn panels_fit_without_moving_content_for_a_temporary_drawer() {
        for width in [
            390., 779., 780., 899., 900., 1039., 1040., 1119., 1120., 1339., 1340., 1920.,
        ] {
            for review in [true, false] {
                for sidebar in [true, false] {
                    let p = Panes::fit(width, sidebar, false, review, true, Some(999.));
                    assert_eq!(p.inspector, !review);
                    assert_eq!(p.center + p.right + p.rail, width);
                    assert!(p.right >= 282.);
                    assert!(p.center == 0. || p.center >= 470.);
                    let temp = Panes::fit(width, sidebar, true, review, true, Some(999.));
                    assert_eq!(p.center, temp.center);
                    assert_eq!(temp.drawer, width < SIDEBAR);
                }
            }
        }
    }
}
