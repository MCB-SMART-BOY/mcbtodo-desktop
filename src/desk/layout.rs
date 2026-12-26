//! Window geometry is independent of business selection and navigation history.
//! A narrow drawer never changes the user's regular-width layout.
use super::*;
#[cfg(test)]
use crate::components::RAIL_WIDTH;
use crate::components::{DETAIL_WIDTH, GUTTER, ICON_RAIL_WIDTH, rail_width};
use mcbtodo_client::{model::WorkspacePaths, preferences::Preference};

const SPLIT: f32 = 780.;
const REVIEW_SPLIT: f32 = 900.;
const PAPER_INSET: f32 = GUTTER + 2.;
pub(super) use crate::components::RAIL_DOCK as SIDEBAR;
pub(super) use crate::components::time_grid::{WEEK_AXIS, WEEK_MIN};
pub(super) const ICON_RAIL: f32 = ICON_RAIL_WIDTH;
const VISIBILITY: Preference = Preference::Device("desktop-sidebar");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DrawerTarget {
    Link(&'static str),
    Scope(Id),
    Draft(Id, Id),
    Group(&'static str),
    Resource(Id),
}

pub(super) struct Panels {
    pub sidebar: bool,
    pub compact: bool,
    pub drawer_focus: Option<FocusHandle>,
    sidebar_setting: Option<String>,
    pub drawer: bool,
    pub drawer_target: Option<DrawerTarget>,
    pub drawer_scroll: ScrollHandle,
    pub week_strip: ScrollHandle,
    pub week_grab: Option<(Id, chrono::NaiveDateTime)>,
    pub parallel_focus: Option<(Id, Option<TimeBlock>)>,
    pub segment_focus: Option<(Id, TimeBlock)>,
    pub parallel_scroll: ScrollHandle,
    pub week_anchor: std::cell::Cell<Option<(chrono::NaiveDate, u32)>>,
    pub month_anchor: std::cell::Cell<Option<(chrono::NaiveDate, u32)>>,
    pub fold_form: bool,
    pub journal_work: Option<Id>,
    pub tree: UniformListScrollHandle,
    pub scopes_folded: bool,
    pub quick_folded: bool,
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
            compact: sidebar_setting
                .as_deref()
                .is_some_and(|s| s.trim() == "icons"),
            drawer_focus: None,
            sidebar_setting,
            drawer: false,
            drawer_target: None,
            drawer_scroll: ScrollHandle::new(),
            week_strip: ScrollHandle::new(),
            week_grab: None,
            parallel_focus: None,
            segment_focus: None,
            parallel_scroll: ScrollHandle::new(),
            week_anchor: Default::default(),
            month_anchor: Default::default(),
            fold_form: false,
            journal_work: None,
            tree: Default::default(),
            scopes_folded: false,
            quick_folded: false,
        }
    }
}
impl Panels {
    fn rail(&self, width: f32) -> f32 {
        if self.sidebar {
            rail_width(width, self.compact)
        } else {
            0.
        }
    }
    // Use the same space calculation for automatic docking, F4 and picking
    // a work item. Resizing alone must never put a sheet over the calendar.
    fn needs_sheet(&self, width: f32, mode: Mode) -> bool {
        let available = width - self.rail(width);
        if matches!(mode, Mode::Week | Mode::Month) {
            available < WEEK_MIN + DETAIL_WIDTH + PAPER_INSET
        } else {
            available < SPLIT
        }
    }
    pub fn toggle(&mut self, width: f32) -> anyhow::Result<()> {
        if width < SIDEBAR {
            self.drawer = !self.drawer;
            return Ok(());
        }
        self.set_sidebar(!self.sidebar, false)
    }
    pub fn set_sidebar(&mut self, visible: bool, compact: bool) -> anyhow::Result<()> {
        self.save(if !visible {
            "hidden"
        } else if compact {
            "icons"
        } else {
            "shown"
        })
    }
    pub fn compact_sidebar(&mut self) -> anyhow::Result<()> {
        self.set_sidebar(true, !self.compact)
    }
    fn save(&mut self, value: &str) -> anyhow::Result<()> {
        let paths = WorkspacePaths::discover()?;
        if let Err(err) = VISIBILITY.save(&paths, self.sidebar_setting.as_deref(), value) {
            self.sidebar_setting = VISIBILITY.read(&paths)?;
            self.sidebar = self
                .sidebar_setting
                .as_deref()
                .is_none_or(|s| s.trim() != "hidden");
            self.compact = self
                .sidebar_setting
                .as_deref()
                .is_some_and(|s| s.trim() == "icons");
            return Err(err);
        }
        self.sidebar_setting = Some(value.to_owned());
        self.sidebar = value != "hidden";
        self.compact = value == "icons";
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
    pub(super) fn needs_detail_sheet(&self, w: &Window) -> bool {
        self.panels
            .needs_sheet(w.viewport_size().width.into(), self.nav.mode)
    }

    pub(super) fn panes(&self, width: f32) -> Panes {
        let details = if self.page == Page::Chat {
            false
        } else if self
            .form
            .as_ref()
            .is_some_and(|form| form.page == self.page && !form.kind.adding())
        {
            !self.panels.fold_form
        } else if self.page == Page::Scopes {
            self.room.is_journal()
                && !self.room.editing()
                && self
                    .panels
                    .journal_work
                    .is_some_and(|id| Some(id) == self.shown.focus && self.selected().is_some())
        } else if self.panels.needs_sheet(width, self.nav.mode) {
            self.nav.compact_details
        } else {
            !self.nav.hide_details
        };
        let mut panes = Panes::fit(
            width,
            self.panels.rail(width),
            self.panels.drawer,
            self.page == Page::Review,
            details && !self.first_work(),
            self.nav
                .detail_width
                .or_else(|| (self.page == Page::Board && self.nav.in_inbox()).then_some(338.)),
        );
        if self.page == Page::Board && matches!(self.nav.mode, Mode::Week | Mode::Month) {
            panes.keep_columns();
        }
        panes
    }
}

impl Panes {
    // The panel's outside gutter is not usable scheduling or editing space.
    pub(super) fn paper_width(&self) -> f32 {
        (self.center - PAPER_INSET).max(0.)
    }

