//! Window geometry is independent of business selection and navigation history.
//! A narrow drawer never changes the user's regular-width layout.
use super::*;
#[cfg(test)]
use crate::components::{COMPACT_RAIL, DETAIL_WIDTH, RAIL_WIDTH};
use crate::components::{ICON_RAIL_WIDTH, detail_width, pane, rail_width, trailing_gutter};
use mcbtodo_client::{model::WorkspacePaths, preferences::Preference};

const SPLIT: f32 = 780.;
const REVIEW_SPLIT: f32 = 900.;
fn paper_inset(width: f32) -> f32 {
    trailing_gutter(width) + 2.
}
pub(super) use crate::components::RAIL_DOCK as SIDEBAR;
pub(super) use crate::components::time_grid::{WEEK_AXIS, WEEK_MIN};
pub(super) const ICON_RAIL: f32 = ICON_RAIL_WIDTH;
const VISIBILITY: Preference = Preference::Device("desktop-sidebar");

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DrawerTarget {
    Link(ui::DrawerLink),
    Scope(Id),
    Work(Id),
    Draft(Id, Id),
    Group(&'static str),
    Resource(Id),
    Pinned(Id),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum ListKey {
    Schedule,
    Inbox,
    Journal,
    Directory,
    Graph,
}

pub(super) struct Panels {
    pub viewport: f32,
    pub sidebar: bool,
    pub hidden_lists: std::collections::HashSet<ListKey>,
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
    pub review_folded: bool,
    pub journal_work: Option<Id>,
    pub tree: UniformListScrollHandle,

    pub work_scroll: UniformListScrollHandle,
    pub include_history: bool,
    pub list_drawer: bool,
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
            viewport: 0.,
            sidebar,
            hidden_lists: Default::default(),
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
            review_folded: false,
            journal_work: None,
            tree: Default::default(),

            work_scroll: UniformListScrollHandle::new(),
            include_history: false,
            list_drawer: false,
        }
    }
}
impl Panels {
    fn rail(&self, width: f32) -> f32 {
        if self.sidebar && width > 620. {
            rail_width(width, self.compact)
        } else {
            0.
        }
    }
    fn list_width(&self, width: f32, key: ListKey) -> f32 {
        if width - self.rail(width) - paper_inset(width) >= 640.
            && !self.hidden_lists.contains(&key)
        {
            pane::list_width(width)
        } else {
            0.
        }
    }

    // Measure the reader once, before deciding whether the inspector can
    // dock. In particular, docking must never collapse an open inbox list.
    fn room(&self, width: f32, key: ListKey) -> f32 {
        width - self.rail(width) - self.list_width(width, key) - paper_inset(width)
    }

    fn inbox_min(&self, width: f32) -> f32 {
        (self.list_width(width, ListKey::Inbox) + 380.).max(640.)
    }

    fn sheet_for(&self, width: f32, key: ListKey) -> bool {
        let left = self.room(width, key);
        let min = match key {
            ListKey::Schedule => WEEK_MIN,
            ListKey::Inbox => self.inbox_min(width) - self.list_width(width, key),
            _ => 470.,
        };
        left < min + detail_width(width) || width - self.rail(width) < SPLIT
    }

    fn needs_sheet(&self, width: f32, mode: Mode) -> bool {
        if matches!(mode, Mode::Week | Mode::Month) {
            self.sheet_for(width, ListKey::Schedule)
        } else {
            width - self.rail(width) < SPLIT
        }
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
    pub list: f32,
    pub trailing: f32,
    pub floating: bool,
    pub rail: f32,
    pub drawer: bool,
    pub inspector: bool,
    pub center: f32,
    pub right: f32,
}

impl Workbench {
    pub(super) fn needs_detail_sheet(&self, w: &Window) -> bool {
        self.sheet(if self.panels.viewport > 0. {
            self.panels.viewport
        } else {
            w.viewport_size().width.into()
        })
    }

    fn sheet(&self, width: f32) -> bool {
        if self.nav.in_inbox() {
            self.panels.sheet_for(width, ListKey::Inbox)
        } else {
            self.panels.needs_sheet(width, self.nav.mode)
        }
    }

    pub(super) fn review_can_fold(&self, width: f32) -> bool {
        self.page == Page::Review
            && !self.shown.confirm
            && self.shown.plan.is_some()
            && self.form.is_none()
            && !self.review_picker
            && width - self.panels.rail(width) >= REVIEW_SPLIT + paper_inset(width)
    }

    pub(super) fn shell_list(&self) -> Option<ListKey> {
        if self.weekly.is_open() || self.task_center_active() || self.full_settings() {
            return None;
        }
        match self.page {
            Page::Board if matches!(self.nav.mode, Mode::Week | Mode::Month) => {
                Some(ListKey::Schedule)
            }
            Page::Scopes if self.room.is_journal() && !self.room.is_resource_map() => {
                Some(ListKey::Journal)
            }
            Page::Scopes if self.room.tab() == ui::scopes::Tab::Directory => {
                Some(ListKey::Directory)
            }
            _ => None,
        }
    }

