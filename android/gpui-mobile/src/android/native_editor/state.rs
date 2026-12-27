struct Focus {
    session: u64,
    kind: Option<i32>,
    reset: bool,
}

#[derive(Default)]
pub struct Editor {
    scheduled: AtomicBool,
    widget: Mutex<Option<Widget>>,
    applied: Mutex<Option<Arc<Focus>>>,
}

#[derive(Default)]
struct Control {
    owner: std::sync::Weak<Editor>,
    desired: Option<Arc<Focus>>,
    pending: bool,
}
static CONTROL: Mutex<Control> = Mutex::new(Control {
    owner: std::sync::Weak::new(),
    desired: None,
    pending: false,
});

impl Control {
    fn owns(&self, editor: &Arc<Editor>) -> bool {
        self.owner.ptr_eq(&Arc::downgrade(editor))
    }
    fn matches(&self, editor: &Arc<Editor>, focus: &Arc<Focus>) -> bool {
        self.owns(editor) && self.desired.as_ref().is_some_and(|f| Arc::ptr_eq(f, focus))
    }
}

// Keep the desired focus, never editor contents, across Activity replacement.
// A new request gets its own token even when the session/kind are unchanged.
pub fn request(session: u64, kind: Option<i32>) {
    let mut state = CONTROL.lock().unwrap();
    state.desired = Some(Arc::new(Focus {
        session,
        kind,
        reset: false,
    }));
    state.pending = true;
}
// A GPUI composition reset only replaces the connection. Never turn a
// number/email keyboard into a text field or reopen a dismissed keyboard.
pub fn reset(session: u64) {
    let mut state = CONTROL.lock().unwrap();
    if let Some(kind) = state.desired.as_ref().and_then(|f| f.kind) {
        state.desired = Some(Arc::new(Focus {
            session,
            kind: Some(kind),
            reset: true,
        }));
        state.pending = true;
    }
}
pub fn pending() -> bool {
    CONTROL.lock().unwrap().pending
}
pub fn attach() -> Arc<Editor> {
    let editor = Arc::default();
    let mut state = CONTROL.lock().unwrap();
    state.owner = Arc::downgrade(&editor);
    state.pending = state
        .desired
        .as_ref()
        .is_some_and(|request| request.kind.is_some());
    editor
}

pub fn poll(app: &AndroidApp, editor: &Arc<Editor>) {
    if !pending() || editor.scheduled.swap(true, Ordering::AcqRel) {
        return;
    }
    let current = Arc::downgrade(editor);
    app.run_on_java_main_thread(Box::new(move || {
        let Some(editor) = current.upgrade() else {
            return;
        };
        update_on_ui(&editor);
        editor.scheduled.store(false, Ordering::Release);
    }));
}

fn update_on_ui(editor: &Arc<Editor>) {
    let focus = {
        let state = CONTROL.lock().unwrap();
        if !state.owns(editor) || !state.pending {
            return;
        }
        let Some(focus) = state.desired.clone() else {
            return;
        };
        focus
    };
    let Focus {
        session,
        kind,
        reset,
    } = *focus;
    // The scheduled flag serializes polls. Framework calls may synchronously
    // re-enter JNI, so borrow the widget without retaining the mutex guard.
    let mut slot = editor.widget.lock().unwrap().take();
    let result = mobile::with_env(|env| {
        let r = env.with_local_frame(48, |env| -> Result<()> {
            let applied = editor.applied.lock().unwrap().clone();
            let new_request = !applied
                .as_ref()
                .is_some_and(|last| Arc::ptr_eq(last, &focus));
            if new_request {
                if kind.is_some() && slot.is_none() {
                    slot = Some(Widget::new(env)?);
                }
                if let Some(w) = slot.as_mut() {
                    // A reset may coalesce with an unapplied first show, or
                    // outlive the Activity. A new widget still needs focus.
                    let restart_only =
                        reset && applied.as_ref().is_some_and(|last| last.kind == kind);
                    w.update(env, session, kind, restart_only)?;
                }
                *editor.applied.lock().unwrap() = Some(focus.clone());
            }
            if let Some(w) = slot.as_mut().filter(|w| w.visible) {
                if CONTROL.lock().unwrap().matches(editor, &focus) {
                    w.tick(env)?;
                }
            }
            Ok(())
        });
        if r.is_err() {
            env.exception_clear();
        }
        r.map_err(|e| e.to_string())
    });
    *editor.widget.lock().unwrap() = slot;
    if kind.is_none() || result.is_err() {
        let mut state = CONTROL.lock().unwrap();
        if state.matches(editor, &focus) {
            state.pending = false;
        }
    }
    if let Err(error) = result {
        log::error!("framework editor unavailable: {error}");
    }
}