    // Preserve the calendar's width and hit testing. The temporary sheet
    // never changes the split size saved for a larger window.
    fn keep_columns(&mut self) {
        if !self.inspector || self.paper_width() >= WEEK_MIN {
            return;
        }
        let available = self.center + self.right;
        let room = available - WEEK_MIN - PAPER_INSET;
        if room >= DETAIL_WIDTH {
            // A previously widened inspector can shrink to fit. Preserve the
            // preference so it is restored when the window grows again.
            self.right = room;
            self.center = available - room;
        } else if available > 336. {
            self.floating = true;
            self.center = available;
            self.right = (available * 0.43).clamp(336., 400.);
        }
    }

    fn fit(
        width: f32,
        rail: f32,
        temporary: bool,
        review: bool,
        inspector: bool,
        preferred: Option<f32>,
    ) -> Self {
        let drawer = temporary && width < SIDEBAR;
        let available = width - rail;
        let right = if review {
            if available < REVIEW_SPLIT + PAPER_INSET {
                available
            } else {
                (available * 0.35).clamp(396., 500.)
            }
        } else if !inspector {
            0.
        } else if available < SPLIT {
            available
        } else {
            preferred.unwrap_or(DETAIL_WIDTH).clamp(
                DETAIL_WIDTH,
                (available - 470. - PAPER_INSET).clamp(DETAIL_WIDTH, 540.),
            )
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
        for width in [456., 600., 780., 850., 950., 1100., 1189.] {
            let mut p = Panes::fit(width, rail_width(width, false), false, false, true, None);
            p.keep_columns();
            assert!(p.floating);
            assert_eq!(p.rail + p.center, width);
            assert!(p.right < p.center);
        }
        let mut wide = Panes::fit(1350., RAIL_WIDTH, false, false, true, None);
        wide.keep_columns();
        assert!(!wide.floating);
        assert_eq!(
            (wide.rail, wide.paper_width(), wide.right),
            (224., 839., 278.)
        );
    }

    #[test]
    fn resizing_never_opens_an_implicit_sheet_or_covers_the_calendar() {
        let mut panels = Panels {
            sidebar: true,
            compact: false,
            ..Default::default()
        };
        for (shown, icons) in [(true, false), (true, true), (false, false)] {
            panels.sidebar = shown;
            panels.compact = icons;
            for w in 480..=1600 {
                let width = w as f32;
                let rail = panels.rail(width);
                for mode in [Mode::Week, Mode::Month, Mode::Items] {
                    let dock = !panels.needs_sheet(width, mode);
                    let mut p = Panes::fit(width, rail, false, false, dock, Some(540.));
                    if mode != Mode::Items {
                        p.keep_columns();
                        assert_eq!(dock, width - rail >= WEEK_MIN + DETAIL_WIDTH + PAPER_INSET);
                        assert!(!dock || p.paper_width() >= WEEK_MIN);
                    }
                    assert!(!p.floating);
                    assert!(p.center > 0.);
                    assert_eq!(p.center + p.right + rail, width);
                }
            }
        }
    }

    #[test]
    fn split_breakpoints_reserve_the_paper_gutter() {
        for width in 779..830 {
            let p = Panes::fit(width as f32, 0., false, false, true, Some(540.));
            assert!(p.center == 0. || p.paper_width() >= 470.);
        }
        let needed = (RAIL_WIDTH + DETAIL_WIDTH + WEEK_MIN + PAPER_INSET) as i32;
        for width in needed - 5..=needed + 5 {
            let mut p = Panes::fit(width as f32, RAIL_WIDTH, false, false, true, None);
            p.keep_columns();
            assert_eq!(p.floating, width < needed);
            assert!(p.paper_width() >= WEEK_MIN);
        }
    }

    #[test]
    fn icon_column_survives_small_windows_without_changing_wide_preferences() {
        assert_eq!(rail_width(SIDEBAR, false), RAIL_WIDTH);
        for w in [480., 659., 660., 768., 960., SIDEBAR - 1.] {
            assert_eq!(rail_width(w, false), ICON_RAIL);
            assert_eq!(rail_width(w, true), ICON_RAIL);
        }
        assert_eq!(rail_width(1350., true), ICON_RAIL);
    }

    #[test]
    fn panels_fit_without_moving_content_for_a_temporary_drawer() {
        for width in [
            390., 779., 780., 899., 900., 1039., 1040., 1119., 1120., 1339., 1340., 1920.,
        ] {
            for review in [true, false] {
                for sidebar in [rail_width(width, false), ICON_RAIL, 0.] {
                    let p = Panes::fit(width, sidebar, false, review, true, Some(999.));
                    assert_eq!(p.inspector, !review);
                    assert_eq!(p.center + p.right + p.rail, width);
                    assert!(p.right >= DETAIL_WIDTH);
                    assert!(p.center == 0. || p.paper_width() >= 470.);
                    let temp = Panes::fit(width, sidebar, true, review, true, Some(999.));
                    assert_eq!(p.center, temp.center);
                    assert_eq!(temp.drawer, width < SIDEBAR);
                }
            }
        }
    }
}
