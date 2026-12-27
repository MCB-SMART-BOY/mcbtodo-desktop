use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Work {
    Waiting,
    Receipt,
}

// An independent expected payload, used only by the synthetic APK and tests.
#[cfg(any(test, feature = "probe"))]
pub(super) fn probe_content(id: i32, visibility: i32, title: &str, body: &str) -> Option<Work> {
    match (id, visibility, title, body) {
        (1, 0, "正在等待本地操作完成", "点按返回工作台查看进度。") => {
            Some(Work::Waiting)
        }
        (1, 0, "有操作待核对回执", "结果尚未确认，不会自动重发。点按打开工作台。") => {
            Some(Work::Receipt)
        }
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Effect {
    None,
    Cancel,
    Delay(u64),
    Show(Work),
}

#[derive(Default)]
pub(super) struct Model {
    views: BTreeMap<u64, Work>,
    background: bool,
    status: Option<Work>,
    generation: u64,
    timer: Option<u64>,
}

impl Model {
    // The only event setting this true is a non-configuration MainEvent::Stop.
    #[cfg(any(test, feature = "probe"))]
    pub(super) fn stopped(&self) -> bool {
        self.background
    }

    pub(super) fn attach(&mut self) -> Effect {
        self.background = false;
        self.status = None;
        self.timer = None;
        Effect::Cancel // a previous process might have been killed mid-write
    }

    pub(super) fn visibility(&mut self, visible: bool, rotating: bool) -> Effect {
        if !visible && rotating {
            return Effect::None;
        }
        self.background = !visible;
        self.update()
    }

    #[cfg(test)]
    fn report(&mut self, view: u64, state: i32) -> Effect {
        self.record(view, state);
        self.update()
    }

    pub(super) fn record(&mut self, view: u64, state: i32) {
        match state {
            0 => self.views.remove(&view),
            1 => self.views.insert(view, Work::Waiting),
            2 => self.views.insert(view, Work::Receipt),
            _ => None,
        };
    }

    pub(super) fn update(&mut self) -> Effect {
        let next = if self.background {
            self.views.values().max().copied()
        } else {
            None
        };
        if self.status == next {
            return Effect::None;
        }
        self.timer = None;
        self.status = next;
        match next {
            None => Effect::Cancel,
            Some(Work::Receipt) => Effect::Show(Work::Receipt),
            Some(Work::Waiting) => {
                self.generation = self.generation.wrapping_add(1);
                self.timer = Some(self.generation);
                Effect::Delay(self.generation)
            }
        }
    }

    pub(super) fn elapsed(&mut self, generation: u64) -> Effect {
        if self.timer == Some(generation) {
            self.timer = None;
            Effect::Show(Work::Waiting)
        } else {
            Effect::None
        }
    }
}

pub(super) fn ask_first(api: i32, granted: bool, asked: bool) -> bool {
    api >= 33 && !granted && !asked
}

#[cfg(test)]
mod tests {
    use super::{Effect::*, Model, Work, ask_first, probe_content};
    const A: u64 = 5;
    const B: u64 = (1 << 48) + A;

    #[test]
    fn probe_requires_the_current_activity_to_have_stopped_without_rotating() {
        let mut m = Model::default();
        m.attach();
        m.visibility(true, false);
        assert!(!m.stopped());
        m.visibility(false, true);
        assert!(!m.stopped());
        m.visibility(false, false);
        assert!(m.stopped());
        m.visibility(true, false);
        assert!(!m.stopped());
        m.visibility(false, false);
        m.attach();
        assert!(!m.stopped());
    }

    #[test]
    fn probe_rejects_the_wrong_id_visibility_or_any_unexpected_body() {
        for (kind, title, body) in [
            (
                Work::Waiting,
                "正在等待本地操作完成",
                "点按返回工作台查看进度。",
            ),
            (
                Work::Receipt,
                "有操作待核对回执",
                "结果尚未确认，不会自动重发。点按打开工作台。",
            ),
        ] {
            assert_eq!(probe_content(1, 0, title, body), Some(kind));
            assert!(probe_content(2, 0, title, body).is_none());
            assert!(probe_content(1, 1, title, body).is_none());
            assert!(probe_content(1, 0, "", body).is_none());
            assert!(probe_content(1, 0, title, "不会自动重发").is_none());
            assert!(probe_content(1, 0, title, &format!("{body}示例详情")).is_none());
        }
    }

    #[test]
    fn foreground_and_rotation_hide_both_states() {
        let mut m = Model::default();
        assert_eq!(m.attach(), Cancel);
        assert_eq!(m.report(A, 1), None);
        assert_eq!(m.report(B, 2), None);
        assert_eq!(m.visibility(false, true), None);
        assert_eq!(m.visibility(true, false), None);
        assert_eq!(m.visibility(false, false), Show(Work::Receipt));
        assert_eq!(m.visibility(true, false), Cancel);
    }

    #[test]
    fn repeated_progress_never_resets_the_delayed_notification() {
        let mut m = Model::default();
        m.report(A, 1);
        m.report(B, 1);
        let Delay(token) = m.visibility(false, false) else {
            panic!()
        };
        assert_eq!(m.report(A, 0), None);
        assert_eq!(m.report(B, 1), None);
        assert_eq!(m.report(B, -7), None);
        assert_eq!(m.elapsed(token), Show(Work::Waiting));
        assert_eq!(m.elapsed(token), None);
        assert_eq!(m.report(B, 0), Cancel);
    }

    #[test]
    fn receipt_replaces_timer_then_rearms_other_views() {
        let mut m = Model::default();
        m.visibility(false, false);
        let Delay(old) = m.report(A, 1) else { panic!() };
        assert_eq!(m.report(B, 2), Show(Work::Receipt));
        assert_eq!(m.elapsed(old), None);
        assert_eq!(m.report(A, 1), None);
        let Delay(new) = m.report(B, 0) else { panic!() };
        assert_ne!(new, old);
        assert_eq!(m.elapsed(old), None);
        assert_eq!(m.report(A, 0), Cancel);
        assert_eq!(m.elapsed(new), None);
    }

    #[test]
    fn replacement_activity_discards_old_timers_but_retains_live_views() {
        let mut m = Model::default();
        m.visibility(false, false);
        let Delay(old) = m.report(A, 1) else { panic!() };
        assert_eq!(m.attach(), Cancel);
        assert_eq!(m.elapsed(old), None);
        let Delay(new) = m.visibility(false, false) else {
            panic!()
        };
        assert_eq!(m.elapsed(new), Show(Work::Waiting));
        assert_eq!(m.visibility(true, false), Cancel);
    }

    #[test]
    fn updates_during_recreation_supersede_old_notifications() {
        let mut m = Model::default();
        m.report(A, 2);
        assert_eq!(m.visibility(false, false), Show(Work::Receipt));
        m.record(A, 0);
        m.record(B, 1);
        assert_eq!(m.attach(), Cancel);
        let Delay(fresh) = m.visibility(false, false) else {
            panic!()
        };
        assert_eq!(m.elapsed(fresh), Show(Work::Waiting));
        m.record(B, 0);
        assert_eq!(m.attach(), Cancel);
        assert_eq!(m.visibility(false, false), None);
    }

    #[test]
    fn runtime_permission_is_only_for_the_first_explicit_request() {
        for api in 26..=37 {
            assert_eq!(ask_first(api, false, false), api >= 33);
            assert!(!ask_first(api, false, true));
            assert!(!ask_first(api, true, false));
            assert!(!ask_first(api, true, true));
        }
    }
}
