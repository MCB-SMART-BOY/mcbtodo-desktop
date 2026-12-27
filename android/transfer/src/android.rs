//! The activity owns one foreground dialog. Delivery is marshalled to the
//! app loop and claimed exactly once by the matching dialog or picker.
use super::policy::{diagnostic::Diagnostic, *};
use android_activity::{AndroidApp, MainEvent};
use anyhow::{Result, ensure};
use jni::{
    Env, EnvUnowned, JavaVM, NativeMethod,
    errors::ErrorPolicy,
    jni_sig as sig, jni_str as js,
    objects::{JObject, JValue},
    refs::Global,
};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

macro_rules! call {
    ($env:expr,$obj:expr,$name:literal,$sig:literal $(,$arg:expr)* $(,)?)=>{
        $env.call_method($obj,js!($name),sig!($sig),&[$(JValue::from($arg)),*])?
    }
}
mod documents;
pub use documents::{WriteDocument, choose_document};
mod files;
pub use files::pick_files;
mod ui;

type Object = Global<JObject<'static>>;
type Dispatch = fn(&Path, &str) -> String;
static CURRENT: Mutex<Weak<Shared>> = Mutex::new(Weak::new());
static IO: Mutex<()> = Mutex::new(());
const GENERIC: &str = "无法读取或验证本机数据。请保留原应用与文件，检查可用空间后重试。";
const DOCUMENT: i32 = 305;
const FILES: i32 = 304;
const IMPORT: i32 = 301;
const LAB: i32 = 302;
const BACKUP: i32 = 303;

enum Event {
    Button(Action),
    ChooseDocument(String, documents::Selected),
    PickFiles(bool, files::Reply),
    Files(Vec<Object>),
    Result(i32, Option<Object>),
    PickerError(i32),
    Done(Completion),
    RequestBackup,
    Fatal(Diagnostic),
}
struct Shared {
    resumed: AtomicBool,
    app: AndroidApp,
    activity: Object,
    home: PathBuf,
    dispatch: Dispatch,
    events: Mutex<VecDeque<Event>>,
    ui: Mutex<ui::Dialog>,
}
impl Shared {
    fn post(&self, event: Event) {
        self.events.lock().unwrap().push_back(event);
        self.app.create_waker().wake();
    }
    fn current(self: &Arc<Self>) -> bool {
        Weak::ptr_eq(&CURRENT.lock().unwrap(), &Arc::downgrade(self))
    }
    fn run_ui(self: &Arc<Self>, job: impl FnOnce(&Self, &mut Env) -> Result<()> + Send + 'static) {
        let weak = Arc::downgrade(self);
        self.app.run_on_java_main_thread(Box::new(move || {
            let Some(owner) = weak.upgrade() else {
                return;
            };
            if !owner.current() {
                return;
            }
            if managed(|env| job(&owner, env)).is_err() {
                log::warn!("Android dialog could not be displayed");
                let _ = managed(|env| {
                    call!(env, owner.activity.as_ref(), "finish", "()V");
                    Ok(())
                });
            }
        }));
    }
}

fn managed<T>(work: impl FnOnce(&mut Env) -> Result<T>) -> Result<T> {
    JavaVM::singleton()?.attach_current_thread(|env| {
        let result = env.with_local_frame(80, work);
        if result.is_err() {
            env.exception_clear();
        }
        result
    })
}
// Record a completed operation inside the JNI frame. Failure to tear down
// that frame cannot turn a confirmed or uncertain write into "not written".
fn managed_transfer<T>(fallback: T, work: impl FnOnce(&mut Env) -> Result<T>) -> T {
    let mut outcome = fallback;
    if managed(|env| {
        outcome = work(env)?;
        Ok(())
    })
    .is_err()
    {
        log::warn!("Android document session unavailable");
    }
    outcome
}

fn current() -> Option<Arc<Shared>> {
    CURRENT.lock().unwrap().upgrade()
}
pub fn backup() {
    if let Some(s) = current() {
        s.post(Event::RequestBackup);
    }
}
pub fn startup_error(reason: Diagnostic) {
    if let Some(s) = current() {
        s.events.lock().unwrap().push_front(Event::Fatal(reason));
        s.app.create_waker().wake();
    }
}

