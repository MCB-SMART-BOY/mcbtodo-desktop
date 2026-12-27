use crate::model::{Effect, Model, Work, ask_first};
use android_activity::{AndroidApp, MainEvent};
use jni::{
    Env, JavaVM,
    errors::Result,
    jni_sig, jni_str,
    objects::{JObject, JValue},
    refs::Global,
};
use std::{
    sync::{Arc, LazyLock, Mutex, OnceLock, Weak, mpsc},
    thread,
    time::{Duration, Instant},
};

// A queued callback borrows only the current Activity. The delay worker
// keeps neither it nor a raw JNI pointer alive across recreation.
static CURRENT: Mutex<Weak<AndroidApp>> = Mutex::new(Weak::new());
static STATE: LazyLock<Mutex<Model>> = LazyLock::new(Mutex::default);
const ID: i32 = 1;
const PERMISSION: &str = "android.permission.POST_NOTIFICATIONS";

macro_rules! call {
    ($env:expr, $obj:expr, $name:literal, $sig:literal $(, $arg:expr)* $(,)?) => {
        $env.call_method($obj,jni_str!($name),jni_sig!($sig),&[$(JValue::from($arg)),*])?
    }
}

fn current() -> Weak<AndroidApp> {
    CURRENT.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn post(
    target: Weak<AndroidApp>,
    run: impl FnOnce(&mut Env, &JObject) -> Result<()> + Send + 'static,
) {
    let Some(app) = target.upgrade() else { return };
    app.run_on_java_main_thread(Box::new(move || {
        if !Weak::ptr_eq(&current(), &target) {
            return;
        }
        let Some(app) = target.upgrade() else { return };
        let result = JavaVM::singleton().and_then(|vm| {
            vm.attach_current_thread(|env| {
                let raw: jni::sys::jobject = app.activity_as_ptr().cast();
                // SAFETY: android-activity owns this global for the lifetime of
                // app. Borrow it for this local JNI frame; never take ownership.
                let activity = unsafe { env.as_cast_raw::<Global<JObject>>(&raw)? };
                run(env, activity.as_ref())
            })
        });
        // The scoped JNI frame catches exceptions, including a permission
        // revoked between checkSelfPermission() and notify().
        if result.is_err() {
            log::warn!("Android notification operation unavailable");
        }
    }));
}

/// Keep this guard for the lifetime of one android_main invocation.
#[must_use]
pub struct Lifecycle(Arc<AndroidApp>);

pub fn attach(app: &AndroidApp) -> Lifecycle {
    let guard = Lifecycle(Arc::new(app.clone()));
    let target = Arc::downgrade(&guard.0);
    *CURRENT.lock().unwrap_or_else(|e| e.into_inner()) = target.clone();
    change(target, Model::attach);
    guard
}

impl Lifecycle {
    pub fn event(&self, event: &MainEvent<'_>) {
        let target = Arc::downgrade(&self.0);
        match event {
            MainEvent::Start | MainEvent::Resume { .. } => {
                change(target, |m| m.visibility(true, false));
            }
            MainEvent::Stop => post(target.clone(), move |env, activity| {
                let rotating = call!(env, activity, "isChangingConfigurations", "()Z").z()?;
                update(env, activity, target, |m| m.visibility(false, rotating))
            }),
            MainEvent::Destroy => self.detach(),
            _ => {}
        }
    }

    fn detach(&self) {
        let mut active = CURRENT.lock().unwrap_or_else(|e| e.into_inner());
        if Weak::ptr_eq(&active, &Arc::downgrade(&self.0)) {
            *active = Weak::new();
        }
    }
}
impl Drop for Lifecycle {
    fn drop(&mut self) {
        self.detach();
    }
}

pub fn report(view: u64, state: i32) {
    // The GPUI render thread lives through Activity replacement. Always
    // record the latest per-view state, even when no UI looper is attached.
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .record(view, state);
    change(current(), Model::update);
}

fn change(
    target: Weak<AndroidApp>,
    transition: impl FnOnce(&mut Model) -> Effect + Send + 'static,
) {
    post(target.clone(), move |env, activity| {
        update(env, activity, target, transition)
    });
}

fn update(
    env: &mut Env,
    activity: &JObject,
    target: Weak<AndroidApp>,
    transition: impl FnOnce(&mut Model) -> Effect,
) -> Result<()> {
    let effect = transition(&mut STATE.lock().unwrap_or_else(|e| e.into_inner()));
    #[cfg(feature = "probe")]
    if effect != Effect::None {
        log::info!("notification transition {effect:?}");
    }
    if effect == Effect::None {
        return Ok(());
    }
    let name = env.new_string("notification")?;
    let manager = call!(
        env,
        activity,
        "getSystemService",
        "(Ljava/lang/String;)Ljava/lang/Object;",
        &name
    )
    .l()?;
    match effect {
        Effect::Show(work) => publish(env, activity, &manager, work)?,
        Effect::Delay(_) | Effect::Cancel => {
            call!(env, &manager, "cancel", "(I)V", ID);
            if let Effect::Delay(token) = effect {
                delay(target, token);
            }
        }
        Effect::None => {}
    }
    Ok(())
}

// One sleeping timer per process, not a new thread for each view or report.
// A newer deadline replaces the previous one. Foreground/idle transitions
// retire the token even if the delayed callback has already been queued.
fn delay(target: Weak<AndroidApp>, token: u64) {
    type Alarm = (Weak<AndroidApp>, u64, Instant);
    static ALARMS: OnceLock<Option<mpsc::Sender<Alarm>>> = OnceLock::new();
    let tx = ALARMS.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<Alarm>();
        thread::Builder::new()
            .name("local-work-delay".into())
            .spawn(move || {
                while let Ok(mut alarm) = rx.recv() {
                    loop {
                        let remaining = alarm.2.saturating_duration_since(Instant::now());
                        match rx.recv_timeout(remaining) {
                            Ok(next) => alarm = next,
                            Err(mpsc::RecvTimeoutError::Timeout) => {
                                let (target, token, _) = alarm;
                                change(target, move |m| m.elapsed(token));
                                break;
                            }
                            Err(mpsc::RecvTimeoutError::Disconnected) => return,
                        }
                    }
                }
            })
            .ok()
            .map(|_| tx)
    });
    if tx.as_ref().is_none_or(|tx| {
        tx.send((target, token, Instant::now() + Duration::from_secs(2)))
            .is_err()
    }) {
        log::warn!("Cannot schedule local work notification");
    }
}