    pub(super) fn panes(&self, width: f32) -> Panes {
        let detached = self.weekly.is_open() || self.task_center_active() || self.full_settings();
        let details = if detached || self.page == Page::Chat {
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
        } else if self.sheet(width) {
            self.nav.compact_details
        } else {
            !self.nav.hide_details
        };
        let inbox = self.page == Page::Board && self.nav.in_inbox();
        let mut panes = Panes::fit(
            width,
            self.panels.rail(width),
            self.panels.drawer,
            !detached
                && self.page == Page::Review
                && !(self.panels.review_folded && self.review_can_fold(width)),
            details && !self.first_work() && self.page != Page::Review,
            if self.page == Page::Review {
                (self.shown.confirm || self.form.as_ref().is_some_and(|f| f.page == Page::Review))
                    .then_some(396.)
            } else {
                self.nav
                    .detail_width
                    .or_else(|| inbox.then(|| detail_width(width) + 60.))
            },
        );
        if self.panels.list_drawer && self.panels.drawer && self.shell_list().is_some() {
            panes.drawer = width - panes.rail - paper_inset(width) < 640.;
        }
        if let Some(key) = self.shell_list() {
            panes.list = self.panels.list_width(width, key);
            if key == ListKey::Schedule {
                panes.keep_columns();
            } else if panes.inspector {
                panes.reserve(width, 420., false);
            }
        } else if panes.inspector && inbox {
            panes.reserve(width, self.panels.inbox_min(width), true);
        } else if panes.inspector && panes.center == 0. {
            panes.overlay(width, false);
        }
        panes
    }
}

impl Panes {
    // The panel's outside gutter is not usable scheduling or editing space.
    pub(super) fn paper_width(&self) -> f32 {
        (self.center - self.list - self.trailing - 2.).max(0.)
    }

    // Preserve the calendar's width and hit testing. The temporary sheet
    // never changes the split size saved for a larger window.
    fn keep_columns(&mut self) {
        self.reserve(self.center + self.right + self.rail, WEEK_MIN, false);
    }

    fn reserve(&mut self, width: f32, min: f32, inbox: bool) {
        if !self.inspector || (self.paper_width() >= min && !self.floating) {
            return;
        }
        let room = width - self.rail - self.list - min - self.trailing - 2.;
        if room >= detail_width(width) {
            self.right = room;
            self.center = width - self.rail - room;
        } else {
            self.overlay(width, inbox);
        }
    }

    // A temporary sheet has its own width. Its scrim is the only hit area
    // outside the sheet; no list actions may fire through the dimmed paper.
    fn overlay(&mut self, width: f32, inbox: bool) {
        self.floating = true;
        self.center = width - self.rail;
        self.right = if width <= 620. {
            width
        } else if inbox {
            365.
        } else {
            330.
        };
    }