// Provider exceptions and panic payloads may contain URIs or document text.
struct CallbackError;
impl ErrorPolicy<(), jni::errors::Error> for CallbackError {
    type Captures<'local: 'method, 'method> = ();

    fn on_error<'local: 'method, 'method>(
        env: &mut Env<'local>,
        _: &mut Self::Captures<'local, 'method>,
        _: jni::errors::Error,
    ) -> jni::errors::Result<()> {
        env.exception_clear();
        log::warn!("Android document callback failed");
        Ok(())
    }
    fn on_panic<'local: 'method, 'method>(
        env: &mut Env<'local>,
        _: &mut Self::Captures<'local, 'method>,
        _: Box<dyn std::any::Any + Send>,
    ) -> jni::errors::Result<()> {
        env.exception_clear();
        log::warn!("Android document callback interrupted");
        Ok(())
    }
}

extern "system" fn click<'a>(mut raw: EnvUnowned<'a>, this: JObject<'a>, button: JObject<'a>) {
    raw.with_env(|env| -> jni::errors::Result<()> {
        if ui::startup_click(env, &this, &button)? {
            return Ok(());
        }
        let Some(owner) = current() else {
            return Ok(());
        };
        if !env.is_same_object(&this, owner.activity.as_ref())? {
            return Ok(());
        }
        let mut dialog = owner.ui.lock().unwrap();
        for (view, action) in &dialog.buttons {
            if env.is_same_object(view.as_ref(), &button)? {
                owner.post(Event::Button(action.clone()));
                dialog.buttons.clear();
                break;
            }
        }
        Ok(())
    })
    .resolve::<CallbackError>();
}

extern "system" fn result<'a>(
    mut raw: EnvUnowned<'a>,
    this: JObject<'a>,
    code: i32,
    status: i32,
    data: JObject<'a>,
) {
    raw.with_env(|env| -> jni::errors::Result<()> {
        let Some(owner) = current() else {
            return Ok(());
        };
        if !matches!(code, IMPORT | LAB | BACKUP | FILES | DOCUMENT)
            || !env.is_same_object(&this, owner.activity.as_ref())?
        {
            return Ok(());
        }
        if code == FILES {
            if status == 0 {
                owner.post(Event::Files(vec![]));
            } else if status != -1 || data.is_null() {
                owner.post(Event::PickerError(code));
            } else {
                match files::selection(env, &data) {
                    Ok(uris) => owner.post(Event::Files(uris)),
                    Err(_) => {
                        env.exception_clear();
                        owner.post(Event::PickerError(code));
                    }
                }
            }
            return Ok(());
        }
        if status != -1 {
            owner.post(Event::Result(code, None));
            return Ok(());
        }
        let selected = (|| -> jni::errors::Result<Object> {
            if data.is_null() {
                return Err(jni::errors::Error::NullPtr("missing document result"));
            }
            let uri = call!(env, &data, "getData", "()Landroid/net/Uri;").l()?;
            if uri.is_null() {
                return Err(jni::errors::Error::NullPtr("missing uri"));
            }
            env.new_global_ref(uri)
        })();
        match selected {
            Ok(uri) => owner.post(Event::Result(code, Some(uri))),
            Err(_) => {
                env.exception_clear();
                owner.post(Event::PickerError(code));
            }
        }
        Ok(())
    })
    .resolve::<CallbackError>();
}

/// Bind methods before any fallible workspace setup. The Android onStart
/// handshake waits for the first poll, even on restoration of picker state.
pub fn register(app: &AndroidApp) -> Result<()> {
    managed(|env| {
        let raw: jni::sys::jobject = app.activity_as_ptr().cast();
        // SAFETY: the AndroidApp remains alive throughout this borrow.
        let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
        let object = activity.as_ref();
        let class = env.get_object_class(object)?;
        // SAFETY: exact instance methods declared by platform_dex. NativeActivity
        // loads the library with dlopen, so ART symbol lookup is insufficient.
        unsafe {
            env.register_native_methods(
                class,
                &[
                    NativeMethod::from_raw_parts(
                        js!("onActivityResult"),
                        js!("(IILandroid/content/Intent;)V"),
                        result as *mut _,
                    ),
                    NativeMethod::from_raw_parts(
                        js!("onClick"),
                        js!("(Landroid/view/View;)V"),
                        click as *mut _,
                    ),
                ],
            )?;
        }
        Ok(())
    })
}