fn permission(env: &mut Env, activity: &JObject) -> Result<(i32, bool)> {
    let api = env
        .get_static_field(
            jni_str!("android/os/Build$VERSION"),
            jni_str!("SDK_INT"),
            jni_sig!("I"),
        )?
        .i()?;
    if api < 33 {
        return Ok((api, true));
    }
    let name = env.new_string(PERMISSION)?;
    let granted = call!(
        env,
        activity,
        "checkSelfPermission",
        "(Ljava/lang/String;)I",
        &name
    )
    .i()?
        == 0;
    Ok((api, granted))
}

fn launcher<'a>(env: &mut Env<'a>, activity: &JObject, flags: i32) -> Result<JObject<'a>> {
    // An explicit immutable launcher Intent, with no work details, action
    // payload or privileged command. The Activity always runs its own gate.
    let class = call!(env, activity, "getClass", "()Ljava/lang/Class;").l()?;
    let open = env.new_object(
        jni_str!("android/content/Intent"),
        jni_sig!("(Landroid/content/Context;Ljava/lang/Class;)V"),
        &[activity.into(), (&class).into()],
    )?;
    let main = env.new_string("android.intent.action.MAIN")?;
    let launcher = env.new_string("android.intent.category.LAUNCHER")?;
    call!(
        env,
        &open,
        "setAction",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &main
    );
    call!(
        env,
        &open,
        "addCategory",
        "(Ljava/lang/String;)Landroid/content/Intent;",
        &launcher
    );
    call!(
        env,
        &open,
        "addFlags",
        "(I)Landroid/content/Intent;",
        0x1000_0000
    ); // NEW_TASK
    env.call_static_method(
        jni_str!("android/app/PendingIntent"),
        jni_str!("getActivity"),
        jni_sig!(
            "(Landroid/content/Context;ILandroid/content/Intent;I)Landroid/app/PendingIntent;"
        ),
        &[activity.into(), 0.into(), (&open).into(), flags.into()],
    )?
    .l()
}
#[cfg(feature = "probe")]
mod audit;
#[cfg(feature = "probe")]
pub use audit::check_notifications;

