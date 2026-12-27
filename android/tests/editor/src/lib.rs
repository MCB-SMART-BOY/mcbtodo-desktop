//! Rust-only lifecycle harness with a deterministic fake UI queue. No VM.
#![cfg(test)]
use std::{
    cell::RefCell,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};
mod mobile {
    use super::{Env, Result};
    pub fn with_env(f: impl FnOnce(&mut Env) -> Result<()>) -> Result<()> {
        f(&mut Env)
    }
}
type Result<T> = std::result::Result<T, String>;
struct Env;
impl Env {
    fn exception_clear(&self) {}
    fn with_local_frame<T>(
        &mut self,
        _: usize,
        f: impl FnOnce(&mut Self) -> Result<T>,
    ) -> Result<T> {
        f(self)
    }
}
#[derive(Default)]
pub struct AndroidApp {
    events: RefCell<Vec<Box<dyn FnOnce() + Send>>>,
}
impl AndroidApp {
    fn run_on_java_main_thread(&self, f: Box<dyn FnOnce() + Send>) {
        self.events.borrow_mut().push(f)
    }
    fn drain(&self) {
        let q = self.events.take();
        for f in q {
            f()
        }
    }
}
struct Widget {
    visible: bool,
    session: u64,
    ticks: usize,
    keyboard: Option<i32>,
    restart_only: bool,
}
static FORCE_ERROR: AtomicBool = AtomicBool::new(false);
impl Widget {
    fn new(_: &mut Env) -> Result<Self> {
        Ok(Self {
            visible: false,
            session: 0,
            ticks: 0,
            keyboard: None,
            restart_only: false,
        })
    }
    fn update(
        &mut self,
        _: &mut Env,
        session: u64,
        kind: Option<i32>,
        restart_only: bool,
    ) -> Result<()> {
        self.session = session;
        self.visible = kind.is_some();
        self.keyboard = kind;
        self.restart_only = restart_only;
        Ok(())
    }
    fn tick(&mut self, _: &mut Env) -> Result<()> {
        // A framework operation may synchronously re-enter another callback.
        // No widget guard may survive into such an operation.
        let editor = CONTROL.lock().unwrap().owner.upgrade().unwrap();
        assert!(editor.widget.try_lock().is_ok());
        self.ticks += 1;
        if FORCE_ERROR.swap(false, Ordering::SeqCst) {
            // A new GPUI request can arrive while the old UI edit fails.
            request(12, Some(1));
            return Err("synthetic stale editor tick".into());
        }
        Ok(())
    }
}
include!("../../../gpui-mobile/src/android/native_editor/state.rs");
static SCENARIO: Mutex<()> = Mutex::new(());
fn start() -> (std::sync::MutexGuard<'static, ()>, AndroidApp) {
    let guard = SCENARIO.lock().unwrap_or_else(|e| e.into_inner());
    {
        *CONTROL.lock().unwrap_or_else(|e| e.into_inner()) = Control::default();
    }
    FORCE_ERROR.store(false, Ordering::SeqCst);
    (guard, AndroidApp::default())
}
fn session(editor: &Arc<Editor>) -> Option<u64> {
    editor
        .widget
        .lock()
        .unwrap()
        .as_ref()
        .filter(|w| w.visible)
        .map(|w| w.session)
}
#[test]
fn active_focus_recreated_after_consumed_request() {
    let (_guard, app) = start();
    let old = attach();
    request(11, Some(1));
    poll(&app, &old);
    app.drain();
    assert_eq!(session(&old), Some(11));
    drop(old);
    let new = attach();
    poll(&app, &new);
    app.drain();
    assert_eq!(session(&new), Some(11));
}
#[test]
fn stale_error_must_not_clear_newer_request() {
    let (_guard, app) = start();
    let editor = attach();
    request(11, Some(1));
    FORCE_ERROR.store(true, Ordering::SeqCst);
    poll(&app, &editor);
    app.drain();
    poll(&app, &editor);
    app.drain();
    assert_eq!(session(&editor), Some(12));
}
#[test]
fn overlapping_instances_cannot_steal_successors_request() {
    let (_guard, app) = start();
    let old = attach();
    request(11, Some(1));
    poll(&app, &old);
    let new = attach();
    request(12, Some(2));
    poll(&app, &new);
    app.drain();
    assert_eq!(session(&old), None);
    assert_eq!(session(&new), Some(12));
}
#[test]
fn dropped_work_cannot_block_new_activity() {
    let (_guard, app) = start();
    let old = attach();
    request(11, Some(1));
    poll(&app, &old);
    drop(old);
    let new = attach();
    request(12, Some(2));
    poll(&app, &new);
    app.drain();
    assert_eq!(session(&new), Some(12));
}
#[test]
fn closed_input_is_not_reopened_on_recreation() {
    let (_guard, app) = start();
    let old = attach();
    request(11, Some(1));
    poll(&app, &old);
    app.drain();
    request(11, None);
    reset(12);
    poll(&app, &old);
    app.drain();
    drop(old);
    let new = attach();
    poll(&app, &new);
    app.drain();
    assert_eq!(session(&new), None);
    assert!(!pending());
}

#[test]
fn reset_keeps_keyboard_type_and_does_not_show_it_again() {
    let (_guard, app) = start();
    let editor = attach();
    for kind in 0..=5 {
        request(11, Some(kind));
        poll(&app, &editor);
        app.drain();
        reset(12);
        poll(&app, &editor);
        app.drain();
        let widget = editor.widget.lock().unwrap();
        let widget = widget.as_ref().unwrap();
        assert_eq!(widget.session, 12);
        assert_eq!(widget.keyboard, Some(kind));
        assert!(widget.restart_only);
    }
}

#[test]
fn reset_before_initial_focus_or_recreation_still_shows_the_keyboard() {
    let (_guard, app) = start();
    request(41, Some(5));
    reset(42);
    for _ in 0..2 {
        let editor = attach();
        poll(&app, &editor);
        app.drain();
        let widget = editor.widget.lock().unwrap();
        let widget = widget.as_ref().unwrap();
        assert_eq!(widget.session, 42);
        assert_eq!(widget.keyboard, Some(5));
        assert!(!widget.restart_only);
    }
}