/// No session or valid home directory is required. If the full binding
/// failed, independently try just the generated onClick method.
pub fn failed_start(app: &AndroidApp, reason: Diagnostic) {
    let startup = Arc::new(ui::Startup::default());
    let mut done = false;
    let mut shown = false;
    let mut active = false;
    while !done {
        let fallback = active && shown && reason == Diagnostic::Binding;
        app.poll_events(
            fallback.then(|| std::time::Duration::from_millis(400)),
            |event| match event {
                android_activity::PollEvent::Main(MainEvent::Destroy) => done = true,
                android_activity::PollEvent::Main(MainEvent::Resume { .. }) => active = true,
                android_activity::PollEvent::Main(MainEvent::Pause | MainEvent::Stop) => {
                    active = false
                }
                _ => {}
            },
        );
        if done || !active {
            continue;
        }
        let weak = Arc::downgrade(&startup);
        if shown {
            if fallback {
                app.run_on_java_main_thread(Box::new(move || {
                    if let Some(slot) = weak.upgrade() {
                        let _ = managed(|env| ui::check_closed(&slot, env));
                    }
                }));
            }
            continue;
        }
        shown = true;
        let live = app.clone();
        app.run_on_java_main_thread(Box::new(move || {
            let Some(slot) = weak.upgrade() else {
                return;
            };
            let _ = managed(|env| {
                let raw: jni::sys::jobject = live.activity_as_ptr().cast();
                // SAFETY: current Activity's looper, guarded by its live slot.
                let act = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
                let activity = act.as_ref();
                let bind = reason != Diagnostic::Binding || {
                    let class = env.get_object_class(activity)?;
                    // SAFETY: exact generated View.OnClickListener instance method.
                    let registered = unsafe {
                        env.register_native_methods(
                            class,
                            &[NativeMethod::from_raw_parts(
                                js!("onClick"),
                                js!("(Landroid/view/View;)V"),
                                click as *mut _,
                            )],
                        )
                    }
                    .is_ok();
                    if !registered {
                        env.exception_clear();
                    }
                    registered
                };
                if ui::show_startup(&slot, env, activity, reason, bind).is_err() {
                    env.exception_clear();
                    if ui::toast(env, activity, reason.details()).is_err() {
                        env.exception_clear();
                    }
                    call!(env, activity, "finish", "()V");
                }
                Ok(())
            });
        }));
    }
}

pub struct Session {
    shared: Arc<Shared>,
    startup: Option<Arc<ui::Startup>>,
    flow: Flow,
    active: bool,
    busy: bool,
    cleanup: Option<PrivateCopy>,
    started: bool,
    picker: Option<i32>,
    first: bool,
    files: Option<(bool, files::Reply)>,
    document: Option<documents::Selected>,
}
impl Session {
    pub fn attach(
        app: &AndroidApp,
        home: &Path,
        lab: bool,
        already_open: bool,
        dispatch: Dispatch,
    ) -> Result<Self> {
        let activity = managed(|env| {
            let raw: jni::sys::jobject = app.activity_as_ptr().cast();
            // SAFETY: this Activity owns the reference until Destroy.
            let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
            Ok(env.new_global_ref(activity.as_ref())?)
        })?;
        let shared = Arc::new(Shared {
            resumed: AtomicBool::new(false),
            app: app.clone(),
            activity,
            home: home.canonicalize()?,
            dispatch,
            events: Mutex::default(),
            ui: Mutex::default(),
        });
        *CURRENT.lock().unwrap() = Arc::downgrade(&shared);
        Ok(Self {
            shared,
            startup: None,
            flow: if lab { Flow::Lab } else { Flow::Gate },
            active: false,
            busy: false,
            cleanup: None,
            started: already_open,
            picker: None,
            first: !already_open,
            files: None,
            document: None,
        })
    }

