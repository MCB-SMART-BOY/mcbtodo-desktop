//! NativeActivity host for the shared workbench and the isolated Lab exporter.
use android_activity::{
    AndroidApp, InputStatus, MainEvent, PollEvent,
    input::{InputEvent, KeyAction},
};
use anyhow::{Context, Result, ensure};
use gpui_mobile::android::{host, jni as mobile, native_editor};
use jni::{
    JavaVM, jni_sig as sig, jni_str as js,
    objects::{JObject, JValue as V},
};
use mcbtodo_android_owner as android;
use mcbtodo_client::{desk::Desk, model::WorkspacePaths};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use transfer::policy::diagnostic::Diagnostic;

fn startup_error(reason: Diagnostic) {
    let reason = *FAILED.get_or_init(|| reason);
    transfer::startup_error(reason);
}
static FAILED: std::sync::OnceLock<Diagnostic> = std::sync::OnceLock::new();
static RUNNING: AtomicBool = AtomicBool::new(false);
fn open_local(home: &Path, create: bool) -> Result<Desk> {
    ensure!(home.is_absolute() && home.is_dir(), "无法取得应用私有目录");
    let home = home.canonicalize()?;
    let paths = WorkspacePaths::from_home(home);
    ensure!(
        WorkspacePaths::discover()?.home_dir().canonicalize()? == paths.home_dir(),
        "应用主目录不一致，已停止打开"
    );
    workbench::Appearance::initialize(&paths, None);
    let zone = paths.workspace_timezone()?;
    let open = if create {
        android::open_or_create
    } else {
        android::open
    };
    open(&paths, paths.vault_root(), zone).context("无法打开本地工作区。请保留应用及数据")
}