fn publish(env: &mut Env, activity: &JObject, manager: &JObject, work: Work) -> Result<()> {
    if !call!(env, manager, "areNotificationsEnabled", "()Z").z()? || !permission(env, activity)?.1
    {
        return Ok(());
    }
    let channel = env.new_string("local-work")?;
    let name = env.new_string("本地操作与回执")?;
    let group = env.new_object(
        jni_str!("android/app/NotificationChannel"),
        jni_sig!("(Ljava/lang/String;Ljava/lang/CharSequence;I)V"),
        &[(&channel).into(), (&name).into(), 2.into()],
    )?;
    call!(
        env,
        manager,
        "createNotificationChannel",
        "(Landroid/app/NotificationChannel;)V",
        &group
    );

    let tap = launcher(env, activity, 0x0400_0000)?; // IMMUTABLE
    let (icon, title, body) = match work {
        Work::Waiting => (17301629, "正在等待本地操作完成", "点按返回工作台查看进度。"),
        Work::Receipt => (
            17301642,
            "有操作待核对回执",
            "结果尚未确认，不会自动重发。点按打开工作台。",
        ),
    };
    let title = env.new_string(title)?;
    let body = env.new_string(body)?;
    let b = env.new_object(
        jni_str!("android/app/Notification$Builder"),
        jni_sig!("(Landroid/content/Context;Ljava/lang/String;)V"),
        &[activity.into(), (&channel).into()],
    )?;
    call!(
        env,
        &b,
        "setSmallIcon",
        "(I)Landroid/app/Notification$Builder;",
        icon
    );
    call!(
        env,
        &b,
        "setContentTitle",
        "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;",
        &title
    );
    call!(
        env,
        &b,
        "setContentText",
        "(Ljava/lang/CharSequence;)Landroid/app/Notification$Builder;",
        &body
    );
    call!(
        env,
        &b,
        "setVisibility",
        "(I)Landroid/app/Notification$Builder;",
        0
    );
    call!(
        env,
        &b,
        "setContentIntent",
        "(Landroid/app/PendingIntent;)Landroid/app/Notification$Builder;",
        &tap
    );
    call!(
        env,
        &b,
        "setOnlyAlertOnce",
        "(Z)Landroid/app/Notification$Builder;",
        jni::sys::JNI_TRUE
    );
    call!(
        env,
        &b,
        "setAutoCancel",
        "(Z)Landroid/app/Notification$Builder;",
        jni::sys::JNI_TRUE
    );
    let notification = call!(env, &b, "build", "()Landroid/app/Notification;").l()?;
    call!(
        env,
        manager,
        "notify",
        "(ILandroid/app/Notification;)V",
        ID,
        &notification
    );
    Ok(())
}

fn focused(env: &mut Env, activity: &JObject) -> Result<bool> {
    Ok(!call!(env, activity, "isFinishing", "()Z").z()?
        && !call!(env, activity, "isDestroyed", "()Z").z()?
        && call!(env, activity, "hasWindowFocus", "()Z").z()?)
}