    pub fn event(&mut self, event: &MainEvent<'_>) {
        match event {
            MainEvent::Resume { loader, .. } => {
                self.active = true;
                self.shared.resumed.store(true, Ordering::Release);
                if self.first {
                    self.first = false;
                    let saved = loader.load().unwrap_or_default();
                    // Revalidate imports after process loss. Never resume an old
                    // backup or an outbound write without a live authorization.
                    let restored = self.flow == Flow::Gate
                        && saved == b"mcbtodo#import1"
                        && self
                            .shared
                            .events
                            .lock()
                            .unwrap()
                            .iter()
                            .any(|e| matches!(e, Event::Result(IMPORT, _)));
                    if restored {
                        self.picker = Some(IMPORT);
                    } else if self.flow == Flow::Lab {
                        self.apply(Action::Prompt);
                    } else {
                        self.apply(Action::Check(Op::Prepare, None));
                    }
                }
            }
            MainEvent::SaveState { saver, .. } if self.picker == Some(IMPORT) => {
                saver.store(b"mcbtodo#import1")
            }
            MainEvent::Pause | MainEvent::Stop => {
                self.active = false;
                self.shared.resumed.store(false, Ordering::Release);
            }
            MainEvent::Destroy => {
                self.active = false;
                let mut slot = CURRENT.lock().unwrap();
                if Weak::ptr_eq(&slot, &Arc::downgrade(&self.shared)) {
                    *slot = Weak::new();
                }
            }
            _ => {}
        }
    }
    pub fn advance(&mut self) -> Option<bool> {
        if !self.active || self.startup.is_some() {
            return None;
        }
        loop {
            let event = self.shared.events.lock().unwrap().pop_front()?;
            let done: Completion = match event {
                Event::ChooseDocument(name, reply) => {
                    if !self.started
                        || self.flow != Flow::Gate
                        || self.busy
                        || self.picker.is_some()
                    {
                        reply(Err(anyhow::anyhow!("文件选择器忙，请稍后重试")));
                        continue;
                    }
                    self.picker = Some(DOCUMENT);
                    self.document = Some(reply);
                    self.shared.run_ui(move |owner, env| {
                        if ui::pick(owner, env, DOCUMENT, false, Some(&name)).is_err() {
                            env.exception_clear();
                            owner.post(Event::PickerError(DOCUMENT));
                        }
                        Ok(())
                    });
                    continue;
                }
                Event::Result(DOCUMENT, uri) if self.picker == Some(DOCUMENT) => {
                    self.picker = None;
                    if let Some(reply) = self.document.take() {
                        reply(Ok(uri.map(|uri| documents::writer(&self.shared, uri))));
                    }
                    continue;
                }
                Event::PickerError(DOCUMENT) if self.picker == Some(DOCUMENT) => {
                    self.picker = None;
                    if let Some(reply) = self.document.take() {
                        reply(Err(anyhow::anyhow!("无法选择新文件")));
                    }
                    continue;
                }
                Event::PickFiles(multiple, reply) => {
                    if !self.started
                        || self.flow != Flow::Gate
                        || self.busy
                        || self.picker.is_some()
                    {
                        reply(Err(anyhow::anyhow!("文件选择器忙，请稍后重试")));
                        continue;
                    }
                    self.files = Some((multiple, reply));
                    self.picker = Some(FILES);
                    self.shared.run_ui(move |owner, env| {
                        if ui::pick(owner, env, FILES, multiple, None).is_err() {
                            env.exception_clear();
                            owner.post(Event::PickerError(FILES));
                        }
                        Ok(())
                    });
                    continue;
                }
                Event::Files(uris) if self.picker == Some(FILES) => {
                    self.picker = None;
                    if let Some((multiple, reply)) = self.files.take() {
                        if !multiple && uris.len() > 1 {
                            reply(Err(anyhow::anyhow!("请选择单个文件")));
                        } else {
                            files::deliver(self.shared.clone(), uris, reply);
                        }
                    }
                    continue;
                }
                Event::PickerError(FILES) if self.picker == Some(FILES) => {
                    self.picker = None;
                    if let Some((_, reply)) = self.files.take() {
                        reply(Err(anyhow::anyhow!("系统文件选择器不可用")));
                    }
                    continue;
                }
                Event::RequestBackup
                    if self.started && self.flow == Flow::Gate && self.picker.is_none() =>
                {
                    self.flow = Flow::Backup;
                    Action::Prompt.into()
                }
                Event::Done(done) if self.busy => {
                    self.busy = false;
                    done
                }
                Event::Button(a) if !self.busy && self.picker.is_none() => {
                    // Acknowledging a warning may retry unlink once. This worker
                    // has no document URI, owner dispatch or write capability.
                    if let Some(copy) = self.cleanup.take() {
                        let home = self.shared.home.clone();
                        let _ = std::thread::Builder::new()
                            .name("private-cleanup".into())
                            .spawn(move || {
                                let _guard = IO.lock().unwrap_or_else(|e| e.into_inner());
                                let _ = copy.remove(&home);
                            });
                    }
                    a.into()
                }
                Event::PickerError(code) if self.picker == Some(code) => {
                    self.picker = None;
                    Action::Failed(Problem::Picker).into()
                }
                Event::Result(code, uri) if self.picker == Some(code) => {
                    self.picker = None;
                    if let Some(uri) = uri {
                        self.work(documents::Job::Selected(self.flow, uri));
                        continue;
                    }
                    match self.flow {
                        Flow::Gate => Action::Check(Op::Prepare, None),
                        Flow::Lab => Action::Prompt,
                        Flow::Backup => Action::Close,
                    }
                    .into()
                }
                Event::Fatal(reason) => {
                    let slot = Arc::new(ui::Startup::default());
                    self.startup = Some(slot.clone());
                    self.shared.run_ui(move |owner, env| {
                        ui::dismiss(owner, env)?;
                        ui::show_startup(&slot, env, owner.activity.as_ref(), reason, true)
                    });
                    return None;
                }
                _ => continue,
            };
            if let Action::Open(create) = done.action {
                if !self.started && self.flow == Flow::Gate {
                    self.started = true;
                    self.shared.run_ui(ui::dismiss);
                    return Some(create);
                }
            } else {
                self.apply(done);
            }
        }
    }
    fn apply(&mut self, result: impl Into<Completion>) {
        let mut done = result.into();
        match done.action {
            Action::Check(op, token) => self.work(documents::Job::Check(op, token)),
            Action::Discard => self.work(documents::Job::Discard),
            Action::Pick => {
                let code = match self.flow {
                    Flow::Gate => IMPORT,
                    Flow::Lab => LAB,
                    Flow::Backup => BACKUP,
                };
                self.picker = Some(code);
                self.shared.run_ui(move |owner, env| {
                    ui::dismiss(owner, env)?;
                    if ui::pick(owner, env, code, false, None).is_err() {
                        env.exception_clear();
                        owner.post(Event::PickerError(code));
                    }
                    Ok(())
                });
            }
            Action::Close => {
                let finish = self.flow != Flow::Backup;
                self.shared.run_ui(move |owner, env| {
                    ui::dismiss(owner, env)?;
                    if finish {
                        call!(env, owner.activity.as_ref(), "finish", "()V");
                    }
                    Ok(())
                });
                if !finish {
                    self.flow = Flow::Gate;
                }
            }
            _ => {
                self.cleanup = done.retry.take();
                let staged = self
                    .shared
                    .home
                    .join(INPUT)
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file());
                let screen = done.panel(self.flow, staged).unwrap_or_else(|_| {
                    Panel::new("无法继续", GENERIC, vec![("关闭", Action::Close)])
                });
                self.shared
                    .run_ui(move |owner, env| ui::show(owner, env, screen));
            }
        }
    }
    fn work(&mut self, job: documents::Job) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.shared
            .run_ui(|owner, env| ui::show(owner, env, Panel::checking()));
        let owner = self.shared.clone();
        if std::thread::Builder::new()
            .name("workspace-transfer".into())
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let _guard = IO.lock().unwrap_or_else(|e| e.into_inner());
                if !owner.current() {
                    return;
                }
                let done = managed_transfer(Action::Failed(Problem::Local).into(), |env| {
                    documents::execute(&owner, env, job)
                });
                owner.post(Event::Done(done));
            })
            .is_err()
        {
            self.shared
                .post(Event::Done(Action::Failed(Problem::Local).into()));
        }
    }
}