fn setup(app: &AndroidApp) -> Result<(PathBuf, bool)> {
    // SAFETY: AndroidApp owns the VM and Activity for this invocation.
    let vm = unsafe { JavaVM::from_raw(app.vm_as_ptr().cast()) };
    let activity: jni::sys::jobject = app.activity_as_ptr().cast();
    let (home, cache) =
        vm.attach_current_thread(|env| -> jni::errors::Result<(PathBuf, PathBuf)> {
            // SAFETY: the app owns a strong JNI global and outlives this borrow.
            let global = unsafe { env.as_cast_raw::<jni::refs::Global<JObject>>(&activity)? };
            let a = global.as_ref();
            mobile::set_host_activity(env, a)
                .map_err(|_| jni::errors::Error::NullPtr("Activity"))?;
            let dir = env
                .call_method(a, js!("getFilesDir"), sig!("()Ljava/io/File;"), &[])?
                .l()?;
            let temp = env
                .call_method(a, js!("getCacheDir"), sig!("()Ljava/io/File;"), &[])?
                .l()?;
            let home = env
                .call_method(
                    &dir,
                    js!("getCanonicalPath"),
                    sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            let tmp = env
                .call_method(
                    &temp,
                    js!("getCanonicalPath"),
                    sig!("()Ljava/lang/String;"),
                    &[],
                )?
                .l()?;
            let tz = env
                .call_static_method(
                    js!("java/util/TimeZone"),
                    js!("getDefault"),
                    sig!("()Ljava/util/TimeZone;"),
                    &[],
                )?
                .l()?;
            let tz = env
                .call_method(&tz, js!("getID"), sig!("()Ljava/lang/String;"), &[])?
                .l()?;
            let home = mobile::get_string(env, &home);
            let tmp = mobile::get_string(env, &tmp);
            let tz = mobile::get_string(env, &tz);
            for (name, value) in [
                ("HOME", home.as_str()),
                ("TMPDIR", tmp.as_str()),
                ("TZ", tz.as_str()),
                ("RUST_MIN_STACK", "8388608"),
            ] {
                let name = env.new_string(name)?;
                let value = env.new_string(value)?;
                env.call_static_method(
                    js!("android/system/Os"),
                    js!("setenv"),
                    sig!("(Ljava/lang/String;Ljava/lang/String;Z)V"),
                    &[V::Object(&name), V::Object(&value), V::Bool(true)],
                )?;
            }
            Ok((PathBuf::from(home), PathBuf::from(tmp)))
        })?;
    let home = home.canonicalize()?;
    let cache = cache.canonicalize()?;
    let lab = home.ends_with("io.github.mcbsmartboy.mcbtodo.desktop.lab/files");
    #[cfg(feature = "probe")]
    ensure!(
        home.ends_with("io.github.mcbsmartboy.mcbtodo.gpuiprobe/files"),
        "wrong probe identity"
    );
    #[cfg(not(feature = "probe"))]
    ensure!(
        lab || home.ends_with("io.github.mcbsmartboy.mcbtodo/files"),
        "unexpected app identity"
    );
    ensure!(
        cache.is_dir()
            && cache.parent() == home.parent()
            && cache.ends_with("cache")
            && std::env::temp_dir().canonicalize()? == cache,
        "wrong cache path"
    );
    static CACHE_CLEANED: std::sync::Once = std::sync::Once::new();
    CACHE_CLEANED.call_once(|| {
        if transfer::policy::clean_picker_cache(&cache).is_err() {
            log::warn!("old picker cache unavailable");
        }
    });
    Ok((home, lab))
}

fn export_document(name: String) -> workbench::AndroidPick {
    use transfer::policy::{Access, FileIssue};
    use workbench::{AndroidAccess, AndroidExportError as Export};

    let (tx, rx) = futures::channel::oneshot::channel();
    transfer::choose_document(
        name,
        Box::new(move |result| {
            let _ = tx.send(result);
        }),
    );
    Box::pin(async move {
        let selected = rx
            .await
            .map_err(|_| Export::Picker)?
            .map_err(|_| Export::Picker)?;
        Ok(selected.map(|write| -> workbench::AndroidWrite {
            Box::new(move |text, check| {
                write(
                    text,
                    Box::new(move || {
                        check().map_err(|reason| match reason {
                            AndroidAccess::Changed => Access::Changed,
                            AndroidAccess::Unavailable => Access::Unavailable,
                        })
                    }),
                )
                .map_err(|issue| match issue {
                    FileIssue::Source | FileIssue::Unreadable => Export::Unreadable,
                    FileIssue::Occupied => Export::Occupied,
                    FileIssue::Access(Access::Changed) => Export::Access(AndroidAccess::Changed),
                    FileIssue::Access(Access::Unavailable) => {
                        Export::Access(AndroidAccess::Unavailable)
                    }
                    FileIssue::Unconfirmed => Export::Unconfirmed,
                    FileIssue::Mismatch => Export::Mismatch,
                })
            })
        }))
    })
}

#[cfg(feature = "probe")]
mod file_probe;

fn inputs(app: &AndroidApp) {
    let Ok(mut iter) = app.input_events_iter() else {
        return;
    };
    while iter.next(|event| match event {
        InputEvent::MotionEvent(m) => {
            // Pass hover exploration to Android framework accessibility views.
            if matches!(u32::from(m.action()), 7 | 9 | 10) {
                return InputStatus::Unhandled;
            }
            let points = (0..m.pointer_count())
                .map(|i| {
                    let p = m.pointer_at_index(i);
                    host::Pointer {
                        id: p.pointer_id(),
                        x: p.x(),
                        y: p.y(),
                    }
                })
                .collect::<Vec<_>>();
            if host::motion_event(m.action().into(), m.pointer_index(), &points) {
                InputStatus::Handled
            } else {
                InputStatus::Unhandled
            }
        }
        InputEvent::KeyEvent(k) => {
            let code: u32 = k.key_code().into();
            let action = match k.action() {
                KeyAction::Down => 0,
                KeyAction::Up => 1,
                _ => return InputStatus::Unhandled,
            };
            if matches!(code,3..=5|24..=26|164) {
                return InputStatus::Unhandled;
            }
            #[cfg(feature = "probe")]
            if code == 132 {
                if action == 1 {
                    transfer::startup_error(Diagnostic::Surface);
                }
                return InputStatus::Handled;
            }
            #[cfg(feature = "probe")]
            if (133..=137).contains(&code) {
                if action == 1 {
                    file_probe::run(code as i32);
                }
                return InputStatus::Handled;
            }
            #[cfg(feature = "probe")]
            if code == 138 || code == 139 {
                if action == 1 {
                    notifications::check_notifications(code == 139);
                }
                return InputStatus::Handled;
            }
            #[cfg(feature = "probe")]
            if code == 141 || code == 142 {
                if action == 1 {
                    gpui_mobile::android::a11y::exercise(code == 141);
                }
                return InputStatus::Handled;
            }
            #[cfg(feature = "probe")]
            if code == 140 {
                if action == 1 {
                    notifications::probe();
                }
                return InputStatus::Handled;
            }
            host::key(code as i32, action, k.meta_state().0 as i32);
            InputStatus::Handled
        }
        _ => InputStatus::Unhandled,
    }) {}
}
use gpui_kit::component::Theme;
use std::sync::atomic::{AtomicBool, Ordering};
static DARK: AtomicBool = AtomicBool::new(false);
use std::sync::Arc;

fn theme(cx: &mut gpui_kit::App) {
    DARK.store(
        cx.try_global::<Theme>().is_some_and(Theme::is_dark),
        Ordering::Release,
    );
}

type Edges = (i32, i32, i32, i32);
#[derive(Default)]
struct Chrome {
    scheduled: AtomicBool,
    applied: std::sync::Mutex<Option<(Edges, bool, bool)>>,
}
fn chrome(app: &AndroidApp, pending: &Arc<Chrome>, force: bool) {
    if pending.scheduled.swap(true, Ordering::AcqRel) {
        return;
    }
    let current = Arc::downgrade(pending);
    let night = app.config().ui_mode_night() == ndk::configuration::UiModeNight::Yes;
    app.run_on_java_main_thread(Box::new(move || {
        let Some(chrome) = current.upgrade() else {
            return;
        };
        chrome.apply(night, force);
        chrome.scheduled.store(false, Ordering::Release);
    }));
}
impl Chrome {
    fn apply(&self, night: bool, force: bool) {
        use gpui_mobile::StatusBarContentStyle;
        let Some(edges) = mobile::query_system_bar_insets() else {
            return;
        };
        let dark = DARK.load(Ordering::Acquire);
        let state = (edges, night, dark);
        if !force && *self.applied.lock().unwrap() == Some(state) {
            return;
        }
        host::system_insets(edges, night);
        let icons = if dark {
            StatusBarContentStyle::Light
        } else {
            StatusBarContentStyle::Dark
        };
        let result = mobile::with_env(|env| {
            let a = mobile::activity(env)?;
            let window = env
                .call_method(&a, js!("getWindow"), sig!("()Landroid/view/Window;"), &[])
                .and_then(|v| v.l())
                .map_err(|e| e.to_string())?;
            let api = env
                .get_static_field(js!("android/os/Build$VERSION"), js!("SDK_INT"), sig!("I"))
                .and_then(|v| v.i())
                .map_err(|e| e.to_string())?;
            // GPUI paints a uniform, theme-aware background under both bars.
            // Keep the three-button navigation scrim from changing it again.
            if api >= 30 {
                env.call_method(
                    &window,
                    js!("setNavigationBarContrastEnforced"),
                    sig!("(Z)V"),
                    &[V::Bool(false)],
                )
                .map_err(|e| e.to_string())?;
            }
            mobile::set_system_bar_appearance(env, &window, icons, Some(icons))
        });
        match result {
            Ok(()) => {
                *self.applied.lock().unwrap() = Some(state);
                log::info!("system bars dark_theme={dark}, night={night}, edges={edges:?}");
            }
            Err(_) => log::warn!("Android system bars unavailable"),
        }
    }
}

fn launch(home: PathBuf, create: bool) {
    host::start_with_assets(gpui_kit::assets::Assets, move |cx| {
        match open_local(&home, create) {
            Ok(desk) => {
                RUNNING.store(true, Ordering::Release);
                let opening = workbench::Opening {
                    week: true,
                    ..Default::default()
                };
                let host = workbench::AndroidHost {
                    background: notifications::background,
                    notify: notifications::report,
                    request_notifications: notifications::request,
                    backup: transfer::backup,
                    export_document,
                };
                workbench::open_android(cx, desk, opening, host, |_| {
                    startup_error(Diagnostic::Workbench)
                });
                theme(cx);
                cx.observe_global::<Theme>(theme).detach();
            }
            Err(_) => startup_error(Diagnostic::Workspace),
        }
    });
}

fn start(app: &AndroidApp) -> Result<(), Diagnostic> {
    transfer::register(app).map_err(|_| Diagnostic::Binding)?;
    // The GPUI render thread consumes its opening closure exactly once. A
    // failed opening must never reattach a blank window in the same process.
    if let Some(&reason) = FAILED.get() {
        return Err(reason);
    }
    let (home, lab) = setup(app).map_err(|_| Diagnostic::Environment)?;
    let mut running = RUNNING.load(Ordering::Acquire) && !lab;
    let mut session = transfer::Session::attach(app, &home, lab, running, android::handoff)
        .map_err(|_| Diagnostic::Session)?;
    mobile::set_error_reporter(|error| {
        transfer::startup_error(match error {
            mobile::PlatformFailure::Surface => Diagnostic::Surface,
            mobile::PlatformFailure::Jni => Diagnostic::Platform,
        })
    });
    mobile::install_panic_hook();
    let lifecycle = (!lab).then(|| notifications::attach(app));
    let semantics = if lab {
        None
    } else {
        gpui_mobile::android::document_picker::install(transfer::pick_files);
        native_editor::register().map_err(|_| Diagnostic::Input)?;
        Some(gpui_mobile::android::a11y::attach(app).map_err(|_| Diagnostic::Accessibility)?)
    };
    let editor = native_editor::attach();
    let pending = Arc::new(Chrome::default());
    let surface = || {
        if let Some(window) = app.native_window() {
            let density = app.config().density().unwrap_or(160) as f32 / 160.;
            host::surface_created(window, density);
            chrome(app, &pending, true);
        }
    };
    let mut active = false;
    let mut destroyed = false;
    while !destroyed {
        app.poll_events(
            active.then(|| Duration::from_millis(if native_editor::pending() { 16 } else { 80 })),
            |event| {
                let PollEvent::Main(event) = event else {
                    return;
                };
                session.event(&event);
                if let Some(lifecycle) = &lifecycle {
                    lifecycle.event(&event);
                }
                if let Some(semantics) = &semantics {
                    semantics.event(&event);
                }
                match event {
                    MainEvent::InitWindow { .. }
                    | MainEvent::WindowResized { .. }
                    | MainEvent::ConfigChanged { .. }
                    | MainEvent::ContentRectChanged { .. }
                        if running =>
                    {
                        surface()
                    }
                    MainEvent::InputAvailable if running => inputs(app),
                    MainEvent::InputAvailable => {
                        if let Ok(mut it) = app.input_events_iter() {
                            while it.next(|_| InputStatus::Unhandled) {}
                        }
                    }
                    MainEvent::TerminateWindow { .. } if running => host::surface_destroyed(),
                    MainEvent::Resume { .. } => {
                        active = true;
                        if running {
                            host::resumed();
                        }
                    }
                    MainEvent::Pause => {
                        active = false;
                        if running {
                            host::paused();
                        }
                    }
                    MainEvent::Destroy => destroyed = true,
                    _ => {}
                }
            },
        );
        if active && !destroyed {
            if let Some(create) = session.advance() {
                running = true;
                launch(home.clone(), create);
                host::resumed();
                surface();
            }
            if running {
                native_editor::poll(app, &editor);
                chrome(app, &pending, false);
                gpui_mobile::android::a11y::tick();
            }
        }
    }
    Ok(())
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(if cfg!(feature = "probe") {
                log::LevelFilter::Info
            } else {
                log::LevelFilter::Warn
            })
            .with_tag("GPUI-Rust"),
    );
    if let Err(reason) = start(&app) {
        log::warn!("Android platform startup failed");
        transfer::failed_start(&app, reason);
    }
}