fn move_to_back(env: &mut Env, activity: &JObject) -> Result<bool> {
    Ok(!call!(env, activity, "isDestroyed", "()Z").z()?
        && call!(env, activity, "moveTaskToBack", "(Z)Z", jni::sys::JNI_TRUE).z()?)
}

pub fn background() {
    post(current(), |env, activity| {
        move_to_back(env, activity).map(|_| ())
    });
}

/// The explicit GPUI menu action. Never invoked by a state report.
pub fn request() {
    post(current(), |env, activity| {
        if !focused(env, activity)? {
            return Ok(());
        }
        let (api, granted) = permission(env, activity)?;
        if api >= 33 && !granted {
            // Keep the previous GpuiActivity.getPreferences() file name.
            let file = env.new_string("dev.gpui.mobile.GpuiActivity")?;
            let prefs = call!(
                env,
                activity,
                "getSharedPreferences",
                "(Ljava/lang/String;I)Landroid/content/SharedPreferences;",
                &file,
                0
            )
            .l()?;
            let key = env.new_string("asked_notifications")?;
            let asked = call!(
                env,
                &prefs,
                "getBoolean",
                "(Ljava/lang/String;Z)Z",
                &key,
                jni::sys::JNI_FALSE
            )
            .z()?;
            if ask_first(api, granted, asked) {
                let name = env.new_string(PERMISSION)?;
                let permissions = env.new_object_array(1, jni_str!("java/lang/String"), &name)?;
                call!(
                    env,
                    activity,
                    "requestPermissions",
                    "([Ljava/lang/String;I)V",
                    &permissions,
                    1001
                );
                let edit = call!(
                    env,
                    &prefs,
                    "edit",
                    "()Landroid/content/SharedPreferences$Editor;"
                )
                .l()?;
                call!(
                    env,
                    &edit,
                    "putBoolean",
                    "(Ljava/lang/String;Z)Landroid/content/SharedPreferences$Editor;",
                    &key,
                    jni::sys::JNI_TRUE
                );
                call!(env, &edit, "apply", "()V");
                return Ok(());
            }
        }
        if open_settings(env, activity).is_err() {
            env.exception_clear();
            let message = env.new_string("请在系统设置中管理本应用的通知。")?;
            let toast = env
                .call_static_method(
                    jni_str!("android/widget/Toast"),
                    jni_str!("makeText"),
                    jni_sig!(
                        "(Landroid/content/Context;Ljava/lang/CharSequence;I)Landroid/widget/Toast;"
                    ),
                    &[activity.into(), (&message).into(), 1.into()],
                )?
                .l()?;
            call!(env, &toast, "show", "()V");
        }
        Ok(())
    });
}

fn open_settings(env: &mut Env, activity: &JObject) -> Result<()> {
    let settings = env.new_string("android.settings.APP_NOTIFICATION_SETTINGS")?;
    let intent = env.new_object(
        jni_str!("android/content/Intent"),
        jni_sig!("(Ljava/lang/String;)V"),
        &[(&settings).into()],
    )?;
    let key = env.new_string("android.provider.extra.APP_PACKAGE")?;
    let package = call!(env, activity, "getPackageName", "()Ljava/lang/String;").l()?;
    call!(
        env,
        &intent,
        "putExtra",
        "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;",
        &key,
        &package
    );
    call!(
        env,
        activity,
        "startActivity",
        "(Landroid/content/Intent;)V",
        &intent
    );
    Ok(())
}

#[cfg(feature = "probe")]
pub fn probe() {
    const A: u64 = u64::MAX - 1;
    const B: u64 = A - (1 << 48);
    report(A, 1);
    report(B, 1);
    background();
    let _ = thread::Builder::new()
        .name("notification-probe".into())
        .spawn(|| {
            thread::sleep(Duration::from_secs(1));
            report(A, 0);
            thread::sleep(Duration::from_secs(4));
            report(A, 2);
            thread::sleep(Duration::from_secs(5));
            report(A, 0);
            thread::sleep(Duration::from_secs(5));
            report(B, 0);
        });
}