    fn fit(
        width: f32,
        rail: f32,
        temporary: bool,
        review: bool,
        inspector: bool,
        preferred: Option<f32>,
    ) -> Self {
        let drawer = temporary && (width < SIDEBAR || rail == ICON_RAIL);
        let available = width - rail;
        let detail = detail_width(width);
        let right = if review {
            if available < REVIEW_SPLIT + paper_inset(width) {
                available
            } else {
                preferred.unwrap_or(detail).clamp(detail, 396.)
            }
        } else if !inspector {
            0.
        } else if available < SPLIT {
            available
        } else {
            preferred.unwrap_or(detail).clamp(
                detail,
                (available - 470. - paper_inset(width)).clamp(detail, 540.),
            )
        };
        Self {
            list: 0.,
            trailing: trailing_gutter(width),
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
    fn inner_list_never_makes_a_wider_window_lose_its_reader() {
        for key in [ListKey::Schedule, ListKey::Inbox] {
            for hidden in [true, false] {
                let mut panels = Panels {
                    sidebar: true,
                    compact: false,
                    ..Default::default()
                };
                if hidden {
                    panels.hidden_lists.insert(key);
                }
                let mut docked = false;
                for width in 360..=1700 {
                    let width = width as f32;
                    let paper = panels.room(width, key);
                    let sheet = panels.sheet_for(width, key);
                    assert!(!docked || !sheet, "lost inspector at {width}");
                    docked = !sheet;
                    if docked {
                        assert!(
                            paper - detail_width(width)
                                >= if key == ListKey::Inbox {
                                    380.
                                } else {
                                    WEEK_MIN
                                }
                        );
                    }
                    if width == 780. && !hidden {
                        assert_eq!(paper, 489.);
                    }
                    if width == 1440. && !hidden {
                        assert_eq!(paper - detail_width(width), 675.);
                    }
                }
            }
        }
    }

    #[test]
    fn folding_inbox_list_preserves_the_reader_at_every_docked_width() {
        let mut panels = Panels {
            sidebar: true,
            compact: false,
            ..Default::default()
        };
        for hidden in [false, true] {
            if hidden {
                panels.hidden_lists.insert(ListKey::Inbox);
            }
            for w in 360..=1700 {
                let width = w as f32;
                for right in [detail_width(width) + 60., 540.] {
                    let mut panes =
                        Panes::fit(width, panels.rail(width), false, false, true, Some(right));
                    panes.reserve(width, panels.inbox_min(width), true);
                    assert_eq!(
                        panes.floating,
                        panels.sheet_for(width, ListKey::Inbox),
                        "width {width}, hidden {hidden}"
                    );
                    if !panes.floating {
                        assert!(panes.paper_width() >= 640.);
                    }
                }
            }
        }
    }

    #[test]
    fn normal_resizing_gives_width_back_to_calendar_and_review() {
        let mut last = 0.;
        for w in 1051..=1750 {
            let width = w as f32;
            let rail = rail_width(width, false);
            let mut panes = Panes::fit(width, rail, false, false, true, None);
            panes.keep_columns();
            assert!(!panes.floating);
            assert!(panes.paper_width() >= WEEK_MIN && panes.paper_width() >= last);
            assert_eq!(
                Panes::fit(width, rail, false, true, false, None).right,
                if width - rail < REVIEW_SPLIT + paper_inset(width) {
                    width - rail
                } else {
                    detail_width(width)
                }
            );
            last = panes.paper_width();
        }
        assert_eq!(detail_width(1350.), DETAIL_WIDTH);
        assert_eq!(rail_width(1189., false), rail_width(1190., false));
    }

    #[test]
    fn week_sheet_leaves_all_seven_column_hit_targets_in_place() {
        for width in [456., 600., 780., 850., 899.] {
            let mut p = Panes::fit(width, rail_width(width, false), false, false, true, None);
            p.keep_columns();
            assert!(p.floating);
            assert_eq!(p.rail + p.center, width);
            assert_eq!(p.right, if width <= 620. { width } else { 330. });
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
    fn growing_the_window_does_not_evict_docked_details() {
        let panels = Panels {
            sidebar: true,
            compact: false,
            ..Default::default()
        };
        for mode in [Mode::Week, Mode::Month, Mode::Graph, Mode::Items] {
            let mut docked = false;
            for width in 480..=1600 {
                let sheet = panels.needs_sheet(width as f32, mode);
                assert!(!(docked && sheet), "lost details at {width}");
                docked = !sheet;
            }
            assert!(docked);
        }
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
                        p.list = panels.list_width(width, ListKey::Schedule);
                        p.keep_columns();
                        assert_eq!(
                            dock,
                            width - rail - p.list
                                >= WEEK_MIN + detail_width(width) + paper_inset(width)
                        );
                        assert!(!dock || p.paper_width() >= WEEK_MIN);
                    }
                    assert!(!p.floating);
                    assert!(p.center > 0.);
                    assert!((p.center + p.right + rail - width).abs() < 0.001);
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
        let needed =
            (COMPACT_RAIL + detail_width(SIDEBAR) + WEEK_MIN + paper_inset(SIDEBAR)) as i32;
        for width in needed - 5..=needed + 5 {
            let mut p = Panes::fit(width as f32, COMPACT_RAIL, false, false, true, None);
            p.keep_columns();
            assert_eq!(p.floating, width < needed);
            assert!(p.paper_width() >= WEEK_MIN);
        }
    }

    #[test]
    fn icon_column_survives_small_windows_without_changing_wide_preferences() {
        assert_eq!(rail_width(SIDEBAR, false), crate::components::RAIL_LABELS);
        for w in 796..=1249 {
            let w = w as f32;
            let delta = rail_width(w + 1., false) - rail_width(w, false);
            assert!((0. ..=1.).contains(&delta));
            assert_eq!(rail_width(w, true), ICON_RAIL);
        }
        for w in [480., 620.] {
            for folded in [true, false] {
                let rail = rail_width(w, folded);
                assert_eq!(rail, 43.);
                let paper = Panes::fit(w, rail, false, false, false, None);
                assert_eq!(paper.paper_width(), w - 43. - 4. - 2.);
                let drawer = Panes::fit(w, rail, true, false, false, None);
                assert!(drawer.drawer);
                assert_eq!(drawer.paper_width(), paper.paper_width());
            }
        }
        for w in [621., 659., 660., 768., 900.] {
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
                    assert!(p.right >= detail_width(width));
                    assert!(p.center == 0. || p.paper_width() >= 470.);
                    let temp = Panes::fit(width, sidebar, true, review, true, Some(999.));
                    assert_eq!(p.center, temp.center);
                    assert_eq!(temp.drawer, width < SIDEBAR || sidebar == ICON_RAIL);
                }
            }
        }
    }
}
